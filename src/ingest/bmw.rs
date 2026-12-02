use crate::ingest::bmw::authentication::authenticate;
use jiff::Timestamp;
use rumqttc::{AsyncClient, MqttOptions, Packet, QoS, Transport};
use tokio::time::Sleep;

use crate::{
    cli::{Cli, Commands},
    config::Config,
    ingest::bmw::{device_access_token::DeviceAccessToken, event::BmwEvent},
};
use std::{fs, sync::Arc, time::Duration};

mod authentication;
mod device_access_token;
mod device_code;
mod event;
mod proof_key;

pub async fn run(cfg: Arc<Config>, cli: Arc<Cli>) -> anyhow::Result<()> {
    match cli.command {
        Some(Commands::Stream) => stream(&cfg, &cli).await,
        None => {
            println!("No command, exiting");
            Ok(())
        }
    }
}

async fn stream(cfg: &Config, cli: &Cli) -> anyhow::Result<()> {
    let mut backoff = Duration::from_secs(1);
    loop {
        if cli.verbose {
            println!("Authenticating...");
        }

        match authenticate(cfg).await {
            Ok(token) => {
                match connect_and_stream(cfg, cli, &token).await {
                    Ok(()) => backoff = Duration::from_secs(1),
                    Err(e) => tracing::warn!(error = ?e, "BMW stream failed, reconnecting"),
                }

                if cli.verbose {
                    println!("Connection lost, backing off {:?}", backoff);
                }

                tokio::time::sleep(backoff).await;
                backoff = (backoff * 2).min(Duration::from_secs(300));
            }
            Err(e) => {
                return Err(e);
            }
        }
    }
}

async fn connect_and_stream(cfg: &Config, cli: &Cli, token: &DeviceAccessToken) -> anyhow::Result<()> {
    let mut eventloop = subscribe(cfg, cli, token).await?;

    let expiry = expiry_from_ttl(token);
    tokio::pin!(expiry);

    if cli.verbose {
        println!("Waiting for events...");
    }

    loop {
        tokio::select! {
            _ = &mut expiry => return Ok(()),
            ev = eventloop.poll() => {
                if let rumqttc::Event::Incoming(Packet::Publish(p)) = ev? {
                    if cli.capture {
                        capture(&p.payload)?;
                    }

                    let parsed: BmwEvent = serde_json::from_slice(&p.payload)?;
                    println!("{:?}", parsed);
                }
            }
        }
    }
}

async fn subscribe(cfg: &Config, cli: &Cli, token: &DeviceAccessToken) -> anyhow::Result<rumqttc::EventLoop> {
    let mut opts = MqttOptions::new(&cfg.client_id, "customer.streaming-cardata.bmwgroup.com", 9000);

    opts.set_credentials(&token.gcid, &token.id_token);
    opts.set_transport(Transport::tls_with_default_config());
    opts.set_keep_alive(Duration::from_secs(30));

    if cli.verbose {
        println!("Subscribing...");
    }

    let (client, eventloop) = AsyncClient::new(opts, 10);

    client
        .subscribe(format!("{}/{}", token.gcid, cli.vin), QoS::AtLeastOnce)
        .await?;

    Ok(eventloop)
}

fn expiry_from_ttl(token: &DeviceAccessToken) -> Sleep {
    let ttl = token.expires_at.duration_since(Timestamp::now());
    let ttl = Duration::try_from(ttl).unwrap_or(Duration::ZERO);

    tokio::time::sleep(ttl)
}

fn capture(payload: &[u8]) -> anyhow::Result<()> {
    let json: serde_json::Value = serde_json::from_slice(payload)?;
    let data = json.as_object().unwrap()["data"].as_object().unwrap();
    if data.len() != 1 {
        panic!("{json:#} contains more than one item in data");
    }

    let (key, value): (&String, &serde_json::Value) = data.iter().take(1).next().unwrap();
    let name = key.clone().replace(".", "-");

    fs::write(format!("{name}.json"), format!("{value:#}"))?;
    Ok(())
}
