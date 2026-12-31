mod device;
mod mcp;
mod media;
mod vision;

use anyhow::{Context, Result, bail};
use std::time::Duration;

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    if args.next().is_some() {
        bail!("expected a single backend command");
    }
    let mut engine = mcp::Engine::new();
    match command.as_deref() {
        Some("mcp") => mcp::serve(engine).await,
        Some("media") => media::run().await,
        Some("status") => {
            let result = tokio::time::timeout(Duration::from_secs(8), engine.status()).await;
            match result {
                Ok(Ok(status)) => println!("{status}"),
                Ok(Err(error)) => println!(
                    "{}",
                    serde_json::json!({"ready":false,"error":error.to_string()})
                ),
                Err(error) => bail!("USB status timed out: {error}"),
            }
            Ok(())
        }
        Some("--version") => {
            println!("iphone-harness-backend {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => Err(anyhow::anyhow!("use mcp, media, status or --version"))
            .context("invalid backend command"),
    }
}
