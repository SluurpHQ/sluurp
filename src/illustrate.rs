//! `illustrate` for agents: an SVG illustration drawn by the kit's own `sluurp/kit/illustration.js` in the
//! headless browser (the same code a page draws with), answered as its SVG and a picture of it, and saved
//! into the app's `images/` when named.

use crate::page_shots::{finish, launch, start};
use serde_json::{Value, json};
use std::time::Duration;

/// The SVG, and a PNG of it (base64).
pub async fn draw(origin: &str, kind: &str, options: &Value) -> Result<(String, String), String> {
    let (child, dir) = launch()?;
    let run = async {
        let mut cdp = start(&dir, None).await?;
        // A page of the app, for its import map: `sluurp/kit/…` resolves as it does for the app.
        cdp.call("Page.navigate", json!({ "url": format!("{}/", origin.trim_end_matches('/')) })).await?;
        for _ in 0..50 {
            let r = cdp.call("Runtime.evaluate", json!({ "expression": "document.readyState", "returnByValue": true })).await?;
            if r["result"]["value"] == "complete" {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let expr = format!(
            "import('sluurp/kit/illustration.js').then(m=>{{const s=m.illustrate({},{});document.documentElement.innerHTML='<body style=\"margin:0;background:#f4f4f2\"><div id=\"pic\" style=\"display:inline-block;padding:16px\">'+s+'</div></body>';return s}})",
            serde_json::to_string(kind)?,
            options
        );
        let got = cdp.call("Runtime.evaluate", json!({ "expression": expr, "awaitPromise": true, "returnByValue": true })).await?;
        let svg = got["result"]["value"].as_str().map(str::to_string).ok_or_else(|| anyhow::anyhow!("could not draw it: {}", got["exceptionDetails"]["exception"]["description"].as_str().unwrap_or("")))?;
        tokio::time::sleep(Duration::from_millis(150)).await;
        let rect = cdp.call("Runtime.evaluate", json!({ "expression": "JSON.stringify(document.getElementById('pic').getBoundingClientRect())", "returnByValue": true })).await?;
        let rect: Value = serde_json::from_str(rect["result"]["value"].as_str().unwrap_or("{}")).unwrap_or_default();
        let pic = cdp
            .call("Page.captureScreenshot", json!({ "format": "png", "captureBeyondViewport": true, "clip": { "x": 0, "y": 0, "width": rect["width"].as_f64().unwrap_or(400.0), "height": rect["height"].as_f64().unwrap_or(400.0), "scale": 1 } }))
            .await?;
        anyhow::Ok((svg, pic["data"].as_str().unwrap_or("").to_string()))
    };
    let out = run.await.map_err(|e| e.to_string());
    finish(child, &dir);
    out
}

/// The drawing kept as `app/images/<name>.svg`.
pub fn save(app: &std::path::Path, name: &str, svg: &str) -> Result<String, String> {
    let name = name.trim().to_lowercase().replace(' ', "-");
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(format!("{name:?}: a name is letters, digits and dashes"));
    }
    let dir = app.join("images");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(format!("{name}.svg")), svg).map_err(|e| e.to_string())?;
    Ok(format!("/images/{name}.svg"))
}
