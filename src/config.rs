use anyhow::Context;
use std::env;

#[derive(Debug, Clone)]
pub struct Config {
    pub client_id: String,
}

fn var(name: &str) -> anyhow::Result<String> {
    env::var(name).with_context(|| format!("missing environment variable {name}"))
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        Ok(Self {
            client_id: var("BMW_CLIENT_ID")?,
        })
    }
}
