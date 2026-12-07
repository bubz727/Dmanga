use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::StatusCode;
use reqwest::header::{COOKIE, HeaderMap, HeaderName, HeaderValue, RETRY_AFTER};

use crate::cdp::cookies::CookieStore;
use crate::downloader::export::{ImageFormat, convert_image_bytes};
use crate::error::{DmangaError, Result};
use crate::model::Page;
use crate::providers::ExtensionProvider;
use crate::repo::catalog::normalize_host;
use crate::utils::image::detect_image_extension;

pub(super) const MAX_PAGE_RETRIES: usize = 3;
const STALL_CHUNK_TIMEOUT_SECS: u64 = 20;
const KNOWN_IMAGE_EXTS: &[&str] = &["jpg", "png", "webp", "gif", "avif"];

#[allow(clippy::too_many_arguments)]
pub(super) async fn fetch_and_save_page<P: ExtensionProvider>(
    http: &reqwest::Client,
    cookies: &CookieStore,
    provider: &P,
    source_id: &str,
    page: &Page,
    chapter_dir: &Path,
    stem: &str,
    force_provider: bool,
    image_format: ImageFormat,
) -> Result<()> {
    let part_path = chapter_dir.join(format!("{stem}.part"));
    let image_url = page.image_url.as_deref().unwrap_or(&page.url);
    let can_direct = !force_provider
        && !page.requires_provider_fetch
        && (image_url.starts_with("http://") || image_url.starts_with("https://"));

    for attempt in 0..MAX_PAGE_RETRIES {
        let attempt_res: Result<Vec<u8>> = if can_direct {
            match fetch_direct_bytes(http, cookies, image_url, &page.headers).await {
                Ok(bytes) => Ok(bytes),
                Err(_) if attempt + 1 == MAX_PAGE_RETRIES => {
                    // Final fallback through provider shim (handles custom imageInterceptor/descramble).
                    fetch_via_provider_bytes(provider, source_id, page, &part_path).await
                }
                Err(e) => Err(e),
            }
        } else {
            fetch_via_provider_bytes(provider, source_id, page, &part_path).await
        };

        match attempt_res {
            Ok(bytes) => {
                let detected_ext = detect_image_extension(&bytes).ok_or_else(|| {
                    DmangaError::CorruptedArtifact(format!(
                        "page {stem} is not a valid image ({} bytes)",
                        bytes.len()
                    ))
                })?;
                let (out_bytes, ext) = tokio::task::spawn_blocking(move || {
                    convert_image_bytes(bytes, detected_ext, image_format)
                })
                .await
                .map_err(|e| {
                    DmangaError::CorruptedArtifact(format!("image worker failed: {e}"))
                })??;

                tokio::fs::write(&part_path, &out_bytes).await?;
                let final_path = chapter_dir.join(format!("{stem}.{ext}"));
                #[cfg(windows)]
                if tokio::fs::try_exists(&final_path).await.unwrap_or(false) {
                    let _ = tokio::fs::remove_file(&final_path).await;
                }
                tokio::fs::rename(&part_path, &final_path).await?;
                return Ok(());
            }
            Err(e) => {
                let _ = tokio::fs::remove_file(&part_path).await;
                if is_non_retryable_error(&e) || attempt + 1 == MAX_PAGE_RETRIES {
                    return Err(e);
                }
                let backoff_ms = 500u64 * (1u64 << attempt);
                tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
            }
        }
    }

    Err(DmangaError::CorruptedArtifact(format!(
        "exhausted retries for page {stem}"
    )))
}

pub(super) async fn fetch_direct_bytes(
    http: &reqwest::Client,
    cookies: &CookieStore,
    image_url: &str,
    extra_headers: &HashMap<String, String>,
) -> Result<Vec<u8>> {
    let mut headers = HeaderMap::new();
    for (k, v) in extra_headers {
        if let (Ok(name), Ok(val)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(v),
        ) {
            headers.insert(name, val);
        }
    }
    if let Ok(host) = normalize_host(image_url)
        && let Some(cookie_hdr) = cookies.cookie_header(&host).await
        && let Ok(val) = HeaderValue::from_str(&cookie_hdr)
    {
        headers.entry(COOKIE).or_insert(val);
    }

    let resp = http.get(image_url).headers(headers).send().await?;
    let status = resp.status();
    if status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE {
        if let Some(wait_secs) = resp
            .headers()
            .get(RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
        {
            tokio::time::sleep(Duration::from_secs(wait_secs.min(15))).await;
        }
        return Err(DmangaError::Rpc {
            code: i32::from(status.as_u16()),
            kind: "RATE_LIMITED".to_string(),
            message: format!("HTTP {status} from {image_url}"),
        });
    }
    if status == StatusCode::NOT_FOUND || status == StatusCode::GONE {
        return Err(DmangaError::Rpc {
            code: i32::from(status.as_u16()),
            kind: "NOT_FOUND".to_string(),
            message: format!("HTTP {status}: image not found at {image_url}"),
        });
    }
    if status == StatusCode::UNAUTHORIZED {
        return Err(DmangaError::Rpc {
            code: i32::from(status.as_u16()),
            kind: "UNAUTHORIZED".to_string(),
            message: format!(
                "HTTP 401 from {image_url} (authentication required or session expired; run 'dmanga auth <site>')"
            ),
        });
    }
    if status == StatusCode::FORBIDDEN {
        return Err(DmangaError::Rpc {
            code: i32::from(status.as_u16()),
            kind: "FORBIDDEN".to_string(),
            message: format!(
                "HTTP 403 from {image_url} (access denied or session expired; try 'dmanga auth <site>')"
            ),
        });
    }

    let resp = resp.error_for_status()?;
    let mut stream = resp.bytes_stream();
    let mut buf = Vec::new();
    let stall_limit = Duration::from_secs(STALL_CHUNK_TIMEOUT_SECS);

    loop {
        let next_chunk = tokio::time::timeout(stall_limit, stream.next())
            .await
            .map_err(|_| DmangaError::IpcTimeout {
                method: format!("download({image_url})"),
                timeout_secs: STALL_CHUNK_TIMEOUT_SECS,
            })?;
        match next_chunk {
            Some(Ok(chunk)) => buf.extend_from_slice(&chunk),
            Some(Err(e)) => return Err(DmangaError::Http(e)),
            None => break,
        }
    }

    Ok(buf)
}

pub(super) async fn fetch_via_provider_bytes<P: ExtensionProvider>(
    provider: &P,
    source_id: &str,
    page: &Page,
    part_path: &Path,
) -> Result<Vec<u8>> {
    provider.fetch_image(source_id, page, part_path).await?;
    let bytes = tokio::fs::read(part_path).await?;
    Ok(bytes)
}

pub(super) fn is_non_retryable_error(err: &DmangaError) -> bool {
    matches!(
        err,
        DmangaError::Rpc { kind, .. } if kind == "NOT_FOUND" || kind == "UNAUTHORIZED"
    )
}

pub(super) async fn find_existing_image(chapter_dir: &Path, stem: &str) -> Option<PathBuf> {
    for ext in KNOWN_IMAGE_EXTS {
        let candidate = chapter_dir.join(format!("{stem}.{ext}"));
        if let Ok(meta) = tokio::fs::metadata(&candidate).await
            && meta.is_file()
            && meta.len() > 0
        {
            return Some(candidate);
        }
    }
    None
}
