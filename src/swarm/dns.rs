//! The swarm's nodes as DNS, for whatever balances requests in front of them (Caddy, HAProxy, Traefik,
//! nginx): a node that joins gets traffic, and one that stops answering stops getting it, with nothing
//! edited.
//!
//! ```text
//! sluurp serve --dns 127.0.0.1:8053 …
//!
//! reverse_proxy {
//!     dynamic a {
//!         name sluurp
//!         port 8090
//!         resolvers 127.0.0.1:8053
//!         refresh 5s
//!     }
//! }
//! ```
//!
//! - SRV (any name): each live node's web port, its target `<node>.sluurp.`, with the target's address.
//! - A (any other name): every live node's address.
//!
//! Live: this node, and the others that answered a ping in the last few seconds. Each node's web address
//! is what it said when it started (`--advertise`, else `--addr`).

use super::Node;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;

/// The nodes that would take a request now: their id and web address.
fn live(node: &Node) -> Vec<(u64, SocketAddr)> {
    let machine = node.store.machine();
    let seen = node.seen.lock().expect("seen").clone();
    let members: Vec<u64> = node.raft.metrics().borrow().membership_config.membership().nodes().map(|(id, _)| *id).collect();
    members
        .into_iter()
        .filter(|id| *id == node.identity.id || seen.get(id).is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(6)))
        // Only nodes whose code is for the agreed data model: one mid-upgrade is not sent requests.
        .filter(|id| node.in_step(*id))
        .filter_map(|id| {
            let web = machine.config.get(&format!("web:{id:016x}"))?.as_str()?.to_string();
            let addr = web.parse::<SocketAddr>().ok().or_else(|| std::net::ToSocketAddrs::to_socket_addrs(&web).ok()?.find(SocketAddr::is_ipv4))?;
            Some((id, addr))
        })
        .collect()
}

fn name(bytes: &[u8], mut at: usize) -> Option<(Vec<String>, usize)> {
    let mut labels = Vec::new();
    loop {
        let len = *bytes.get(at)? as usize;
        at += 1;
        if len == 0 {
            return Some((labels, at));
        }
        labels.push(String::from_utf8_lossy(bytes.get(at..at + len)?).to_lowercase());
        at += len;
    }
}

fn put_name(out: &mut Vec<u8>, labels: &[&str]) {
    for l in labels {
        out.push(l.len() as u8);
        out.extend_from_slice(l.as_bytes());
    }
    out.push(0);
}

fn record(out: &mut Vec<u8>, name: Option<&[&str]>, kind: u16, data: &[u8]) {
    match name {
        // The question's own name, by pointer.
        None => out.extend_from_slice(&[0xc0, 0x0c]),
        Some(labels) => put_name(out, labels),
    }
    out.extend_from_slice(&kind.to_be_bytes());
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&5u32.to_be_bytes());
    out.extend_from_slice(&(data.len() as u16).to_be_bytes());
    out.extend_from_slice(data);
}

fn ipv4(addr: &SocketAddr) -> [u8; 4] {
    match addr.ip() {
        IpAddr::V4(v4) => v4.octets(),
        IpAddr::V6(_) => Ipv4Addr::LOCALHOST.octets(),
    }
}

/// The answer to one query.
fn answer(node: &Node, query: &[u8]) -> Option<Vec<u8>> {
    if query.len() < 12 {
        return None;
    }
    let (labels, end) = name(query, 12)?;
    let kind = u16::from_be_bytes([*query.get(end)?, *query.get(end + 1)?]);
    let nodes = live(node);
    let mut answers: Vec<Vec<u8>> = Vec::new();
    let mut extra: Vec<Vec<u8>> = Vec::new();
    match kind {
        33 => {
            for (id, addr) in &nodes {
                let target = format!("{id:016x}");
                let mut data = Vec::new();
                data.extend_from_slice(&10u16.to_be_bytes());
                data.extend_from_slice(&10u16.to_be_bytes());
                data.extend_from_slice(&addr.port().to_be_bytes());
                put_name(&mut data, &[&target, "sluurp"]);
                let mut a = Vec::new();
                record(&mut a, None, 33, &data);
                answers.push(a);
                let mut b = Vec::new();
                record(&mut b, Some(&[&target, "sluurp"]), 1, &ipv4(addr));
                extra.push(b);
            }
        }
        1 => {
            // A node's own name answers with its address; any other, with all of them.
            let one: Vec<&(u64, SocketAddr)> = nodes.iter().filter(|(id, _)| labels.first().is_some_and(|l| *l == format!("{id:016x}"))).collect();
            for (_, addr) in if one.is_empty() { nodes.iter().collect() } else { one } {
                let mut a = Vec::new();
                record(&mut a, None, 1, &ipv4(addr));
                answers.push(a);
            }
        }
        _ => {}
    }
    let mut out = Vec::with_capacity(512);
    out.extend_from_slice(&query[0..2]);
    out.extend_from_slice(&[0x84, 0x00]);
    out.extend_from_slice(&1u16.to_be_bytes());
    out.extend_from_slice(&(answers.len() as u16).to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&(extra.len() as u16).to_be_bytes());
    out.extend_from_slice(&query[12..end + 4]);
    for a in answers.into_iter().chain(extra) {
        out.extend_from_slice(&a);
    }
    Some(out)
}

/// Answer DNS on `listen`, over UDP and TCP, until the process ends. TCP as well because some
/// resolvers use only it: Caddy's `resolvers` dial TCP unless written `udp/…`.
pub async fn serve(node: Arc<Node>, listen: &str) -> anyhow::Result<()> {
    let socket = tokio::net::UdpSocket::bind(listen).await?;
    let tcp = tokio::net::TcpListener::bind(listen).await?;
    tracing::info!(listen, "the swarm's nodes as DNS");
    let over_tcp = node.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = tcp.accept().await {
            tokio::spawn(answer_tcp(over_tcp.clone(), stream));
        }
    });
    let mut buf = [0u8; 512];
    loop {
        let (n, from) = socket.recv_from(&mut buf).await?;
        if let Some(reply) = answer(&node, &buf[..n]) {
            let _ = socket.send_to(&reply, from).await;
        }
    }
}

/// Queries over one TCP connection, each with its length before it, until the other side closes.
async fn answer_tcp(node: Arc<Node>, mut stream: tokio::net::TcpStream) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    loop {
        let Ok(len) = stream.read_u16().await else { return };
        let mut query = vec![0u8; len as usize];
        if stream.read_exact(&mut query).await.is_err() {
            return;
        }
        let Some(reply) = answer(&node, &query) else { return };
        let mut out = (reply.len() as u16).to_be_bytes().to_vec();
        out.extend_from_slice(&reply);
        if stream.write_all(&out).await.is_err() {
            return;
        }
    }
}
