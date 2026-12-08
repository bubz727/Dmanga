use std::sync::Arc;

use anyhow::{Result, bail};

use crate::cdp::CdpController;
use crate::cdp::cookies::CookieStore;
use crate::cli::ui::table::print_table;
use crate::providers::keiyoushi::store::ExtensionStore;
use crate::utils::host::normalize_host;

/// Manages interactive browser login, saved session listing, and cookie cleanup (`dmanga auth`).
pub async fn handle(
    store: &ExtensionStore,
    raw_url: Option<&str>,
    list: bool,
    clear: Option<&str>,
) -> Result<()> {
    store.paths().ensure_dirs().await?;
    let cookies = Arc::new(CookieStore::load(&store.paths().cookies_dir()).await?);

    if list {
        let sessions = cookies.list_sessions().await;
        if sessions.is_empty() {
            println!("No saved sessions or cookies.");
            return Ok(());
        }
        let rows: Vec<Vec<String>> = sessions
            .into_iter()
            .map(|(domain, session)| {
                let names = session
                    .cookies
                    .iter()
                    .map(|c| c.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                vec![domain, session.cookies.len().to_string(), names]
            })
            .collect();
        print_table(&["Domain", "Cookies", "Names"], &rows);
        return Ok(());
    }

    if let Some(target) = clear {
        let trimmed = target.trim();
        if trimmed.eq_ignore_ascii_case("all") {
            let removed = cookies.clear_all().await?;
            println!("Cleared {removed} saved domain session(s).");
            return Ok(());
        }
        let host = if trimmed.contains("://") {
            normalize_host(trimmed)?
        } else {
            trimmed.trim_start_matches('.').to_ascii_lowercase()
        };
        let removed = cookies.remove_domain(&host).await?;
        if removed == 0 {
            println!("No saved cookies found for '{host}'.");
        } else {
            println!("Cleared {removed} domain session(s) matching '{host}'.");
        }
        return Ok(());
    }

    let Some(raw_url) = raw_url else {
        bail!("provide a site URL to log in, or pass --list / --clear <domain|all>");
    };

    let cdp = CdpController::new(store.paths().root().join("browser-profile"), cookies);
    println!("Opening browser for {raw_url}...");
    println!("Log in to your account or complete any verification in the browser window.");
    println!("Press Enter here once finished to save session cookies (or Ctrl+C to cancel).");
    let solution = cdp.interactive_login(raw_url).await?;
    println!(
        "Session saved: {} cookie(s) stored (UA: {}).",
        solution.cookies.len(),
        solution.user_agent
    );
    Ok(())
}
