use url::Url;

use crate::error::{DmangaError, Result};

/// Normalizes a URL host by lowercasing and stripping a leading `www.` prefix.
pub fn normalize_host(raw_url: &str) -> Result<String> {
    let parsed = Url::parse(raw_url)
        .map_err(|e| DmangaError::InvalidUrl(raw_url.to_string(), e.to_string()))?;
    let host = parsed
        .host_str()
        .ok_or_else(|| DmangaError::InvalidUrl(raw_url.to_string(), "missing host".to_string()))?;
    let lower = host.to_ascii_lowercase();
    Ok(lower.strip_prefix("www.").unwrap_or(&lower).to_string())
}

const SHARED_HOSTING_SUFFIXES: &[&str] = &[
    "github.io",
    "blogspot.com",
    "wordpress.com",
    "netlify.app",
    "pages.dev",
    "vercel.app",
    "herokuapp.com",
    "tumblr.com",
];

/// Checks whether an input URL host matches a source's `home_url` host (exact or subdomain match).
pub fn host_matches(input_host: &str, home_url: &str) -> bool {
    let Ok(home_host) = normalize_host(home_url) else {
        return false;
    };
    input_host == home_host || input_host.ends_with(&format!(".{home_host}"))
}

/// Checks whether two hosts share the same registrable root domain (e.g. `v2.ikiru.wtf` and `v1.ikiru.wtf`),
/// excluding shared multi-tenant hosting suffixes like `github.io` or `blogspot.com`.
pub fn sibling_domain_matches(input_host: &str, home_url: &str) -> bool {
    let Ok(home_host) = normalize_host(home_url) else {
        return false;
    };
    let (Some(a), Some(b)) = (
        registrable_domain(input_host),
        registrable_domain(&home_host),
    ) else {
        return false;
    };
    a == b && !SHARED_HOSTING_SUFFIXES.contains(&a.as_str())
}

fn registrable_domain(host: &str) -> Option<String> {
    let parts: Vec<&str> = host.split('.').filter(|s| !s.is_empty()).collect();
    if parts.len() < 2 {
        return None;
    }
    let last2 = format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1]);
    // Handle common two-level public suffixes (e.g. co.jp, co.id, com.br, co.uk).
    let two_level = matches!(
        last2.as_str(),
        "co.jp" | "ne.jp" | "or.jp" | "co.id" | "or.id" | "com.br" | "co.uk" | "com.au" | "co.kr"
    );
    if two_level && parts.len() >= 3 {
        Some(format!(
            "{}.{}.{}",
            parts[parts.len() - 3],
            parts[parts.len() - 2],
            parts[parts.len() - 1]
        ))
    } else {
        Some(last2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_www_and_matches_subdomains() {
        assert_eq!(
            normalize_host("https://www.MangaDex.org/title/abc").unwrap(),
            "mangadex.org"
        );
        assert!(host_matches("mangadex.org", "https://mangadex.org"));
        assert!(host_matches("api.mangadex.org", "https://mangadex.org"));
        assert!(!host_matches("notmangadex.org", "https://mangadex.org"));
        assert!(sibling_domain_matches(
            "v2.ikiru.wtf",
            "https://v1.ikiru.wtf"
        ));
        assert!(!sibling_domain_matches(
            "a.github.io",
            "https://b.github.io"
        ));
    }
}
