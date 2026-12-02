use std::sync::Arc;

use tokio::task::JoinSet;

use crate::cli::Cli;
use crate::config::Config;
use clap::Parser;

mod cli;
mod config;
mod ingest;
mod storage;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();
    dotenvy::dotenv().ok();

    let shared_cli = Arc::new(Cli::parse());
    let shared_cfg = Arc::new(Config::from_env()?);

    let mut tasks = JoinSet::new();
    tasks.spawn(ingest::bmw::run(Arc::clone(&shared_cfg), Arc::clone(&shared_cli)));

    if let Some(res) = tasks.join_next().await {
        tracing::error!(?res, "a core task exited");
    }

    Ok(())
}
