use std::sync::Arc;

use anyhow::Result;

use crate::cdp::CdpController;
use crate::cdp::cookies::CookieStore;
use crate::repo::ExtensionStore;

/// Opens a visible browser window so the user can complete Cloudflare or site verification.
pub async fn handle(store: &ExtensionStore, raw_url: &str) -> Result<()> {
    store.paths().ensure_dirs().await?;
    let cookies = Arc::new(CookieStore::load(&store.paths().cookies_dir()).await?);
    let cdp = CdpController::new(store.paths().root().join("browser-profile"), cookies);
    println!("Opening visible browser for {raw_url}...");
    println!(
        "Complete any Cloudflare verification in the browser window; Dmanga will save the cookies automatically."
    );
    let solution = cdp.solve_cloudflare(raw_url, None).await?;
    println!(
        "Verification complete: saved {} cookie(s) (UA: {}).",
        solution.cookies.len(),
        solution.user_agent
    );
    Ok(())
}
