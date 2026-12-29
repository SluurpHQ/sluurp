//! `sluurp cluster upgrade`: a release takes over from the node running on this machine, with no downtime and no
//! write lost.
//!
//! 1. A fresh data folder joins the cluster (`join`): the cluster's data is copied into it.
//! 2. `--start` starts the new release on it (a systemd unit, a script); it is waited for until it votes and has
//!    caught up, and its health is checked.
//! 3. Handover: it takes the lead (`lead`) and makes the data model its code is for; the old node, its code now
//!    behind the model, serves no API and is left out of DNS (see `Node::in_step`). `--check` must answer.
//! 4. The old node leaves (`leave`) and `--stop-old` stops it.
//!
//! Anything failing before the handover rolls back: the new node is taken out, `--stop` stops it, and the old
//! node goes on as it was. After the handover the data model has moved on; a failure there is fixed forward.

use super::{Identity, ask, dir_of, join, order};
use anyhow::{Context, Result, anyhow, bail};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub struct Upgrade {
    /// The running node's data folder.
    pub old: PathBuf,
    /// The new node's data folder: empty, or not there yet.
    pub next: PathBuf,
    /// Where the new node's cluster port is reached (`host:port`), and where it takes web requests.
    pub cluster_addr: String,
    pub web: String,
    pub name: Option<String>,
    /// A path asked of the new node once it leads; must answer 2xx. `/api/health` unless said.
    pub check: String,
    /// Shell commands: start the new node; stop it (a rollback); stop the old one.
    pub start: String,
    pub stop: Option<String>,
    pub stop_old: Option<String>,
    pub timeout: Duration,
}

fn hook(what: &str, command: &str) -> Result<()> {
    println!("  {what}: {command}");
    // The command as written: on Windows handed to cmd raw, since its quoting is not the C runtime's.
    #[cfg(windows)]
    let status = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd").arg("/C").raw_arg(command).status()
    };
    #[cfg(not(windows))]
    let status = std::process::Command::new("sh").args(["-c", command]).status();
    let status = status.with_context(|| format!("running {what}"))?;
    if !status.success() {
        bail!("{what} failed ({status})");
    }
    Ok(())
}

async fn until<F, Fut>(what: &str, timeout: Duration, mut done: F) -> Result<()>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<bool>>,
{
    let started = Instant::now();
    let mut last = String::new();
    loop {
        match done().await {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(e) => last = format!(": {e:#}"),
        }
        if started.elapsed() > timeout {
            bail!("{what}: not within {}s{last}", timeout.as_secs());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

fn node_of(status: &Value, id: u64) -> Option<Value> {
    status["nodes"].as_array()?.iter().find(|n| n["id"].as_str() == Some(&id.to_string())).cloned()
}

fn id_of(data: &Path) -> Result<u64> {
    let identity: Identity = serde_json::from_str(&std::fs::read_to_string(dir_of(data).join("node.json")).context("no node here")?)?;
    Ok(identity.id)
}

async fn answers(web: &str, path: &str) -> Result<bool> {
    let res = reqwest::Client::new().get(format!("http://{web}{path}")).timeout(Duration::from_secs(5)).send().await?;
    Ok(res.status().is_success())
}

pub async fn run(u: Upgrade) -> Result<()> {
    if dir_of(&u.next).join("node.json").exists() {
        bail!("{} is a node already: the new release needs a fresh data folder", u.next.display());
    }
    let old_id = id_of(&u.old)?;
    let token = ask(&u.old, "token").await?["token"].as_str().map(str::to_string).ok_or_else(|| anyhow!("no join token from the running node"))?;

    println!("1/4 joining {} to the cluster, copying its data", u.next.display());
    std::fs::create_dir_all(&u.next)?;
    join(&u.next, &token, &u.cluster_addr, None, u.name.as_deref(), "").await?;
    let new_id = id_of(&u.next)?;

    println!("2/4 starting the new release");
    let prepared = async {
        hook("start", &u.start)?;
        until("the new node votes and has caught up", u.timeout, || async {
            let s = ask(&u.old, "status").await?;
            Ok(node_of(&s, new_id).is_some_and(|n| n["role"] == "voter" && n["behind"].as_u64().is_some_and(|b| b <= 10)))
        })
        .await?;
        until("the new node answers its health check", u.timeout, || answers(&u.web, "/api/health")).await?;
        anyhow::Ok(())
    }
    .await;
    if let Err(e) = prepared {
        println!("rolling back: {e:#}");
        rollback(&u).await;
        return Err(e.context("the upgrade was rolled back; the running node is as it was"));
    }

    println!("3/4 handing over: the new release leads and makes its data model");
    if let Err(e) = order(&u.next, "lead").await {
        println!("rolling back: {e:#}");
        rollback(&u).await;
        return Err(e.context("the new node would not lead; the upgrade was rolled back"));
    }
    until("the new release has its data model and answers", u.timeout, || async {
        let s = ask(&u.next, "status").await?;
        let ready = node_of(&s, new_id).is_some_and(|n| n["waiting"] != true);
        Ok(ready && answers(&u.web, &u.check).await?)
    })
    .await
    .context("after the handover (the data model has moved on: fix forward)")?;

    println!("4/4 the old node leaves");
    order(&u.old, "leave").await.context("the old node would not leave")?;
    until("the old node is out of the cluster", u.timeout, || async {
        Ok(node_of(&ask(&u.next, "status").await?, old_id).is_none())
    })
    .await?;
    if let Some(stop) = &u.stop_old {
        hook("stop the old node", stop)?;
    }
    println!("upgraded: {} serves the cluster now", u.next.display());
    Ok(())
}

/// Before the handover: the new node taken out of the cluster and stopped; the old one goes on.
async fn rollback(u: &Upgrade) {
    if let Err(e) = order(&u.next, "leave").await {
        println!("  the new node could not leave by itself ({e:#}); it is taken out by the leader's watch");
    }
    if let Some(stop) = &u.stop {
        if let Err(e) = hook("stop the new node", stop) {
            println!("  {e:#}");
        }
    }
}
