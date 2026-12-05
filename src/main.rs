use anyhow::Result;

#[tokio::main]
async fn main() -> Result<()> {
    dmanga::cli::run().await
}
