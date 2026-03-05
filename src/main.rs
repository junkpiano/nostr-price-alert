mod app;
mod config;
mod data_client;
mod logic;
mod models;
mod nostr_client;
mod retry;
mod storage;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::app::{App, RunTarget};
use crate::config::AppConfig;

#[derive(Debug, Parser)]
#[command(name = "nostr-movers-bot")]
#[command(about = "Nostr Movers Bot for JP/US/Crypto")]
struct Cli {
    #[arg(long, default_value = "config.yaml")]
    config: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run jobs once immediately.
    RunOnce {
        #[arg(long, default_value = "all")]
        market: String,
    },
    /// Run periodic scheduler loop.
    Scheduler,
}

#[tokio::main]
async fn main() -> Result<()> {
    init_logging();

    let cli = Cli::parse();
    let cfg = AppConfig::load(&cli.config)?;
    let app = App::new(cfg)?;

    match cli.command {
        Command::RunOnce { market } => {
            let target = market.parse::<RunTarget>()?;
            app.run_once(target).await?;
        }
        Command::Scheduler => {
            app.run_scheduler().await?;
        }
    }

    Ok(())
}

fn init_logging() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,nostr_sdk=warn".into()),
        )
        .compact()
        .init();
}
