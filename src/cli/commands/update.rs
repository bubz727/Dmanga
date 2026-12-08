use std::cmp::Ordering;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use reqwest::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::cli::ui::spinner::Spinner;

const REPO_API_BASE: &str = "https://api.github.com/repos/bubz727/Dmanga";
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Result of a quick non-fatal version check for diagnostics (`dmanga doctor`).
pub enum VersionCheck {
    UpToDate {
        current: &'static str,
    },
    UpdateAvailable {
        current: &'static str,
        latest: String,
    },
    Unavailable {
        current: &'static str,
    },
}

/// Performs a quick (4s timeout) check against GitHub Releases for `dmanga doctor`.
pub async fn check_version_quick() -> VersionCheck {
    let Some(current_sv) = SemVer::parse(CURRENT_VERSION) else {
        return VersionCheck::Unavailable {
            current: CURRENT_VERSION,
        };
    };
    let Ok(client) = Client::builder()
        .user_agent(format!("Dmanga/{CURRENT_VERSION}"))
        .timeout(Duration::from_secs(4))
        .build()
    else {
        return VersionCheck::Unavailable {
            current: CURRENT_VERSION,
        };
    };
    let include_pre = !current_sv.pre.is_empty();
    let Ok(release) = fetch_target_release(&client, include_pre).await else {
        return VersionCheck::Unavailable {
            current: CURRENT_VERSION,
        };
    };
    let Some(latest_sv) = SemVer::parse(&release.tag_name) else {
        return VersionCheck::Unavailable {
            current: CURRENT_VERSION,
        };
    };
    if latest_sv > current_sv {
        VersionCheck::UpdateAvailable {
            current: CURRENT_VERSION,
            latest: release.tag_name,
        }
    } else {
        VersionCheck::UpToDate {
            current: CURRENT_VERSION,
        }
    }
}

/// Silently checks for and installs a newer Dmanga release in the background when
/// `config.auto_update_dmanga` is enabled. Never modifies Cargo dev build directories
/// and never returns fatal errors.
pub async fn try_auto_update_silent() -> Option<String> {
    let exe_path = current_exe_clean().ok()?;
    let install_dir = exe_path.parent()?.to_path_buf();
    if is_cargo_dev_dir(&install_dir) {
        return None;
    }

    let current_sv = SemVer::parse(CURRENT_VERSION)?;
    let include_pre = !current_sv.pre.is_empty();
    let client = Client::builder()
        .user_agent(format!("Dmanga/{CURRENT_VERSION}"))
        .timeout(Duration::from_secs(30))
        .build()
        .ok()?;

    let release = tokio::time::timeout(
        Duration::from_secs(6),
        fetch_target_release(&client, include_pre),
    )
    .await
    .ok()?
    .ok()?;
    let latest_sv = SemVer::parse(&release.tag_name)?;
    if latest_sv <= current_sv {
        return None;
    }

    let (bundle_name, asset_name) = platform_asset_names().ok()?;
    let bundle_asset = release.assets.iter().find(|a| a.name == asset_name)?;
    let checksum_asset = release.assets.iter().find(|a| {
        a.name.eq_ignore_ascii_case("SHA256SUMS.txt")
            || a.name.eq_ignore_ascii_case("checksums.txt")
    });

    let temp_root = std::env::temp_dir().join(format!("dmanga-autoupdate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp_root);
    std::fs::create_dir_all(&temp_root).ok()?;

    let outcome = async {
        let archive_path = temp_root.join(&asset_name);
        download_file(&client, &bundle_asset.browser_download_url, &archive_path).await?;
        if let Some(cs) = checksum_asset {
            let cs_text = client
                .get(&cs.browser_download_url)
                .send()
                .await?
                .error_for_status()?
                .text()
                .await?;
            if let Some(expected) = parse_checksum_for_asset(&cs_text, &asset_name) {
                let actual = sha256_file(&archive_path)?;
                if !actual.eq_ignore_ascii_case(&expected) {
                    bail!("checksum mismatch");
                }
            }
        }
        let extract_dir = temp_root.join("extract");
        std::fs::create_dir_all(&extract_dir)?;
        extract_archive(&archive_path, &extract_dir).await?;
        let payload_dir = {
            let nested = extract_dir.join(&bundle_name);
            if nested.is_dir() { nested } else { extract_dir }
        };
        apply_bundle(&payload_dir, &install_dir, &exe_path)?;
        Ok::<String, anyhow::Error>(release.tag_name)
    }
    .await;

    let _ = std::fs::remove_dir_all(&temp_root);
    outcome.ok()
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    html_url: String,
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

/// Removes any leftover `dmanga.exe.old` created by a previous Windows self-update.
pub fn cleanup_stale_backup() {
    #[cfg(windows)]
    {
        if let Ok(exe) = current_exe_clean() {
            let old = backup_exe_path(&exe);
            if old.is_file() {
                let _ = std::fs::remove_file(old);
            }
        }
    }
}

/// Checks GitHub Releases for a newer Dmanga version and optionally installs it in-place.
pub async fn handle(check_only: bool, include_prerelease: bool, force: bool) -> Result<()> {
    let current = SemVer::parse(CURRENT_VERSION)
        .with_context(|| format!("invalid embedded version '{CURRENT_VERSION}'"))?;
    let include_pre = include_prerelease || !current.pre.is_empty();

    let client = Client::builder()
        .user_agent(format!("Dmanga/{CURRENT_VERSION}"))
        .timeout(Duration::from_secs(60))
        .build()?;

    let spinner = Spinner::start("Checking for Dmanga updates...");
    let release = fetch_target_release(&client, include_pre).await;
    spinner.finish();

    let release = match release {
        Ok(r) => r,
        Err(e) => bail!("failed to check for updates: {e}"),
    };

    let latest = SemVer::parse(&release.tag_name)
        .with_context(|| format!("invalid release tag '{}'", release.tag_name))?;

    let has_update = latest > current;
    if check_only {
        println!("Current version : v{CURRENT_VERSION}");
        println!("Latest version  : {}", release.tag_name);
        if has_update {
            println!("Status          : update available (run 'dmanga update' to install)");
            println!("Release notes   : {}", release.html_url);
        } else {
            println!("Status          : up-to-date");
        }
        return Ok(());
    }

    if !has_update && !force {
        println!("Dmanga is already up-to-date (v{CURRENT_VERSION}).");
        return Ok(());
    }

    let (bundle_name, asset_name) = platform_asset_names()?;
    let bundle_asset = release
        .assets
        .iter()
        .find(|a| a.name == asset_name)
        .with_context(|| {
            format!(
                "release {} does not include asset '{asset_name}'",
                release.tag_name
            )
        })?;
    let checksum_asset = release.assets.iter().find(|a| {
        a.name.eq_ignore_ascii_case("SHA256SUMS.txt")
            || a.name.eq_ignore_ascii_case("checksums.txt")
    });

    let exe_path = current_exe_clean()?;
    let install_dir = exe_path
        .parent()
        .context("could not determine current executable directory")?
        .to_path_buf();

    if is_cargo_dev_dir(&install_dir) && !force {
        bail!(
            "refusing to overwrite dev build in '{}'; run with --force or use the installed bundle",
            install_dir.display()
        );
    }

    let temp_root = std::env::temp_dir().join(format!("dmanga-update-{}", std::process::id()));
    if temp_root.exists() {
        let _ = std::fs::remove_dir_all(&temp_root);
    }
    std::fs::create_dir_all(&temp_root)?;

    let install_result = async {
        let archive_path = temp_root.join(&asset_name);

        let dl_bar = Spinner::start_bar(format!(
            "Downloading {} ({})...",
            release.tag_name, asset_name
        ));
        download_file(&client, &bundle_asset.browser_download_url, &archive_path).await?;
        dl_bar.finish();

        if let Some(cs) = checksum_asset {
            let verify_spinner = Spinner::start("Verifying SHA-256 checksum...");
            let cs_text = client
                .get(&cs.browser_download_url)
                .send()
                .await?
                .error_for_status()?
                .text()
                .await?;
            if let Some(expected) = parse_checksum_for_asset(&cs_text, &asset_name) {
                let actual = sha256_file(&archive_path)?;
                if !actual.eq_ignore_ascii_case(&expected) {
                    verify_spinner.finish();
                    bail!("SHA-256 mismatch for {asset_name}: expected {expected}, got {actual}");
                }
            }
            verify_spinner.finish();
        }

        let extract_spinner = Spinner::start_bar("Extracting update bundle...");
        let extract_dir = temp_root.join("extract");
        std::fs::create_dir_all(&extract_dir)?;
        extract_archive(&archive_path, &extract_dir).await?;

        let payload_dir = {
            let nested = extract_dir.join(&bundle_name);
            if nested.is_dir() { nested } else { extract_dir }
        };

        apply_bundle(&payload_dir, &install_dir, &exe_path)?;
        extract_spinner.finish();
        Ok::<(), anyhow::Error>(())
    }
    .await;

    let _ = std::fs::remove_dir_all(&temp_root);
    install_result?;

    println!(
        "Updated Dmanga: v{CURRENT_VERSION} -> {} ({})",
        release.tag_name,
        install_dir.display()
    );
    Ok(())
}

async fn fetch_target_release(client: &Client, include_prerelease: bool) -> Result<GitHubRelease> {
    let token = std::env::var("GITHUB_TOKEN")
        .or_else(|_| std::env::var("GH_TOKEN"))
        .ok()
        .filter(|t| !t.trim().is_empty());

    let apply_auth = |req: reqwest::RequestBuilder| -> reqwest::RequestBuilder {
        match token.as_deref() {
            Some(tok) => req.bearer_auth(tok.trim()),
            None => req,
        }
    };

    if !include_prerelease {
        let resp = apply_auth(client.get(format!("{REPO_API_BASE}/releases/latest")))
            .send()
            .await?;
        if resp.status().is_success() {
            return Ok(resp.json::<GitHubRelease>().await?);
        }
        if resp.status() != reqwest::StatusCode::NOT_FOUND {
            bail!("GitHub API returned HTTP {}", resp.status());
        }
    }

    let resp = apply_auth(client.get(format!("{REPO_API_BASE}/releases?per_page=15")))
        .send()
        .await?;
    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        bail!(
            "releases for 'bubz727/Dmanga' are unavailable (HTTP 404: repo may be private or have no published releases)"
        );
    }
    let releases: Vec<GitHubRelease> = resp.error_for_status()?.json().await?;

    releases
        .into_iter()
        .find(|r| !r.draft && (include_prerelease || !r.prerelease))
        .context("no published releases found on GitHub yet")
}

fn platform_asset_names() -> Result<(String, String)> {
    let os = match std::env::consts::OS {
        "windows" => "windows",
        "linux" => "linux",
        "macos" => "macos",
        other => bail!("unsupported OS '{other}'"),
    };
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "aarch64" => "arm64",
        other => bail!("unsupported architecture '{other}'"),
    };
    let bundle_name = format!("dmanga-{os}-{arch}");
    let ext = if os == "windows" { "zip" } else { "tar.gz" };
    Ok((bundle_name.clone(), format!("{bundle_name}.{ext}")))
}

async fn download_file(client: &Client, url: &str, dest: &Path) -> Result<()> {
    let mut resp = client.get(url).send().await?.error_for_status()?;
    let mut file = tokio::fs::File::create(dest).await?;
    while let Some(chunk) = resp.chunk().await? {
        tokio::io::AsyncWriteExt::write_all(&mut file, &chunk).await?;
    }
    tokio::io::AsyncWriteExt::flush(&mut file).await?;
    Ok(())
}

async fn extract_archive(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    let is_zip = archive_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"));

    if is_zip {
        let src = archive_path.to_path_buf();
        let dst = dest_dir.to_path_buf();
        tokio::task::spawn_blocking(move || extract_zip(&src, &dst)).await??;
        return Ok(());
    }

    let status = tokio::process::Command::new("tar")
        .arg("-xzf")
        .arg(archive_path)
        .arg("-C")
        .arg(dest_dir)
        .status()
        .await
        .context("failed to execute 'tar' to extract release archive")?;
    if !status.success() {
        bail!("'tar -xzf' exited with {status}");
    }
    Ok(())
}

fn extract_zip(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    let file = File::open(archive_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(rel_path) = entry.enclosed_name() else {
            continue;
        };
        let out_path = dest_dir.join(rel_path);
        if entry.is_dir() {
            std::fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut out = File::create(&out_path)?;
            std::io::copy(&mut entry, &mut out)?;
        }
    }
    Ok(())
}

fn apply_bundle(payload_dir: &Path, install_dir: &Path, current_exe: &Path) -> Result<()> {
    let exe_name = if cfg!(windows) {
        "dmanga.exe"
    } else {
        "dmanga"
    };
    let new_exe = payload_dir.join(exe_name);
    if !new_exe.is_file() {
        bail!("downloaded bundle is missing '{exe_name}'");
    }

    // 1. Replace executable safely (on Windows, rename running exe to .old first).
    #[cfg(windows)]
    {
        let backup = backup_exe_path(current_exe);
        if backup.exists() {
            let _ = std::fs::remove_file(&backup);
        }
        std::fs::rename(current_exe, &backup).with_context(|| {
            format!("failed to stage running binary '{}'", current_exe.display())
        })?;
        if let Err(err) = std::fs::copy(&new_exe, current_exe) {
            let _ = std::fs::rename(&backup, current_exe);
            return Err(err.into());
        }
    }

    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let staged = install_dir.join("dmanga.new");
        std::fs::copy(&new_exe, &staged)?;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
        std::fs::rename(&staged, current_exe)?;
    }

    // 2. Replace all sibling top-level files from the release bundle (engines, catalogs, etc.)
    // dynamically so future releases with new or renamed sidecar artifacts are always copied.
    let exe_name = new_exe.file_name().map(|n| n.to_os_string());
    for entry in std::fs::read_dir(payload_dir)? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let file_name = entry.file_name();
        if exe_name.as_ref() == Some(&file_name) {
            continue;
        }
        let name_str = file_name.to_string_lossy();
        let staged_file = install_dir.join(format!("{name_str}.new"));
        let target_file = install_dir.join(&file_name);
        std::fs::copy(&path, &staged_file)?;
        if target_file.exists() {
            let _ = std::fs::remove_file(&target_file);
        }
        std::fs::rename(&staged_file, &target_file)?;
        if name_str == "keiyoushi-engine.jar" {
            let legacy_jar = install_dir.join("dmanga-runner.jar");
            if legacy_jar.is_file() {
                let _ = std::fs::remove_file(&legacy_jar);
            }
        }
    }

    // 3. Replace bundled mini-JRE if included in bundle.
    let new_jre = payload_dir.join("jre");
    if new_jre.is_dir() {
        let target_jre = install_dir.join("jre");
        let staged_jre = install_dir.join("jre.new");
        let old_jre = install_dir.join("jre.old");
        if staged_jre.exists() {
            let _ = std::fs::remove_dir_all(&staged_jre);
        }
        if old_jre.exists() {
            let _ = std::fs::remove_dir_all(&old_jre);
        }
        copy_dir_recursive(&new_jre, &staged_jre)?;
        if target_jre.exists() {
            std::fs::rename(&target_jre, &old_jre)?;
        }
        if let Err(err) = std::fs::rename(&staged_jre, &target_jre) {
            if old_jre.exists() {
                let _ = std::fs::rename(&old_jre, &target_jre);
            }
            return Err(err.into());
        }
        if old_jre.exists() {
            let _ = std::fs::remove_dir_all(&old_jre);
        }
    }

    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &dst_path)?;
        } else {
            let mut src_file = File::open(entry.path())?;
            let mut dst_file = File::create(&dst_path)?;
            let mut buf = [0u8; 32 * 1024];
            loop {
                let n = src_file.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                dst_file.write_all(&buf[..n])?;
            }
            #[cfg(not(windows))]
            {
                if let Ok(meta) = entry.metadata() {
                    let _ = std::fs::set_permissions(&dst_path, meta.permissions());
                }
            }
        }
    }
    Ok(())
}

fn current_exe_clean() -> Result<PathBuf> {
    let exe = std::env::current_exe().context("could not resolve current executable path")?;
    let resolved = std::fs::canonicalize(&exe).unwrap_or(exe);
    #[cfg(windows)]
    {
        let s = resolved.to_string_lossy();
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            return Ok(PathBuf::from(stripped));
        }
    }
    Ok(resolved)
}

#[cfg(windows)]
fn backup_exe_path(exe: &Path) -> PathBuf {
    let mut name = exe.as_os_str().to_os_string();
    name.push(".old");
    PathBuf::from(name)
}

fn is_cargo_dev_dir(dir: &Path) -> bool {
    let Some(name) = dir.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let Some(parent_name) = dir
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
    else {
        return false;
    };
    parent_name.eq_ignore_ascii_case("target")
        && (name.eq_ignore_ascii_case("debug") || name.eq_ignore_ascii_case("release"))
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

fn parse_checksum_for_asset(checksums_text: &str, asset_name: &str) -> Option<String> {
    for line in checksums_text.lines() {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name == asset_name {
            return Some(hash.to_string());
        }
    }
    None
}

/// Minimal semantic version parser supporting `vMAJOR.MINOR.PATCH[-PRE]`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<PreIdent>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreIdent {
    Num(u64),
    Alpha(String),
}

impl SemVer {
    fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim().trim_start_matches(['v', 'V']);
        let (core, pre_str) = match trimmed.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (trimmed, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        let pre = match pre_str {
            Some(s) if !s.is_empty() => s
                .split('.')
                .map(|part| match part.parse::<u64>() {
                    Ok(n) => PreIdent::Num(n),
                    Err(_) => PreIdent::Alpha(part.to_ascii_lowercase()),
                })
                .collect(),
            _ => Vec::new(),
        };
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }
}

impl Ord for PreIdent {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Num(a), Self::Num(b)) => a.cmp(b),
            (Self::Alpha(a), Self::Alpha(b)) => a.cmp(b),
            (Self::Num(_), Self::Alpha(_)) => Ordering::Less,
            (Self::Alpha(_), Self::Num(_)) => Ordering::Greater,
        }
    }
}

impl PartialOrd for PreIdent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_and_prereleases_correctly() {
        let v1_beta = SemVer::parse("v1.0.0-beta.1").expect("v1 beta");
        let v2_a1 = SemVer::parse("2.0.0-alpha.1").expect("v2 alpha.1");
        let v2_a2 = SemVer::parse("v2.0.0-alpha.2").expect("v2 alpha.2");
        let v2_b1 = SemVer::parse("v2.0.0-beta.1").expect("v2 beta.1");
        let v2 = SemVer::parse("v2.0.0").expect("v2");

        assert!(v1_beta < v2_a1);
        assert!(v2_a1 < v2_a2);
        assert!(v2_a2 < v2_b1);
        assert!(v2_b1 < v2);
    }

    #[test]
    fn parses_sha256sums_lines() {
        let body = "\
deadbeef01  dmanga-linux-x86_64.tar.gz
cafebabe99 *dmanga-windows-x86_64.zip
";
        assert_eq!(
            parse_checksum_for_asset(body, "dmanga-windows-x86_64.zip").as_deref(),
            Some("cafebabe99")
        );
        assert_eq!(parse_checksum_for_asset(body, "missing.zip"), None);
    }

    #[test]
    fn detects_cargo_dev_target_dirs() {
        let debug_dir = PathBuf::from("repo").join("target").join("debug");
        let release_dir = PathBuf::from("repo").join("target").join("release");
        let install_dir = PathBuf::from("programs").join("Dmanga");
        assert!(is_cargo_dev_dir(&debug_dir));
        assert!(is_cargo_dev_dir(&release_dir));
        assert!(!is_cargo_dev_dir(&install_dir));
    }
}
