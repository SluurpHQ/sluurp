//! A TURN relay in the server itself, for anything that connects browser to browser (WebRTC): the `calls`
//! plugin's video, a peer-to-peer transfer.
//!
//! Most connections are made browser to browser; the rest, behind strict firewalls,
//! need a relay that passes their packets on. What it passes is already
//! encrypted end to end, so it hears nothing. It starts when `SLUURP_TURN_IP`
//! names the address browsers reach it at; UDP `SLUURP_TURN_PORT` (3478) and
//! the relay ports 49160–49200 must be open there.
//!
//! Credentials are short-lived and made per person by `/api/relay/ice`, from a
//! secret made at start, so the relay is only for people signed in here.

use crate::api::Ctx;
use crate::error::{Error, Result};
use axum::Json;
use serde_json::{Value, json};
use std::net::IpAddr;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

const HOURS: u64 = 6;

struct Relay {
    ip: IpAddr,
    port: u16,
    secret: String,
}

static RELAY: OnceLock<Relay> = OnceLock::new();

/// Starts the relay when `SLUURP_TURN_IP` is set; logs and carries on when it cannot.
pub fn start() {
    let Some(ip) = std::env::var("SLUURP_TURN_IP").ok().and_then(|v| v.trim().parse::<IpAddr>().ok()) else { return };
    let port = std::env::var("SLUURP_TURN_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(3478);
    let bytes: [u8; 32] = rand::random();
    let secret = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let _ = RELAY.set(Relay { ip, port, secret: secret.clone() });
    tokio::spawn(async move {
        if let Err(e) = serve(ip, port, secret).await {
            tracing::warn!("relay on UDP {port}: {e}");
        }
    });
}

async fn serve(ip: IpAddr, port: u16, secret: String) -> std::result::Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use turn::auth::LongTermAuthHandler;
    use turn::relay::relay_range::RelayAddressGeneratorRanges;
    use turn::server::{Server, config::{ConnConfig, ServerConfig}};
    let conn = Arc::new(tokio::net::UdpSocket::bind(("0.0.0.0", port)).await?);
    let server = Server::new(ServerConfig {
        conn_configs: vec![ConnConfig {
            conn,
            relay_addr_generator: Box::new(RelayAddressGeneratorRanges {
                relay_address: ip,
                min_port: 49160,
                max_port: 49200,
                max_retries: 10,
                address: "0.0.0.0".into(),
                net: Arc::new(webrtc_util::vnet::net::Net::new(None)),
            }),
        }],
        realm: "sluurp".into(),
        auth_handler: Arc::new(LongTermAuthHandler::new(secret)),
        channel_bind_timeout: Duration::from_secs(0),
        alloc_close_notify: None,
    })
    .await?;
    tracing::info!("relay on UDP {port}, relaying as {ip}");
    std::future::pending::<()>().await;
    server.close().await?;
    Ok(())
}

/// GET /api/relay/ice: the relay, with credentials for the next hours, for a signed-in person.
pub async fn ice(ctx: Ctx) -> Result<Json<Value>> {
    if ctx.auth.id.is_none() {
        return Err(Error::Forbidden("sign in to use the relay".into()));
    }
    let Some(r) = RELAY.get() else { return Ok(Json(json!({ "iceServers": [] }))) };
    let (username, credential) = turn::auth::generate_long_term_credentials(&r.secret, Duration::from_secs(HOURS * 3600))
        .map_err(|e| Error::Other(anyhow::anyhow!("{e}")))?;
    let host = match r.ip {
        IpAddr::V6(v6) => format!("[{v6}]"),
        IpAddr::V4(v4) => v4.to_string(),
    };
    Ok(Json(json!({ "iceServers": [{ "urls": [format!("turn:{host}:{}?transport=udp", r.port)], "username": username, "credential": credential }] })))
}
