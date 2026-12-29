//! Coverage of an app's own code while its tests run (`sluurp test --coverage`):
//! the browser asked over its DevTools protocol for V8's precise coverage,
//! each module's ranges mapped back to its source lines through the source
//! map it is served with, and the lines reported, and written as LCOV.

use anyhow::Context;
use base64::Engine;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use tokio_tungstenite::tungstenite::Message;

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// One connection to the browser, and the page's session on it.
pub struct Cdp {
    socket: Socket,
    next: u64,
    session: Option<String>,
}

impl Cdp {
    /// Connected to a browser started with `--remote-debugging-port=0` and
    /// `--user-data-dir=dir`: its address read from the file it writes there.
    pub async fn connect(dir: &std::path::Path) -> anyhow::Result<Self> {
        let file = dir.join("DevToolsActivePort");
        let mut text = String::new();
        for _ in 0..100 {
            if let Ok(t) = std::fs::read_to_string(&file)
                && t.lines().count() >= 2
            {
                text = t;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        let mut lines = text.lines();
        let port = lines.next().context("the browser did not say where it listens")?.trim().to_string();
        let path = lines.next().context("the browser did not say where it listens")?.trim().to_string();
        let (socket, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}{path}")).await?;
        Ok(Self { socket, next: 0, session: None })
    }

    /// One command, and its answer (events on the way are let go).
    pub async fn call(&mut self, method: &str, params: Value) -> anyhow::Result<Value> {
        self.next += 1;
        let id = self.next;
        let mut ask = json!({ "id": id, "method": method, "params": params });
        if let Some(s) = &self.session {
            ask["sessionId"] = json!(s);
        }
        self.socket.send(Message::Text(ask.to_string().into())).await?;
        while let Some(msg) = self.socket.next().await {
            let Message::Text(text) = msg? else { continue };
            let v: Value = serde_json::from_str(&text)?;
            if v["id"].as_u64() == Some(id) {
                if let Some(e) = v.get("error") {
                    anyhow::bail!("{method}: {e}");
                }
                return Ok(v["result"].clone());
            }
        }
        anyhow::bail!("the browser went away")
    }

    /// Attached to the browser's first page: what later calls speak to.
    pub async fn attach_first_page(&mut self) -> anyhow::Result<()> {
        let mut page = None;
        for _ in 0..50 {
            let targets = self.call("Target.getTargets", json!({})).await?;
            page = targets["targetInfos"].as_array().and_then(|all| all.iter().find(|t| t["type"] == "page")).cloned();
            if page.is_some() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        let page = page.context("no page in the browser")?;
        let attached = self.call("Target.attachToTarget", json!({ "targetId": page["targetId"], "flatten": true })).await?;
        self.session = attached["sessionId"].as_str().map(str::to_string);
        Ok(())
    }

    /// Attached to the browser's first page, with coverage on, then sent to `url`.
    pub async fn cover_page(&mut self, url: &str) -> anyhow::Result<()> {
        self.attach_first_page().await?;
        self.call("Profiler.enable", json!({})).await?;
        self.call("Profiler.startPreciseCoverage", json!({ "callCount": true, "detailed": true })).await?;
        self.call("Page.navigate", json!({ "url": url })).await?;
        Ok(())
    }

    /// What ran, by script.
    pub async fn take(&mut self) -> anyhow::Result<Vec<Value>> {
        let got = self.call("Profiler.takePreciseCoverage", json!({})).await?;
        Ok(got["result"].as_array().cloned().unwrap_or_default())
    }
}

/// A source line's coverage: how many times its code ran (0: never).
pub type Lines = BTreeMap<u32, u64>;

fn vlq_decode(segment: &str) -> Vec<i64> {
    const DIGITS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let (mut value, mut shift) = (0i64, 0);
    for c in segment.bytes() {
        let Some(d) = DIGITS.iter().position(|&x| x == c) else { continue };
        let d = d as i64;
        value += (d & 31) << shift;
        if d & 32 != 0 {
            shift += 5;
        } else {
            out.push(if value & 1 == 1 { -(value >> 1) } else { value >> 1 });
            value = 0;
            shift = 0;
        }
    }
    out
}

/// A served module's coverage, by line of the file it was compiled from:
/// `js` as served (with its inline source map), `functions` as V8 said.
pub fn lines_of(js: &str, functions: &[Value]) -> Option<(String, Lines)> {
    let map_at = js.rfind("//# sourceMappingURL=data:")?;
    let data = &js[map_at..];
    let b64 = data.split("base64,").nth(1)?.lines().next()?.trim();
    let map: Value = serde_json::from_slice(&base64::engine::general_purpose::STANDARD.decode(b64).ok()?).ok()?;
    let source = map["sources"].as_array()?.first()?.as_str()?.to_string();
    let mappings = map["mappings"].as_str()?;

    // How many times each UTF-16 unit ran: outer ranges first, the inner ones after them override.
    let units: Vec<u16> = js.encode_utf16().collect();
    let mut count = vec![0u64; units.len() + 1];
    let mut ranges: Vec<(usize, usize, u64)> = functions
        .iter()
        .flat_map(|f| f["ranges"].as_array().cloned().unwrap_or_default())
        .filter_map(|r| Some((r["startOffset"].as_u64()? as usize, r["endOffset"].as_u64()? as usize, r["count"].as_u64()?)))
        .collect();
    ranges.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    for (s, e, c) in ranges {
        for slot in count.iter_mut().take(e.min(units.len())).skip(s) {
            *slot = c;
        }
    }
    // Where each generated line starts, in UTF-16 units.
    let mut starts = vec![0usize];
    for (i, &u) in units.iter().enumerate() {
        if u == b'\n' as u16 {
            starts.push(i + 1);
        }
    }

    let mut lines = Lines::new();
    let mut src_line = 0i64;
    let mut source_index = 0i64;
    for (gen_line, group) in mappings.split(';').enumerate() {
        let mut gen_col = 0i64;
        for seg in group.split(',').filter(|s| !s.is_empty()) {
            let v = vlq_decode(seg);
            if v.is_empty() {
                continue;
            }
            gen_col += v[0];
            if v.len() >= 4 {
                source_index += v[1];
                src_line += v[2];
                if source_index != 0 {
                    continue;
                }
                let Some(&start) = starts.get(gen_line) else { continue };
                let at = start + gen_col.max(0) as usize;
                let ran = *count.get(at).unwrap_or(&0);
                let line = (src_line + 1) as u32;
                let e = lines.entry(line).or_insert(0);
                *e = (*e).max(ran);
            }
        }
    }
    Some((source, lines))
}

/// LCOV, as coverage tools read it.
pub fn lcov(files: &BTreeMap<String, Lines>) -> String {
    let mut out = String::new();
    for (file, lines) in files {
        out.push_str(&format!("SF:{file}\n"));
        for (line, n) in lines {
            out.push_str(&format!("DA:{line},{n}\n"));
        }
        let hit = lines.values().filter(|n| **n > 0).count();
        out.push_str(&format!("LF:{}\nLH:{hit}\nend_of_record\n", lines.len()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vlq_reads_what_the_compiler_writes() {
        assert_eq!(vlq_decode("AAAA"), vec![0, 0, 0, 0]);
        assert_eq!(vlq_decode("AACA"), vec![0, 0, 1, 0]);
        assert_eq!(vlq_decode("gBAAA"), vec![16, 0, 0, 0]);
        assert_eq!(vlq_decode("D"), vec![-1]);
    }
}
