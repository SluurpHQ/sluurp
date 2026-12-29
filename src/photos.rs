//! Photos for an app, for agents: `find_photos` searches Unsplash and answers with a numbered contact sheet
//! (one picture of the candidates, to choose by eye) and a list of them; `add_photo` downloads the chosen one
//! into the app's `images/` folder and keeps its credit in `images/credits.json`.
//!
//! With an Unsplash API key (`UNSPLASH_ACCESS_KEY`, as any setting) the search is Unsplash's API; without
//! one, Unsplash's search page read in a headless browser (a plain request meets its bot check).

use crate::coverage::Cdp;
use crate::page_shots::{finish, launch, start};
use serde_json::{Value, json};
use std::time::Duration;

/// One candidate: Unsplash's photo slug (`1471943311424-646960669fbc`), what it shows, who took it.
pub struct Found {
    pub slug: String,
    pub alt: String,
    pub by: String,
}

/// The search, and the contact sheet of what it found (a JPEG, base64).
pub async fn find(db: &dyn crate::storage::Storage, query: &str, count: usize, orientation: Option<&str>) -> Result<(Vec<Found>, String), String> {
    let (child, dir) = launch()?;
    let run = async {
        let mut cdp = start(&dir, None).await?;
        let found = match crate::config::value(db, "UNSPLASH_ACCESS_KEY").await.filter(|k| !k.is_empty()) {
            Some(key) => by_api(&key, query, count, orientation).await?,
            None => by_page(&mut cdp, query, count, orientation).await?,
        };
        let sheet = sheet(&mut cdp, &found).await?;
        anyhow::Ok((found, sheet))
    };
    let out = run.await.map_err(|e| e.to_string());
    finish(child, &dir);
    out
}

async fn by_api(key: &str, query: &str, count: usize, orientation: Option<&str>) -> anyhow::Result<Vec<Found>> {
    let mut url = reqwest::Url::parse("https://api.unsplash.com/search/photos")?;
    url.query_pairs_mut().append_pair("query", query).append_pair("per_page", &count.min(30).to_string()).append_pair("content_filter", "high");
    if let Some(o) = orientation {
        url.query_pairs_mut().append_pair("orientation", o);
    }
    let got: Value = reqwest::Client::new().get(url).header("Authorization", format!("Client-ID {key}")).header("Accept-Version", "v1").send().await?.error_for_status()?.json().await?;
    Ok(got["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["premium"].as_bool() != Some(true))
        .filter_map(|r| {
            let raw = r["urls"]["raw"].as_str()?;
            let slug = raw.split("/photo-").nth(1)?.split('?').next()?.to_string();
            Some(Found { slug, alt: r["alt_description"].as_str().unwrap_or("").to_string(), by: r["user"]["name"].as_str().unwrap_or("").to_string() })
        })
        .take(count)
        .collect())
}

/// The free photos on Unsplash's search page, as the page shows them (Unsplash+ ones left out).
const READ_PAGE: &str = r#"JSON.stringify([...document.querySelectorAll('figure')].map(f=>{const i=f.querySelector('img[src*="images.unsplash.com/photo-"]');if(!i)return null;const a=f.querySelector('a[href^="/@"]');return{slug:i.src.split('/photo-')[1].split('?')[0],alt:i.alt||'',by:(a&&a.textContent||'').trim()}}).filter(Boolean))"#;

async fn by_page(cdp: &mut Cdp, query: &str, count: usize, orientation: Option<&str>) -> anyhow::Result<Vec<Found>> {
    let words: String = query.split_whitespace().collect::<Vec<_>>().join("-");
    let mut url = format!("https://unsplash.com/s/photos/{}?license=free", urlencoding(&words));
    if let Some(o) = orientation {
        url.push_str(&format!("&orientation={o}"));
    }
    cdp.call("Emulation.setDeviceMetricsOverride", json!({ "width": 1400, "height": 1000, "deviceScaleFactor": 1, "mobile": false })).await?;
    // Headless Chrome names itself in its user agent, and the bot check turns that away: the browser's own
    // agent, as it reads when it has a window.
    let own = cdp.call("Browser.getVersion", json!({})).await?;
    let agent = own["userAgent"].as_str().unwrap_or("").replace("HeadlessChrome", "Chrome");
    cdp.call("Emulation.setUserAgentOverride", json!({ "userAgent": agent })).await?;
    cdp.call("Page.navigate", json!({ "url": url })).await?;
    // The bot check solves itself in a moment, then the results come.
    let mut found: Vec<Value> = Vec::new();
    for _ in 0..60 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        let got = cdp.call("Runtime.evaluate", json!({ "expression": READ_PAGE, "returnByValue": true })).await;
        if let Ok(v) = got {
            found = serde_json::from_str(v["result"]["value"].as_str().unwrap_or("[]")).unwrap_or_default();
            if found.len() >= count.min(12) {
                break;
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    Ok(found
        .into_iter()
        .filter_map(|f| Some(Found { slug: f["slug"].as_str()?.to_string(), alt: f["alt"].as_str().unwrap_or("").to_string(), by: f["by"].as_str().unwrap_or("").to_string() }))
        .filter(|f| seen.insert(f.slug.clone()))
        .take(count)
        .collect())
}

fn urlencoding(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b == b'-' { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The candidates as one picture: numbered squares in rows of eight, to compare light, framing and fit.
async fn sheet(cdp: &mut Cdp, found: &[Found]) -> anyhow::Result<String> {
    if found.is_empty() {
        return Ok(String::new());
    }
    let cells: String = found
        .iter()
        .enumerate()
        .map(|(i, f)| format!(r#"<div style="position:relative"><img style="width:100%;aspect-ratio:1;object-fit:cover;display:block" src="https://images.unsplash.com/photo-{}?w=300&q=60&auto=format&fit=crop"><b style="position:absolute;top:4px;left:4px;background:#000b;color:#fff;padding:2px 7px;font:600 15px sans-serif">{}</b></div>"#, f.slug, i + 1))
        .collect();
    cdp.call("Emulation.setDeviceMetricsOverride", json!({ "width": 1600, "height": 900, "deviceScaleFactor": 1, "mobile": false })).await?;
    cdp.call("Page.navigate", json!({ "url": "about:blank" })).await?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let html = format!(r#"<div style="display:grid;grid-template-columns:repeat(8,1fr);gap:6px;background:#222">{cells}</div>"#);
    let fill = format!("document.body.style.margin='0';document.body.style.background='#222';document.body.innerHTML={};Promise.all([...document.images].map(i=>i.complete?1:new Promise(r=>{{i.onload=i.onerror=r;setTimeout(r,8000)}}))).then(()=>Math.ceil(document.body.firstElementChild.getBoundingClientRect().height))", serde_json::to_string(&html)?);
    let h = cdp.call("Runtime.evaluate", json!({ "expression": fill, "awaitPromise": true, "returnByValue": true })).await?;
    let height = h["result"]["value"].as_f64().unwrap_or(900.0).max(100.0);
    let pic = cdp.call("Page.captureScreenshot", json!({ "format": "jpeg", "quality": 80, "captureBeyondViewport": true, "clip": { "x": 0, "y": 0, "width": 1600, "height": height, "scale": 1 } })).await?;
    Ok(pic["data"].as_str().unwrap_or("").to_string())
}

/// The photo downloaded into `app/images/<name>.jpg` at `width`, and its credit kept beside it.
pub async fn add(app: &std::path::Path, slug: &str, name: &str, width: u32, by: &str) -> Result<String, String> {
    let ok = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !ok(slug) {
        return Err(format!("{slug:?} is not an Unsplash photo id (like 1471943311424-646960669fbc)"));
    }
    let name = name.trim().to_lowercase().replace(' ', "-");
    if !ok(&name) {
        return Err(format!("{name:?}: a name is letters, digits and dashes"));
    }
    let url = format!("https://images.unsplash.com/photo-{slug}?w={}&q=80&fm=jpg&fit=max", width.clamp(320, 3200));
    let bytes = reqwest::get(&url).await.and_then(|r| r.error_for_status()).map_err(|e| e.to_string())?.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() < 1000 {
        return Err(format!("Unsplash gave no picture for {slug}"));
    }
    let dir = app.join("images");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(format!("{name}.jpg")), &bytes).map_err(|e| e.to_string())?;
    // Who took it, for the page's credits.
    let credits_file = dir.join("credits.json");
    let mut credits: Value = std::fs::read_to_string(&credits_file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({}));
    credits[format!("{name}.jpg")] = json!({ "unsplash": slug, "by": by, "source": format!("https://unsplash.com/photos/{slug}") });
    std::fs::write(&credits_file, serde_json::to_string_pretty(&credits).unwrap_or_default()).map_err(|e| e.to_string())?;
    Ok(format!("saved /images/{name}.jpg ({} KB, {} px wide){}; use it as <img src=\"/images/{name}.jpg\">. Credit \"Photos from Unsplash\" on the page; the photographer is kept in images/credits.json.", bytes.len() / 1024, width, if by.is_empty() { String::new() } else { format!(", by {by}") }))
}
