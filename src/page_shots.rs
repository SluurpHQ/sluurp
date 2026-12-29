//! `look_at_page` and `measure_page` for agents: a page of the app at several widths at once (a phone, a
//! tablet, a desktop). Looked at, as screenshots cut into slices short enough to read; measured, as numbers
//! (each part's box, spacing, layout and type) with what clashes: text over text, controls over controls,
//! spills, cut text, small targets and type, weak contrast. In a headless browser of its own, over its
//! DevTools protocol, so it needs no admin open.

use crate::coverage::Cdp;
use serde_json::{Value, json};
use std::time::Duration;

/// One picture: a slice of the page at one width (a JPEG, base64), and a line about it.
pub struct Shot {
    pub jpeg: String,
    pub note: String,
}

/// What to look at, and how.
pub struct Look {
    pub widths: Vec<u32>,
    /// Only this element (a CSS selector), not the whole page.
    pub selector: Option<String>,
    /// "light" or "dark": the colour scheme the page is told the reader prefers.
    pub scheme: Option<String>,
    /// One tall picture per width instead of slices.
    pub whole: bool,
}

/// The most slices a width is cut into; past them the page is said to go on.
const MOST_SLICES: u32 = 5;

/// A headless browser of its own, and the folder it keeps its profile in.
pub(crate) fn launch() -> Result<(std::process::Child, std::path::PathBuf), String> {
    let exe = crate::mcp_browser::browser().ok_or("no Chrome, Edge or Chromium on this machine (or set SLUURP_BROWSER)")?;
    let dir = std::env::temp_dir().join(format!("sluurp-look-{}-{}", std::process::id(), rand::random::<u32>()));
    let _ = std::fs::create_dir_all(&dir);
    let child = std::process::Command::new(&exe)
        .args(["--headless=new", "--disable-gpu", "--no-first-run", "--no-default-browser-check", "--hide-scrollbars", "--remote-debugging-port=0"])
        .arg(format!("--user-data-dir={}", dir.display()))
        .arg("about:blank")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", exe.display()))?;
    Ok((child, dir))
}

pub(crate) fn finish(mut child: std::process::Child, dir: &std::path::Path) {
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(dir);
}

fn url_of(origin: &str, path: &str) -> String {
    format!("{}/{}", origin.trim_end_matches('/'), path.trim_start_matches('/'))
}

pub async fn look(origin: &str, path: &str, how: &Look) -> Result<Vec<Shot>, String> {
    let (child, dir) = launch()?;
    let out = shots(&dir, &url_of(origin, path), how).await.map_err(|e| e.to_string());
    finish(child, &dir);
    out
}

/// The page as numbers at each width: its parts down to `depth`, then what clashes.
pub async fn measure(origin: &str, path: &str, widths: &[u32], selector: Option<&str>, depth: u32, scheme: Option<&str>) -> Result<String, String> {
    let (child, dir) = launch()?;
    let url = url_of(origin, path);
    let run = async {
        let mut cdp = start(&dir, scheme).await?;
        let mut out = Vec::new();
        for &width in widths {
            open(&mut cdp, &url, width).await?;
            let expr = format!("({})({}, {depth})", include_str!("page_measure.js"), serde_json::to_string(&selector)?);
            let got = cdp.call("Runtime.evaluate", json!({ "expression": expr, "returnByValue": true })).await?;
            let text = got["result"]["value"].as_str().map(str::to_string).unwrap_or_else(|| format!("could not measure: {}", got["exceptionDetails"]["exception"]["description"].as_str().unwrap_or("")));
            out.push(format!("=== {width}px\n{text}"));
        }
        anyhow::Ok(out.join("\n\n"))
    };
    let out = run.await.map_err(|e| e.to_string());
    finish(child, &dir);
    out
}

/// Connected, attached to the page, errors kept, the colour scheme set.
pub(crate) async fn start(dir: &std::path::Path, scheme: Option<&str>) -> anyhow::Result<Cdp> {
    let mut cdp = Cdp::connect(dir).await?;
    cdp.attach_first_page().await?;
    cdp.call("Runtime.enable", json!({})).await?;
    // Errors kept by the page itself: the protocol's events are not listened to.
    cdp.call("Page.addScriptToEvaluateOnNewDocument", json!({ "source": "window.__looked=[];addEventListener('error',e=>__looked.push(String(e.message)));addEventListener('unhandledrejection',e=>__looked.push(String(e.reason)))" })).await?;
    if let Some(scheme) = scheme {
        cdp.call("Emulation.setEmulatedMedia", json!({ "features": [{ "name": "prefers-color-scheme", "value": scheme }] })).await?;
    }
    Ok(cdp)
}

/// The page at this width, loaded and settled.
async fn open(cdp: &mut Cdp, url: &str, width: u32) -> anyhow::Result<()> {
    cdp.call("Emulation.setDeviceMetricsOverride", json!({ "width": width, "height": 844, "deviceScaleFactor": 1, "mobile": width < 768 })).await?;
    cdp.call("Page.navigate", json!({ "url": url })).await?;
    for _ in 0..100 {
        let r = cdp.call("Runtime.evaluate", json!({ "expression": "document.readyState", "returnByValue": true })).await?;
        if r["result"]["value"] == "complete" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_millis(400)).await;
    let _ = cdp.call("Runtime.evaluate", json!({ "expression": SETTLE, "awaitPromise": true, "timeout": 15000 })).await;
    Ok(())
}

/// Settled: scrolled through once so lazy images load, then the fonts and images waited for.
const SETTLE: &str = "(async()=>{const d=document.documentElement;for(let y=0;y<d.scrollHeight;y+=innerHeight){scrollTo(0,y);await new Promise(r=>setTimeout(r,50))}scrollTo(0,0);await document.fonts.ready;await Promise.all([...document.images].filter(i=>!i.complete).map(i=>new Promise(r=>{i.addEventListener('load',r);i.addEventListener('error',r);setTimeout(r,4000)})));await new Promise(r=>setTimeout(r,300));return 1})()";

/// The page's facts: its height, sideways overflow, errors, the box asked for, and text that runs into
/// other text (two visible runs of text, neither inside the other, whose lines cross).
const FACTS: &str = r#"(sel=>{const d=document.documentElement;let box=null;if(sel){const el=document.querySelector(sel);if(el){const r=el.getBoundingClientRect();box={x:Math.max(0,r.left),y:Math.max(0,r.top+scrollY),w:Math.min(r.width,innerWidth),h:r.height}}}
const runs=[];const walk=document.createTreeWalker(document.body,NodeFilter.SHOW_TEXT);let n;while((n=walk.nextNode())&&runs.length<600){const t=n.textContent.trim();if(!t)continue;const el=n.parentElement;if(el.closest('details:not([open])')&&!el.closest('summary'))continue;const cs=getComputedStyle(el);if(cs.visibility==='hidden'||+cs.opacity===0||el.closest('[aria-hidden=true]'))continue;const range=document.createRange();range.selectNodeContents(n);for(const r of range.getClientRects()){if(r.width>2&&r.height>2)runs.push({el,t:t.slice(0,40),r})}}
const hits=[];for(let i=0;i<runs.length&&hits.length<8;i++)for(let j=i+1;j<runs.length;j++){const a=runs[i],b=runs[j];if(a.el===b.el||a.el.contains(b.el)||b.el.contains(a.el))continue;const w=Math.min(a.r.right,b.r.right)-Math.max(a.r.left,b.r.left),g=r=>[r.top+r.height*0.22,r.bottom-r.height*0.22],[at,ab]=g(a.r),[bt,bb]=g(b.r),h=Math.min(ab,bb)-Math.max(at,bt);if(w>3&&h>1){hits.push(`"${a.t}" × "${b.t}" at y ${Math.round(a.r.top+scrollY)}`);break}}
return JSON.stringify({h:d.scrollHeight,over:d.scrollWidth-innerWidth,errors:window.__looked||[],box,overlaps:hits})})"#;

async fn shots(dir: &std::path::Path, url: &str, how: &Look) -> anyhow::Result<Vec<Shot>> {
    let mut cdp = start(dir, how.scheme.as_deref()).await?;
    let mut out = Vec::new();
    for &width in &how.widths {
        open(&mut cdp, url, width).await?;
        let expr = format!("{FACTS}({})", serde_json::to_string(&how.selector).unwrap_or("null".into()));
        let facts = cdp.call("Runtime.evaluate", json!({ "expression": expr, "returnByValue": true })).await?;
        let facts: Value = serde_json::from_str(facts["result"]["value"].as_str().unwrap_or("{}")).unwrap_or_default();

        // What is shot: the element asked for, or the whole page.
        let (x, top, w, height) = match (&how.selector, facts["box"].as_object()) {
            (Some(_), Some(b)) => (b["x"].as_f64().unwrap_or(0.0), b["y"].as_f64().unwrap_or(0.0), b["w"].as_f64().unwrap_or(width as f64), b["h"].as_f64().unwrap_or(0.0)),
            (Some(sel), None) => {
                out.push(Shot { jpeg: String::new(), note: format!("{width}px: nothing matches {sel}") });
                continue;
            }
            _ => (0.0, 0.0, width as f64, facts["h"].as_f64().unwrap_or(844.0)),
        };
        let height = height.clamp(1.0, 16000.0);
        // Slices a reader can take in at once: about a screen and a half tall, never narrower than wide.
        let slice = if how.whole { height } else { (width as f64 * 1.6).max(1100.0).max(height / MOST_SLICES as f64) };
        let count = ((height / slice).ceil() as u32).clamp(1, MOST_SLICES);

        let mut said = format!("{width}px: {}px tall", height.round());
        if let Some(over) = facts["over"].as_i64().filter(|o| *o > 0) {
            said.push_str(&format!(", {over}px wider than the screen"));
        }
        let overlaps: Vec<&str> = facts["overlaps"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect()).unwrap_or_default();
        if !overlaps.is_empty() {
            said.push_str(&format!(", text runs into other text: {}", overlaps.join("; ")));
        }
        let errors: Vec<&str> = facts["errors"].as_array().map(|a| a.iter().filter_map(|v| v.as_str()).collect()).unwrap_or_default();
        if !errors.is_empty() {
            said.push_str(&format!(", errors: {}", errors.join(" | ")));
        }
        for i in 0..count {
            let from = top + i as f64 * slice;
            let h = (top + height - from).min(slice);
            let pic = cdp
                .call("Page.captureScreenshot", json!({ "format": "jpeg", "quality": 75, "captureBeyondViewport": true, "clip": { "x": x, "y": from, "width": w, "height": h.max(1.0), "scale": 1 } }))
                .await?;
            let part = if count > 1 { format!(" — part {} of {count}, {}–{}px", i + 1, (from - top).round(), (from - top + h).round()) } else { String::new() };
            let rest = if i + 1 == count && from + h < top + height - 1.0 { format!(" (the page goes on to {}px; ask for a selector to see further)", height.round()) } else { String::new() };
            let note = if i == 0 { format!("{said}{part}{rest}") } else { format!("{width}px{part}{rest}") };
            out.push(Shot { jpeg: pic["data"].as_str().unwrap_or("").to_string(), note });
        }
    }
    Ok(out)
}
