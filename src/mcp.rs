//! MCP: Sluurp as a Model Context Protocol server, for Claude Code, Cursor, Codex or any other agent.
//!
//! ```sh
//! claude mcp add --transport http sluurp http://localhost:8090/mcp --header "Authorization: Bearer <key>"
//! ```
//!
//! One endpoint, `POST /mcp`, speaking JSON-RPC as the Streamable HTTP transport has it (each answer a JSON
//! body; nothing streamed). The key is made in the admin (the Agents screen), shown once and kept only
//! as its SHA-256, and a request without it is refused.
//!
//! Two kinds of tools, as Lovable and Framer split theirs:
//!
//! * The server's own, always there: the components and their files (read, write, edit, search), compiling a
//!   file to see what is wrong with it, and the data model.
//! * The Storyboard's, while an admin has it open (as Framer's are while its editor is): the same tools its own
//!   agent has, looking at the frames, the design review, the tests, the Playground's code and frames. A
//!   call is handed to that tab (`/_/mcp-bridge`, a stream it reads) and its answer handed back.
//!
//! And a few prompts, as slash commands in the client: a new component, a component improved, a design fixed.

use crate::api::{AppState, Ctx};
use crate::error::{Error, Result};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{Value, json};
use sha2::Digest;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// Where the first key's digest was kept (read-write, the default project), in the default project's settings.
pub const KEY_SETTING: &str = "mcp.key";
/// The keys, in the default project's settings: each its digest, a name, read or write, and its project.
pub const KEYS_SETTING: &str = "mcp.keys";

/// A key as kept: never the key itself.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct Key {
    digest: String,
    name: String,
    /// "read": looks and reads, changes nothing; "write": everything.
    scope: String,
    project: String,
    at: u64,
}

async fn keys(control: &std::sync::Arc<dyn crate::storage::Storage>) -> Vec<Key> {
    let mut all: Vec<Key> = control.setting(KEYS_SETTING).await.ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    if let Some(old) = control.setting(KEY_SETTING).await.ok().flatten().filter(|s| !s.is_empty()) {
        all.push(Key { digest: old, name: "first key".into(), scope: "write".into(), project: crate::projects::DEFAULT_PROJECT.into(), at: 0 });
    }
    all
}

/// What a read key may call: it looks, reads and checks, and changes nothing.
const READS: &[&str] = &["list_components", "describe", "list_files", "read_file", "search_file", "check_compile", "data_model", "admin_screens", "open_admin_screen", "read_admin_page", "check_page", "look_at_page", "measure_page", "design_guide", "help", "find_photos", "illustrate", "admin_api", "look", "inspect", "hover", "screenshot", "list_frames", "list_devices", "kit_props", "get_code", "get_props", "review_design", "open_component", "set_layout", "zoom_canvas", "scroll", "list_screens", "go_to_screen", "read_frame", "search", "translations_missing"];
fn may(scope: &str, tool: &str, args: &Value) -> bool {
    if scope == "write" {
        return true;
    }
    plugin_reads().iter().any(|t| t == tool) || READS.contains(&tool) && (tool != "admin_api" || args["method"].as_str().unwrap_or("GET").eq_ignore_ascii_case("GET"))
}

/// An open admin that answers live tools: where its calls are sent, and the tools it said it has.
struct Bridge {
    tx: tokio::sync::mpsc::UnboundedSender<String>,
    tools: Vec<Value>,
    serial: u64,
}
/// Every open admin's, oldest first: each tab its own tools (one a version behind another, one with the Storyboard
/// open), so a call goes to the newest that has the tool it names.
static BRIDGES: LazyLock<Mutex<Vec<Bridge>>> = LazyLock::new(Default::default);

/// The live tools: every open admin's, the newest tab's where two name the same.
fn live_tools() -> Vec<Value> {
    let bridges = BRIDGES.lock().expect("bridges");
    let mut out: Vec<Value> = Vec::new();
    for b in bridges.iter().rev() {
        for t in &b.tools {
            if !out.iter().any(|o| o["name"] == t["name"]) {
                out.push(t.clone());
            }
        }
    }
    out
}
fn has_live(name: &str) -> bool {
    BRIDGES.lock().expect("bridges").iter().any(|b| b.tools.iter().any(|t| t["name"] == name))
}
static WAITING: LazyLock<Mutex<HashMap<u64, tokio::sync::oneshot::Sender<String>>>> = LazyLock::new(Default::default);
static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// What agents did, the latest last (200 kept): for the admin to watch, and to undo a file written.
struct Done {
    n: u64,
    at: u64,
    tool: String,
    args: String,
    ok: bool,
    said: String,
    /// A file written: its path, and what it held before (None: it was not there).
    undo: Option<(String, Option<String>)>,
    undone: bool,
}
static ACTIVITY: LazyLock<Mutex<std::collections::VecDeque<Done>>> = LazyLock::new(Default::default);
static DONE_N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}
fn short(v: &str, n: usize) -> String {
    if v.chars().count() <= n { v.to_string() } else { format!("{}…", v.chars().take(n).collect::<String>()) }
}
fn record(tool: &str, args: &Value, out: &std::result::Result<String, String>, undo: Option<(String, Option<String>)>) {
    // The file's text is not repeated here: what was asked, briefly.
    let mut shown = args.clone();
    if let Some(o) = shown.as_object_mut() {
        for k in ["content", "edits", "code"] {
            if let Some(v) = o.get_mut(k) {
                *v = json!(format!("({} characters)", v.to_string().len()));
            }
        }
    }
    let (ok, said) = match out {
        Ok(t) if t.contains("data:image/") => (true, "a picture".to_string()),
        Ok(t) => (true, short(t, 300)),
        Err(e) => (false, short(e, 300)),
    };
    let mut a = ACTIVITY.lock().expect("activity");
    a.push_back(Done { n: DONE_N.fetch_add(1, std::sync::atomic::Ordering::Relaxed), at: now_secs(), tool: tool.into(), args: short(&shown.to_string(), 300), ok, said, undo: if ok { undo } else { None }, undone: false });
    while a.len() > 200 {
        a.pop_front();
    }
}

fn digest(key: &str) -> String {
    sha2::Sha256::digest(key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required })
}

/// The server's own tools.
fn own_tools() -> Vec<Value> {
    let s = |d: &str| json!({ "type": "string", "description": d });
    vec![
        json!({ "name": "list_components", "description": "Every component in the Storyboard (the kit's and the app's own): its story file's served path. Read a story file to see its component's.", "inputSchema": obj(json!({}), &[]) }),
        json!({ "name": "read_file", "description": "A file by the path it is served at (/kit/button.tsx, /components/rating.tsx, /components/rating.stories.tsx), with line numbers. from/to (from 1) read only those lines.", "inputSchema": obj(json!({ "path": s("Served path"), "from": { "type": "number" }, "to": { "type": "number" } }), &["path"]) }),
        json!({ "name": "write_file", "description": "Write a whole file (TSX): a new component (/components/name.tsx) and its stories (/components/name.stories.tsx), with a default export of { title, component } and named stories, as the kit's are. Change an existing file with edit_file. The kit's own (/kit/…) only when asked. Compiled first: a file that does not compile is not written, and why is said.", "inputSchema": obj(json!({ "path": s("Served path, e.g. /components/rating.tsx"), "content": s("The whole file") }), &["path", "content"]) }),
        json!({ "name": "edit_file", "description": "Change part of a file: each edit replaces `old` (exact text, found once unless all is true) with `new`. Read the file first. Compiled before it is written.", "inputSchema": obj(json!({ "path": s("Served path"), "edits": { "type": "array", "items": obj(json!({ "old": s("Exact text now in the file"), "new": s("What replaces it"), "all": { "type": "boolean" } }), &["old", "new"]) } }), &["path", "edits"]) }),
        json!({ "name": "search_file", "description": "Each line of a file with this text or JavaScript regular expression, numbered.", "inputSchema": obj(json!({ "path": s("Served path"), "pattern": s("Text or regular expression") }), &["path", "pattern"]) }),
        json!({ "name": "check_compile", "description": "Compile TSX as the Playground does, without writing anything: what is wrong (with where), or that it compiles, and the kit's warnings.", "inputSchema": obj(json!({ "code": s("TSX") }), &["code"]) }),
        json!({ "name": "look_at_page", "description": "See a page of the app as people do, at several widths at once (by default a phone, a tablet and a desktop: 390, 768 and 1280), once its fonts and images have loaded. A long page comes in slices short enough to read, each saying which part it is. Each width says its height, whether it is wider than the screen, which text runs into other text, and any errors. Use it after changing a page, to check every size; give a selector to look closely at one part, or a scheme to see it light or dark.", "inputSchema": obj(json!({
            "path": s("The page's path, e.g. / or /about"),
            "widths": { "type": "array", "items": { "type": "number" }, "description": "Widths in pixels, up to six" },
            "selector": s("Only this part of the page: a CSS selector, e.g. #pricing or main > section:nth-of-type(3)"),
            "scheme": { "type": "string", "enum": ["light", "dark"], "description": "The colour scheme the reader prefers" },
            "whole": { "type": "boolean", "description": "One tall picture per width instead of slices" }
        }), &["path"]) }),
        json!({ "name": "measure_page", "description": "A page of the app as numbers, at several widths at once (by default 390, 768 and 1280): each part's box (x,y width×height), padding, flex or grid with its gaps, and for text the words, the typeface actually drawn, size/line height, weight and colour on its background. Then what clashes: text over text, controls over controls, parts spilling out of their parent or past the screen, text cut off, tap targets under 24px, text under 12px, and weak contrast. Exact and fast: use it to find and check layout problems, and look_at_page to see how it looks.", "inputSchema": obj(json!({
            "path": s("The page's path, e.g. / or /about"),
            "widths": { "type": "array", "items": { "type": "number" }, "description": "Widths in pixels, up to six" },
            "selector": s("Only this part of the page: a CSS selector, e.g. #pricing"),
            "depth": { "type": "number", "description": "How many levels of parts to list (default 6); clashes are looked for at every depth" },
            "scheme": { "type": "string", "enum": ["light", "dark"], "description": "The colour scheme the reader prefers" }
        }), &["path"]) }),
        json!({ "name": "design_guide", "description": "How to design a site or app on Sluurp so it looks good and works at every size: the way of working (measure, look, critique), photos, typefaces that worked for which places, colour and contrast, layout and rhythm, flourishes, words, and the checks before calling it done. Read it before designing or restyling a page.", "inputSchema": obj(json!({}), &[]) }),
        json!({ "name": "help", "description": "Sluurp's own docs (as sluurp.org has them, under plugin \"sluurp\") and the docs the app's installed plugins ship (how to set each up in the admin and use its client API in an app). Without arguments: every topic with its pages. With plugin and page: that page, as Markdown.", "inputSchema": obj(json!({
            "plugin": { "type": "string", "description": "A plugin's name, from the list" },
            "page": { "type": "string", "description": "One of its pages, from the list" },
        }), &[]) }),
        json!({ "name": "find_photos", "description": "Search Unsplash for free photos and see them: a numbered contact sheet (one picture of all the candidates, to compare light, framing and fit by eye) and a list of each one's id, what it shows and who took it. Choose by looking, for the site's one family of light and a row's one framing (see design_guide), then add_photo the ones chosen. Search in plain words for what should be seen, e.g. \"children hands painting\", \"honey jar rustic wood\".", "inputSchema": obj(json!({
            "query": s("What the photo should show"),
            "count": { "type": "number", "description": "How many candidates (default 16, at most 32)" },
            "orientation": { "type": "string", "enum": ["landscape", "portrait", "squarish"] }
        }), &["query"]) }),
        json!({ "name": "illustrate", "description": "Draw an SVG illustration in the page's colours, seeded (the same seed draws the same picture; change it for another): geometric characters on a ground line, a one-line face over a flat circle (with a mood), an organic blob (a backdrop or photo mask), sparkles, concentric rings, a dot grid, a squiggle, a scalloped badge, or a fan of shaded capsules. Answers the SVG and a picture of it; with a name, saves it as images/<name>.svg. On a page the same drawing is <Illustration kind=… /> from sluurp/kit/illustration.js.", "inputSchema": obj(json!({
            "kind": { "type": "string", "enum": ["characters", "face", "blob", "sparkle", "rings", "dots", "squiggle", "scallop", "capsules"] },
            "seed": { "type": "number" },
            "colours": { "type": "array", "items": { "type": "string" }, "description": "Fill colours as hex, in order of use" },
            "ink": s("Line and face colour, hex"),
            "mood": { "type": "string", "enum": ["happy", "calm", "sad", "surprised"] },
            "count": { "type": "number", "description": "How many characters, rings, dots across, capsules" },
            "shade": { "type": "boolean", "description": "A top light and a contact shadow on solid shapes" },
            "width": { "type": "number" },
            "height": { "type": "number" },
            "name": s("Save as images/<name>.svg")
        }), &["kind"]) }),
        json!({ "name": "add_photo", "description": "Download a photo found with find_photos into the app (images/<name>.jpg), so the site does not depend on Unsplash at run time, and keep its credit in images/credits.json. Answers the path to use in <img src>.", "inputSchema": obj(json!({
            "id": s("The photo's id from find_photos, e.g. 1471943311424-646960669fbc"),
            "name": s("The file's name, e.g. hero or honey"),
            "width": { "type": "number", "description": "Width in pixels (default 1600; 800 is enough for a card)" },
            "by": s("Who took it, from find_photos")
        }), &["id", "name"]) }),
        json!({ "name": "data_model", "description": "The app's collections and their fields, for a component that shows or edits records.", "inputSchema": obj(json!({}), &[]) }),
        json!({ "name": "describe", "description": "The app at a glance, in few words: its collections (fields as name:type, ! when required, and who may list, view, create, update and delete), its files by kind (routes, islands, components, functions, hooks, jobs), and the kit's modules. Read this first: change the schema with admin_api (POST /collections, PATCH /collections/{name}), files with write_file and edit_file.", "inputSchema": obj(json!({}), &[]) }),
        json!({ "name": "create_collection", "description": "Make a collection: its name, its fields ({name, type: text|number|bool|email|url|date|json|select|relation|file, required, values for select, relation for relation}) and its rules (list, view, create, update, delete: \"\" for anyone, a filter such as \"@request.auth.id != null\" for some, left out for admins only). Checked as the admin checks it.", "inputSchema": obj(json!({ "name": s("The collection's name"), "schema": { "type": "array", "items": { "type": "object" } }, "rules": { "type": "object" } }), &["name", "schema"]) }),
        json!({ "name": "update_collection", "description": "Change a collection: what is given replaces what it had (schema: the whole list of fields; rules: those named). Checked as the admin checks it.", "inputSchema": obj(json!({ "name": s("The collection's name"), "schema": { "type": "array", "items": { "type": "object" } }, "rules": { "type": "object" } }), &["name"]) }),
        json!({ "name": "list_files", "description": "Every file of the app, by the path read_file and edit_file take (/routes/index.tsx, /islands/x.tsx…).", "inputSchema": obj(json!({}), &[]) }),
    ]
}

/// How to design on Sluurp: what was learned building and critiquing real pages, kept up to date.
const DESIGN_GUIDE: &str = include_str!("design_guide.md");

fn prompts() -> Vec<Value> {
    vec![
        json!({ "name": "translate", "description": "Translate the app's missing words: find what is missing, translate it in the app's voice, and leave it as drafts for a person to review and apply.", "arguments": [{ "name": "language", "description": "A language to fill in, e.g. fr; every one missing words when left out", "required": false }] }),
        json!({ "name": "design", "description": "Design or restyle a page: the design guide, then build, measure and look at every width until nothing clashes.", "arguments": [{ "name": "what", "description": "The site or page, and who it is for", "required": true }] }),
        json!({ "name": "new-component", "description": "Make a new component with its stories, look at it at every size, review its design and test it.", "arguments": [{ "name": "what", "description": "What it is and does", "required": true }] }),
        json!({ "name": "improve-component", "description": "Improve a component: its design at every size, its accessibility, its tests.", "arguments": [{ "name": "name", "description": "The component", "required": true }] }),
        json!({ "name": "fix-design", "description": "Review a component's design in every frame and fix what is found, until nothing is left.", "arguments": [{ "name": "name", "description": "The component", "required": true }] }),
    ]
}

fn prompt_text(name: &str, args: &Value) -> Option<String> {
    let a = |k: &str| args[k].as_str().unwrap_or("").to_string();
    Some(match name {
        "design" => format!("Design this on Sluurp: {}.\n\n{DESIGN_GUIDE}", a("what")),
        "new-component" => format!("Make a new Sluurp Storyboard component: {}. First list_components and read a similar kit component and its stories, and reuse kit components (kit_props). Write /components/<name>.tsx and /components/<name>.stories.tsx (Tailwind classes, the kit's look; signals from @sluurp/twist/signals). If the Storyboard is open: open_component it, set_layout multi, look at every size, review_design and fix until nothing must change, write a test and run_tests. Work on a phone (390 px) first.", a("what")),
        "improve-component" => format!("Improve the Storyboard component {}: read it and its stories; if the Storyboard is open, open_component, set_layout multi, look, review_design; fix what is found (mobile first, accessibility, plain words), with edit_file; run_tests; repeat until the review has nothing it must change.", a("name")),
        "fix-design" => format!("Review the design of {} in every frame (open_component, set_layout multi, review_design), fix each must and should in its own file with edit_file, look again, and repeat until none is left.", a("name")),
        "translate" => {
            let l = a("language");
            let only = if l.is_empty() { String::new() } else { format!(" into {l}") };
            let locale = if l.is_empty() { String::new() } else { format!(" with locale {l}") };
            format!("Translate the app's missing words{only}: call translations_missing{locale}, translate each key from the languages that have it, keeping the app's tone, placeholders like {{0}} and markup as they are, then write them with translate in batches. Say how many were written; a person reviews and applies the session in Translations.")
        }
        _ => return None,
    })
}

/// A served path's file on disk: the kit's under `client/kit`, the app's under where it is served from.
fn file_of(state: &AppState, path: &str) -> std::result::Result<std::path::PathBuf, String> {
    let path = path.trim_start_matches('/');
    let safe = !path.is_empty()
        && path.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
        && path.chars().all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c));
    if !safe {
        return Err("a plain path under the kit or the app".into());
    }
    // Served as .js, written as .tsx: the file that is there.
    let candidates = |base: std::path::PathBuf| -> std::path::PathBuf {
        if base.exists() {
            return base;
        }
        for ext in ["tsx", "ts", "jsx"] {
            let other = base.with_extension(ext);
            if other.exists() {
                return other;
            }
        }
        base
    };
    if let Some(rest) = path.strip_prefix("kit/") {
        return Ok(candidates(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("client/kit").join(rest)));
    }
    match &state.public_dir {
        Some(dir) => Ok(candidates(dir.join(path))),
        None => Err("no app is served".into()),
    }
}

fn numbered(text: &str, from: usize, to: usize) -> String {
    text.lines().enumerate().filter(|(i, _)| i + 1 >= from && i + 1 <= to).map(|(i, l)| format!("{:>4}  {l}", i + 1)).collect::<Vec<_>>().join("\n")
}

/// Write a file once it compiles (TSX/TS), only while developing.
fn write_checked(state: &AppState, path: &str, content: &str) -> std::result::Result<String, String> {
    if !crate::dev::HOT_SERVED.load(std::sync::atomic::Ordering::Relaxed) {
        return Err("files are written only while developing (sluurp serve --hot)".into());
    }
    if !(path.ends_with(".tsx") || path.ends_with(".ts")) {
        return Err("a .tsx or .ts file".into());
    }
    if let Err(e) = crate::functions::bun::transpile(path, content, false) {
        return Err(format!("not written, it does not compile: {e}"));
    }
    let file = file_of(state, path)?;
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&file, content).map_err(|e| e.to_string())?;
    Ok(format!("written: {path} (the Storyboard shows it once its stories are read again)"))
}

async fn call_own(state: &AppState, db: &std::sync::Arc<dyn crate::storage::Storage>, name: &str, a: &Value) -> Option<std::result::Result<String, String>> {
    let path = a["path"].as_str().unwrap_or("");
    Some(match name {
        "list_components" => Ok(crate::api::story_paths(state).join("\n")),
        "read_file" => file_of(state, path).and_then(|f| std::fs::read_to_string(&f).map_err(|e| format!("{path}: {e}"))).map(|t| {
            let from = a["from"].as_u64().unwrap_or(1) as usize;
            let to = a["to"].as_u64().map(|t| t as usize).unwrap_or(usize::MAX);
            numbered(&t, from, to)
        }),
        "search_file" => file_of(state, path).and_then(|f| std::fs::read_to_string(&f).map_err(|e| e.to_string())).map(|t| {
            let p = a["pattern"].as_str().unwrap_or("");
            let re = regex::Regex::new(p).ok();
            let hits: Vec<String> = t.lines().enumerate().filter(|(_, l)| re.as_ref().map_or(l.contains(p), |r| r.is_match(l))).map(|(i, l)| format!("{:>4}  {l}", i + 1)).collect();
            if hits.is_empty() { "not found".into() } else { hits.join("\n") }
        }),
        "write_file" => {
            if file_of(state, path).is_ok_and(|f| f.exists()) && !path.contains(".tests.") {
                Err(format!("{path} is there: change it with edit_file"))
            } else {
                write_checked(state, path, a["content"].as_str().unwrap_or(""))
            }
        }
        "edit_file" => (|| {
            let file = file_of(state, path)?;
            let mut text = std::fs::read_to_string(&file).map_err(|e| format!("{path}: {e}"))?;
            for (n, e) in a["edits"].as_array().into_iter().flatten().enumerate() {
                let (old, new) = (e["old"].as_str().unwrap_or(""), e["new"].as_str().unwrap_or(""));
                let found = text.matches(old).count();
                if old.is_empty() || found == 0 {
                    return Err(format!("edit {}: its old text is not in {path} (read it again)", n + 1));
                }
                if found > 1 && !e["all"].as_bool().unwrap_or(false) {
                    return Err(format!("edit {}: its old text is there {found} times; give more of it, or all: true", n + 1));
                }
                text = text.replace(old, new);
            }
            write_checked(state, path, &text)
        })(),
        "check_compile" => {
            let code = a["code"].as_str().unwrap_or("");
            match crate::functions::bun::transpile("check.tsx", code, false) {
                Ok(_) => Ok("compiles".into()),
                Err(e) => Err(e),
            }
        }
        "data_model" => match db.list_collections().await {
            Ok(cs) => Ok(serde_json::to_string_pretty(&cs.iter().filter(|c| !c.name.starts_with('_')).map(|c| json!({ "name": c.name, "fields": c.schema.iter().map(|f| json!({ "name": f.name, "type": f.field_type })).collect::<Vec<_>>() })).collect::<Vec<_>>()).unwrap_or_default()),
            Err(e) => Err(e.to_string()),
        },
        "list_files" => match &state.public_dir {
            Some(dir) => Ok(app_files(dir).join("\n")),
            None => Err("no app is served".into()),
        },
        "describe" => describe(state, db).await,
        "design_guide" => Ok(DESIGN_GUIDE.to_string()),
        "help" => match (state.public_dir.as_deref(), a["plugin"].as_str(), a["page"].as_str()) {
            (dir, Some(plugin), Some(page)) => crate::help::page(dir, plugin, page).map(|p| { let md = p["markdown"].as_str().unwrap_or(""); if md.starts_with('#') { md.to_string() } else { format!("# {}\n\n{md}", p["title"].as_str().unwrap_or("")) } }).map_err(|e| e.to_string()),
            (dir, _, _) => Ok(serde_json::to_string_pretty(&crate::help::topics(dir)).unwrap_or_default()),
        },
        "create_collection" => match serde_json::from_value::<crate::schema::NewCollection>(a.clone()) {
            Ok(new) => db.create_collection(new).await.map(|c| format!("made {}: {} fields", c.name, c.schema.len())).map_err(|e| e.to_string()),
            Err(e) => Err(format!("not a collection: {e}")),
        },
        "update_collection" => {
            let name = a["name"].as_str().unwrap_or("").to_string();
            let mut patch = a.clone();
            if let Some(o) = patch.as_object_mut() {
                o.remove("name");
            }
            match serde_json::from_value::<crate::schema::CollectionPatch>(patch) {
                Ok(patch) => db.update_collection(&name, patch).await.map(|c| format!("changed {}: {} fields", c.name, c.schema.len())).map_err(|e| e.to_string()),
                Err(e) => Err(format!("not a change to a collection: {e}")),
            }
        }
        _ => return None,
    })
}

/// The app's own files, as served paths, its made and vendored folders left out.
fn app_files(dir: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || matches!(name.as_str(), "vendor" | "node_modules" | "sluurp_data" | "target") {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(rel) = path.strip_prefix(dir) {
                out.push(format!("/{}", rel.to_string_lossy().replace('\\', "/")));
            }
        }
    }
    out.sort();
    out
}

/// The app in a few hundred words: what `describe` answers.
async fn describe(state: &AppState, db: &std::sync::Arc<dyn crate::storage::Storage>) -> std::result::Result<String, String> {
    let mut out = String::new();
    let collections = db.list_collections().await.map_err(|e| e.to_string())?;
    out.push_str("Collections:\n");
    for c in collections.iter().filter(|c| !c.name.starts_with('_')) {
        let fields: Vec<String> = c.schema.iter().map(|f| {
            let t = serde_json::to_value(f.field_type).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
            let extra = match (&f.relation, f.values.is_empty()) {
                (Some(r), _) => format!("->{r}"),
                (None, false) => format!("({})", f.values.join("|")),
                _ => String::new(),
            };
            format!("{}:{t}{extra}{}", f.name, if f.required { "!" } else { "" })
        }).collect();
        let rules = serde_json::to_value(&c.rules).unwrap_or_default();
        let rule = |k: &str| match rules[k].as_str() { None => "admins".to_string(), Some("") => "anyone".to_string(), Some(r) => r.to_string() };
        out.push_str(&format!("  {}: {}\n    list {} · view {} · create {} · update {} · delete {}\n", c.name, fields.join(", "), rule("list"), rule("view"), rule("create"), rule("update"), rule("delete")));
    }
    if let Some(dir) = &state.public_dir {
        let files = app_files(dir);
        out.push_str("Files:\n");
        for (kind, prefix) in [("routes", "/routes/"), ("islands", "/islands/"), ("components", "/components/"), ("functions", "/functions/"), ("hooks", "/hooks/"), ("jobs", "/jobs/")] {
            let these: Vec<&str> = files.iter().filter(|f| f.starts_with(prefix)).map(|f| &f[prefix.len()..]).collect();
            if !these.is_empty() {
                out.push_str(&format!("  {kind}: {}\n", these.join(", ")));
            }
        }
        let rest: Vec<&String> = files.iter().filter(|f| f.matches('/').count() == 1).collect();
        if !rest.is_empty() {
            out.push_str(&format!("  top: {}\n", rest.iter().map(|f| f.trim_start_matches('/')).collect::<Vec<_>>().join(", ")));
        }
    }
    let kit: Vec<String> = crate::dev::standard_imports().keys().filter(|k| k.starts_with("sluurp")).cloned().collect();
    out.push_str(&format!("Modules: {}\n", kit.join(", ")));
    out.push_str("Kit components: import from sluurp/kit/<name>.js; kit_props tells one's props. Views (App, SplitView, List, Detail, Form…) in sluurp/kit/views.js; page styles in sluurp/kit/styles.js and recipes.js.\n");
    out.push_str("Designing a page: read design_guide first; check with measure_page and look_at_page at every width.\n");
    Ok(out)
}

/// No admin open: the browser on this machine started headless and signed in (see `mcp_browser`), and waited
/// for (25 s at most), so the admin's tools are there even when nobody is.
async fn ensure_admin(state: &AppState, origin: &str, project: &str) {
    if BRIDGES.lock().expect("bridges").iter().any(|b| !b.tools.is_empty()) {
        return;
    }
    if crate::mcp_browser::browser().is_none() {
        return;
    }
    if let Err(e) = crate::mcp_browser::start(state, origin, project).await {
        tracing::warn!(error = %e, "no headless admin for agents");
        return;
    }
    for _ in 0..100 {
        if has_live("open_component") {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
}

/// A live tool, handed to the open Storyboard: its answer, or why there is none.
async fn call_bridge(name: &str, args: &Value) -> std::result::Result<String, String> {
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (tx, rx) = tokio::sync::oneshot::channel();
    {
        let bridges = BRIDGES.lock().expect("bridges");
        let Some(b) = bridges.iter().rev().find(|b| b.tools.iter().any(|t| t["name"] == name)).or(bridges.last()) else {
            return Err("open the admin for this tool (it runs there)".into());
        };
        WAITING.lock().expect("waiting").insert(id, tx);
        if b.tx.send(json!({ "id": id, "name": name, "input": args }).to_string()).is_err() {
            WAITING.lock().expect("waiting").remove(&id);
            return Err("the admin tab was closed".into());
        }
    }
    crate::mcp_browser::touch();
    match tokio::time::timeout(std::time::Duration::from_secs(120), rx).await {
        Ok(Ok(answer)) => Ok(answer),
        _ => {
            WAITING.lock().expect("waiting").remove(&id);
            Err("the Storyboard did not answer in time".into())
        }
    }
}

/// The read-only tools of the app's plugins (marked `read: true`), as last listed: a read key may call these.
static PLUGIN_READS: LazyLock<Mutex<Vec<String>>> = LazyLock::new(Default::default);
fn plugin_reads() -> Vec<String> {
    PLUGIN_READS.lock().map(|r| r.clone()).unwrap_or_default()
}

/// The tools the app's plugins give an agent (their `mcp.ts`), as MCP lists them; which only read is kept.
async fn plugin_tools(state: &AppState, db: &std::sync::Arc<dyn crate::storage::Storage>, project: &str) -> Vec<Value> {
    let Some(root) = state.public_dir.as_deref() else { return Vec::new() };
    let mut tools = crate::plugin_calls::mcp_tools(db.clone(), root, project).await;
    let reads: Vec<String> = tools.iter().filter(|t| t["read"] == json!(true)).filter_map(|t| t["name"].as_str().map(str::to_string)).collect();
    if let Ok(mut r) = PLUGIN_READS.lock() {
        *r = reads;
    }
    for t in &mut tools {
        if let Some(o) = t.as_object_mut() {
            o.remove("read");
        }
    }
    tools
}

/// `POST /mcp`: one JSON-RPC message (or a batch), answered.
pub async fn endpoint(
    State(state): State<AppState>,
    peer: Option<axum::Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    let control = match state.projects.get(crate::projects::DEFAULT_PROJECT).await {
        Ok(db) => db,
        Err(e) => return e.into_response(),
    };
    let given = headers.get(axum::http::header::AUTHORIZATION).and_then(|v| v.to_str().ok()).map(crate::auth::token_from_header).unwrap_or_default();
    let Some(key) = (!given.is_empty()).then(|| digest(&given)) else {
        return unauthorized(&headers);
    };
    let Some(key) = keys(&control).await.into_iter().find(|k| k.digest == key) else {
        return unauthorized(&headers);
    };
    // The key's project: its data model and API are that project's.
    let db = match state.projects.get(&key.project).await {
        Ok(db) => db,
        Err(e) => return e.into_response(),
    };
    // A key acts as an administrator: only from where administrators may (see `security::admit_superuser`).
    let client = crate::security::Client { ip: crate::security::client_ip(peer.map(|p| p.0.0.ip()), &headers), ..Default::default() };
    if let Err(e) = crate::security::admit_superuser(db.as_ref(), &client).await {
        return e.into_response();
    }
    let scope = key.scope.clone();
    let origin = crate::mcp_oauth::origin(&headers);
    let project = key.project.clone();
    let answer = |msg: Value| {
        let state = state.clone();
        let db = db.clone();
        let scope = scope.clone();
        let origin = origin.clone();
        let project = project.clone();
        async move {
            let id = msg.get("id").cloned();
            let method = msg["method"].as_str().unwrap_or("");
            let params = &msg["params"];
            let result: std::result::Result<Value, (i64, String)> = match method {
                "initialize" => Ok(json!({
                    "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                    "capabilities": { "tools": { "listChanged": false }, "prompts": {} },
                    "serverInfo": { "name": "sluurp", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": "Sluurp: an app's backend and its Storyboard. Make and change components with the file tools; with the Storyboard open in the admin, look at them, review their design and test them with its tools. Start with list_components.",
                })),
                "ping" => Ok(json!({})),
                "tools/list" => {
                    ensure_admin(&state, &origin, &project).await;
                    let mut tools = own_tools();
                    tools.extend(plugin_tools(&state, &db, &project).await);
                    let scope_now = scope.clone();
                    let live = live_tools();
                    let own: Vec<String> = tools.iter().filter_map(|t| t["name"].as_str().map(str::to_string)).collect();
                    tools.extend(live.into_iter().filter(|t| !own.iter().any(|o| Some(o.as_str()) == t["name"].as_str())));
                    // A read key is shown only what it may call.
                    tools.retain(|t| scope_now == "write" || READS.contains(&t["name"].as_str().unwrap_or("")) || plugin_reads().iter().any(|r| Some(r.as_str()) == t["name"].as_str()));
                    Ok(json!({ "tools": tools }))
                }
                "tools/call" => {
                    let name = params["name"].as_str().unwrap_or("");
                    let args = params.get("arguments").cloned().unwrap_or(json!({}));
                    if !may(&scope, name, &args) {
                        let out: std::result::Result<String, String> = Err(format!("{name} changes things; this key only reads (make a read-write key in AI → Agents)"));
                        record(name, &args, &out, None);
                        return id.map(|id| json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": out.unwrap_err() }], "isError": true } }));
                    }
                    // A file about to be written: what it held, to undo it with.
                    let before = matches!(name, "write_file" | "edit_file").then(|| {
                        let path = args["path"].as_str().unwrap_or("").to_string();
                        let held = file_of(&state, &path).ok().and_then(|f| std::fs::read_to_string(f).ok());
                        (path, held)
                    });
                    // A plugin's tool, and how its change is taken back when it says (`undo`: a call of its own).
                    let mut plugin_undo: Option<(String, Option<String>)> = None;
                    // Photos: candidates on a contact sheet, and the chosen one downloaded into the app.
                    if name == "find_photos" {
                        let count = args["count"].as_u64().unwrap_or(16).clamp(1, 32) as usize;
                        let out = crate::photos::find(db.as_ref(), args["query"].as_str().unwrap_or(""), count, args["orientation"].as_str().filter(|o| matches!(*o, "landscape" | "portrait" | "squarish"))).await;
                        let result = match out {
                            Ok((found, _)) if found.is_empty() => json!({ "content": [{ "type": "text", "text": "nothing found: try other words" }] }),
                            Ok((found, sheet)) => {
                                let list: Vec<String> = found.iter().enumerate().map(|(i, f)| format!("{}: {} — {}{}", i + 1, f.slug, if f.alt.is_empty() { "(no description)" } else { &f.alt }, if f.by.is_empty() { String::new() } else { format!(" — by {}", f.by) })).collect();
                                record(name, &args, &Ok(format!("{} found", found.len())), None);
                                json!({ "content": [
                                    { "type": "image", "data": sheet, "mimeType": "image/jpeg" },
                                    { "type": "text", "text": format!("Numbered as on the sheet:\n{}", list.join("\n")) },
                                ] })
                            }
                            Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
                        };
                        return id.map(|id| json!({ "jsonrpc": "2.0", "id": id, "result": result }));
                    }
                    if name == "illustrate" {
                        let mut options = args.clone();
                        if let Some(o) = options.as_object_mut() {
                            o.remove("kind");
                            o.remove("name");
                        }
                        let out = crate::illustrate::draw(&origin, args["kind"].as_str().unwrap_or("characters"), &options).await;
                        let result = match out {
                            Ok((svg, png)) => {
                                let saved = match (args["name"].as_str(), &state.public_dir) {
                                    (Some(n), Some(app)) => crate::illustrate::save(app, n, &svg).map(|p| format!("saved {p}; ")).unwrap_or_else(|e| format!("not saved: {e}; ")),
                                    _ => String::new(),
                                };
                                record(name, &args, &Ok(saved.clone()), None);
                                json!({ "content": [
                                    { "type": "image", "data": png, "mimeType": "image/png" },
                                    { "type": "text", "text": format!("{saved}the SVG:\n{svg}") },
                                ] })
                            }
                            Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
                        };
                        return id.map(|id| json!({ "jsonrpc": "2.0", "id": id, "result": result }));
                    }
                    if name == "add_photo" {
                        let out = match &state.public_dir {
                            Some(app) => crate::photos::add(app, args["id"].as_str().unwrap_or(""), args["name"].as_str().unwrap_or(""), args["width"].as_u64().unwrap_or(1600) as u32, args["by"].as_str().unwrap_or("")).await,
                            None => Err("no app is served".to_string()),
                        };
                        record(name, &args, &out, None);
                        let result = match out {
                            Ok(text) => json!({ "content": [{ "type": "text", "text": text }] }),
                            Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
                        };
                        return id.map(|id| json!({ "jsonrpc": "2.0", "id": id, "result": result }));
                    }
                    // Numbers, for each width.
                    if name == "measure_page" {
                        let widths: Vec<u32> = args["widths"].as_array().map(|a| a.iter().filter_map(|w| w.as_u64()).map(|w| w.clamp(240, 2560) as u32).take(6).collect()).filter(|w: &Vec<u32>| !w.is_empty()).unwrap_or_else(|| vec![390, 768, 1280]);
                        let scheme = args["scheme"].as_str().filter(|s| matches!(*s, "light" | "dark"));
                        let depth = args["depth"].as_u64().unwrap_or(6).clamp(1, 20) as u32;
                        let out = crate::page_shots::measure(&origin, args["path"].as_str().unwrap_or("/"), &widths, args["selector"].as_str().filter(|s| !s.is_empty()), depth, scheme).await;
                        record(name, &args, &out, None);
                        let result = match out {
                            Ok(text) => json!({ "content": [{ "type": "text", "text": text }] }),
                            Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
                        };
                        return id.map(|id| json!({ "jsonrpc": "2.0", "id": id, "result": result }));
                    }
                    // Pictures, one for each width, each with its note.
                    if name == "look_at_page" {
                        let how = crate::page_shots::Look {
                            widths: args["widths"].as_array().map(|a| a.iter().filter_map(|w| w.as_u64()).map(|w| w.clamp(240, 2560) as u32).take(6).collect()).filter(|w: &Vec<u32>| !w.is_empty()).unwrap_or_else(|| vec![390, 768, 1280]),
                            selector: args["selector"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
                            scheme: args["scheme"].as_str().filter(|s| matches!(*s, "light" | "dark")).map(str::to_string),
                            whole: args["whole"].as_bool().unwrap_or(false),
                        };
                        let out = crate::page_shots::look(&origin, args["path"].as_str().unwrap_or("/"), &how).await;
                        record(name, &args, &out.as_ref().map(|s| s.iter().map(|s| s.note.clone()).collect::<Vec<_>>().join("\n")).map_err(|e| e.clone()), None);
                        let result = match out {
                            Ok(shots) => json!({ "content": shots.iter().flat_map(|s| {
                                let mut c = vec![json!({ "type": "text", "text": s.note })];
                                if !s.jpeg.is_empty() {
                                    c.push(json!({ "type": "image", "data": s.jpeg, "mimeType": "image/jpeg" }));
                                }
                                c
                            }).collect::<Vec<_>>() }),
                            Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
                        };
                        return id.map(|id| json!({ "jsonrpc": "2.0", "id": id, "result": result }));
                    }
                    let by_plugin = match state.public_dir.as_deref() {
                        Some(root) => crate::plugin_calls::mcp_call(db.clone(), root, &project, name, &args).await,
                        None => None,
                    };
                    let by_plugin = by_plugin.map(|v| {
                        if let Some(u) = v.get("undo").filter(|u| u["tool"].is_string()) {
                            plugin_undo = Some((format!("tool:{}", u["tool"].as_str().unwrap_or("")), Some(u["args"].to_string())));
                        }
                        match v["error"].as_str() {
                            Some(e) => Err(e.to_string()),
                            None => Ok(v["text"].as_str().map(str::to_string).unwrap_or_else(|| v.to_string())),
                        }
                    });
                    let own = match by_plugin {
                        Some(r) => Some(r),
                        None => call_own(&state, &db, name, &args).await,
                    };
                    let mut out = match own {
                        Some(r) => r,
                        None => {
                            ensure_admin(&state, &origin, &project).await;
                            call_bridge(name, &args).await
                        }
                    };
                    // Written: its tests run in the open Storyboard, said with the answer, so the agent's next step knows.
                    if let (Some((path, _)), Ok(text)) = (&before, &mut out) {
                        if has_live("run_tests") && path.contains("/components/") {
                            if let Ok(tests) = call_bridge("run_tests", &json!({ "component": path })).await {
                                text.push_str(&format!("\ntests: {}", short(&tests, 1500)));
                            }
                        }
                    }
                    record(name, &args, &out, before.or(plugin_undo));
                    Ok(match out {
                        // A picture (a frame's screenshot): given as an image, its note beside it.
                        Ok(text) if text.trim_start().starts_with('{') && text.contains("\"image\"") && text.contains("data:image/") => {
                            let v: Value = serde_json::from_str(&text).unwrap_or_default();
                            let url = v["image"].as_str().unwrap_or("");
                            let (head, data) = url.split_once(";base64,").unwrap_or(("data:image/png", ""));
                            json!({ "content": [
                                { "type": "image", "data": data, "mimeType": head.trim_start_matches("data:") },
                                { "type": "text", "text": v["note"].as_str().unwrap_or("") },
                            ] })
                        }
                        Ok(text) => json!({ "content": [{ "type": "text", "text": text }] }),
                        Err(text) => json!({ "content": [{ "type": "text", "text": text }], "isError": true }),
                    })
                }
                "prompts/list" => Ok(json!({ "prompts": prompts() })),
                "prompts/get" => match prompt_text(params["name"].as_str().unwrap_or(""), &params["arguments"]) {
                    Some(text) => Ok(json!({ "messages": [{ "role": "user", "content": { "type": "text", "text": text } }] })),
                    None => Err((-32602, "no such prompt".into())),
                },
                m if m.starts_with("notifications/") => return None,
                _ => Err((-32601, format!("{method} is not a method here"))),
            };
            id.map(|id| match result {
                Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
                Err((code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
            })
        }
    };
    match body {
        Value::Array(batch) => {
            let mut out = Vec::new();
            for m in batch {
                if let Some(a) = answer(m).await {
                    out.push(a);
                }
            }
            if out.is_empty() { StatusCode::ACCEPTED.into_response() } else { Json(Value::Array(out)).into_response() }
        }
        m => match answer(m).await {
            Some(a) => Json(a).into_response(),
            None => StatusCode::ACCEPTED.into_response(),
        },
    }
}

/// `GET /api/admin/mcp/activity?after=n`: what agents did (after n), the latest last.
pub async fn activity(ctx: Ctx, axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>) -> Result<Json<Value>> {
    ctx.require_superuser("watching agents")?;
    let after: u64 = q.get("after").and_then(|a| a.parse().ok()).unwrap_or(0);
    let a = ACTIVITY.lock().expect("activity");
    Ok(Json(json!(a.iter().filter(|d| d.n > after).map(|d| json!({ "n": d.n, "at": d.at, "tool": d.tool, "args": d.args, "ok": d.ok, "said": d.said, "undo": d.undo.as_ref().map(|u| u.0.clone()), "undone": d.undone })).collect::<Vec<_>>())))
}

/// `POST /api/admin/mcp/undo/{n}`: a file an agent wrote put back as it was (taken away if it was new).
pub async fn undo(State(state): State<AppState>, ctx: Ctx, Path(n): Path<u64>) -> Result<Json<Value>> {
    ctx.require_superuser("undoing an agent's change")?;
    // What to put back, taken while the log is held; the log is let go before anything is awaited.
    let (path, before) = {
        let a = ACTIVITY.lock().expect("activity");
        let Some(d) = a.iter().find(|d| d.n == n) else {
            return Err(Error::NotFound("no such change".into()));
        };
        if d.undone {
            return Err(Error::bad("already undone"));
        }
        d.undo.clone().ok_or_else(|| Error::bad("nothing to undo"))?
    };
    // A plugin's change: taken back by the call it said (a draft an agent wrote, put back as it was).
    if let Some(tool) = path.strip_prefix("tool:") {
        let args: Value = before.as_deref().and_then(|a| serde_json::from_str(a).ok()).unwrap_or(Value::Null);
        let root = state.public_dir.clone().ok_or_else(|| Error::bad("no app to undo it in"))?;
        let done = crate::plugin_calls::mcp_call(ctx.db.clone(), &root, &ctx.project, tool, &args).await.ok_or_else(|| Error::bad("that change could not be taken back"))?;
        if let Some(e) = done["error"].as_str() {
            return Err(Error::bad(e.to_string()));
        }
    } else {
        let file = file_of(&state, &path).map_err(Error::bad)?;
        match before {
            Some(text) => std::fs::write(&file, text).map_err(|e| Error::Other(e.into()))?,
            None => std::fs::remove_file(&file).map_err(|e| Error::Other(e.into()))?,
        }
    }
    if let Some(d) = ACTIVITY.lock().expect("activity").iter_mut().find(|d| d.n == n) {
        d.undone = true;
    }
    Ok(Json(json!({ "undone": path })))
}

/// Not signed in: where to sign in said, as MCP clients look for it (and a key made by hand works too).
fn unauthorized(headers: &HeaderMap) -> Response {
    let at = format!("{}/.well-known/oauth-protected-resource", crate::mcp_oauth::origin(headers));
    (StatusCode::UNAUTHORIZED, [(axum::http::header::WWW_AUTHENTICATE, format!("Bearer resource_metadata=\"{at}\""))], Json(json!({ "error": "sign in (OAuth), or an MCP key made in the admin (AI → Agents), as Authorization: Bearer <key>" }))).into_response()
}

/// `GET /mcp`: no stream offered (each answer is in its POST's body).
pub async fn no_stream() -> StatusCode {
    StatusCode::METHOD_NOT_ALLOWED
}

/// `GET /_/mcp-bridge`: the Storyboard's end, a superuser's: calls for its tools, one JSON a line, as they come.
pub async fn bridge(ctx: Ctx) -> Result<Response> {
    ctx.require_superuser("answering an agent's calls")?;
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    BRIDGES.lock().expect("bridges").push(Bridge { tx, tools: Vec::new(), serial });
    let stream = async_stream::stream! {
        // Its number, for the tools it offers to be its own (`/_/mcp-bridge/tools?bridge=`).
        yield Ok::<_, std::convert::Infallible>(axum::body::Bytes::from(format!("{{\"ready\":true,\"bridge\":{serial}}}\n")));
        loop {
            match tokio::time::timeout(std::time::Duration::from_secs(25), rx.recv()).await {
                Ok(Some(line)) => yield Ok(axum::body::Bytes::from(format!("{line}\n"))),
                Ok(None) => break,
                // Kept open through proxies: a line that says nothing.
                Err(_) => yield Ok(axum::body::Bytes::from("{}\n")),
            }
        }
        BRIDGES.lock().expect("bridges").retain(|b| b.serial != serial);
    };
    Ok(Response::builder()
        .header(axum::http::header::CONTENT_TYPE, "application/x-ndjson")
        .header(axum::http::header::CACHE_CONTROL, "no-store")
        .body(axum::body::Body::from_stream(stream))
        .map_err(|e| Error::Other(e.into()))?)
}

/// `POST /_/mcp-bridge/tools`: the tools the open Storyboard has, as MCP lists them.
pub async fn bridge_tools(ctx: Ctx, axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>, Json(tools): Json<Vec<Value>>) -> Result<StatusCode> {
    ctx.require_superuser("offering tools to agents")?;
    let serial = q.get("bridge").and_then(|s| s.parse::<u64>().ok());
    let mut bridges = BRIDGES.lock().expect("bridges");
    if let Some(b) = bridges.iter_mut().find(|b| Some(b.serial) == serial) {
        b.tools = tools;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /_/mcp-bridge/answer/{id}`: what a call came to, as text.
pub async fn bridge_answer(ctx: Ctx, Path(id): Path<u64>, body: String) -> Result<StatusCode> {
    ctx.require_superuser("answering an agent's call")?;
    if let Some(tx) = WAITING.lock().expect("waiting").remove(&id) {
        let _ = tx.send(body);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /api/admin/mcp`: whether there is a key, and whether the Storyboard is answering.
pub async fn status(State(state): State<AppState>, ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("reading the agents' settings")?;
    let db = state.projects.get(crate::projects::DEFAULT_PROJECT).await?;
    let has = !keys(&db).await.is_empty();
    let live = live_tools().len();
    Ok(Json(json!({ "key": has, "liveTools": live, "ownTools": own_tools().len() })))
}

/// `POST /api/admin/mcp/key` with `{ name, scope: "read" | "write", project }`: a new key, shown this once.
pub async fn new_key(State(state): State<AppState>, ctx: Ctx, body: Option<Json<Value>>) -> Result<Json<Value>> {
    ctx.require_superuser("making an MCP key")?;
    let control = state.projects.get(crate::projects::DEFAULT_PROJECT).await?;
    let body = body.map(|b| b.0).unwrap_or_default();
    let _ = control;
    let key = issue_key(&state, body["name"].as_str().unwrap_or(""), body["scope"].as_str().unwrap_or("write"), body["project"].as_str().filter(|s| !s.is_empty()).unwrap_or(&ctx.project)).await?;
    Ok(Json(json!({ "key": key })))
}

/// A new key kept (its digest only) under a name, read or write, for a project; the key itself returned, once.
pub async fn issue_key(state: &AppState, name: &str, scope: &str, project: &str) -> Result<String> {
    let control = state.projects.get(crate::projects::DEFAULT_PROJECT).await?;
    let key = format!("sluurp_{}", (0..32).map(|_| format!("{:02x}", rand::random::<u8>())).collect::<String>());
    let mut all: Vec<Key> = control.setting(KEYS_SETTING).await?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let n = all.len() + 1;
    all.push(Key {
        digest: digest(&key),
        name: if name.trim().is_empty() { format!("key {n}") } else { name.trim().to_string() },
        scope: if scope == "read" { "read".into() } else { "write".into() },
        project: project.to_string(),
        at: now_secs(),
    });
    control.put_setting(KEYS_SETTING, &serde_json::to_string(&all).unwrap_or_default()).await?;
    Ok(key)
}

/// `GET /api/admin/mcp/keys`: the keys (never themselves): a name, read or write, the project, when made.
pub async fn list_keys(State(state): State<AppState>, ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("reading the agents' keys")?;
    let control = state.projects.get(crate::projects::DEFAULT_PROJECT).await?;
    Ok(Json(json!(keys(&control).await.iter().map(|k| json!({ "id": &k.digest[..12], "name": k.name, "scope": k.scope, "project": k.project, "at": k.at })).collect::<Vec<_>>())))
}

/// `DELETE /api/admin/mcp/keys/{id}`: that key stops working.
pub async fn drop_one(State(state): State<AppState>, ctx: Ctx, Path(id): Path<String>) -> Result<StatusCode> {
    ctx.require_superuser("removing an MCP key")?;
    let control = state.projects.get(crate::projects::DEFAULT_PROJECT).await?;
    let mut all: Vec<Key> = control.setting(KEYS_SETTING).await?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    all.retain(|k| !k.digest.starts_with(&id));
    control.put_setting(KEYS_SETTING, &serde_json::to_string(&all).unwrap_or_default()).await?;
    if control.setting(KEY_SETTING).await?.is_some_and(|d| d.starts_with(&id)) {
        control.put_setting(KEY_SETTING, "").await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `DELETE /api/admin/mcp/key`: no key, no agent.
pub async fn drop_key(State(state): State<AppState>, ctx: Ctx) -> Result<StatusCode> {
    ctx.require_superuser("removing the MCP key")?;
    let db = state.projects.get(crate::projects::DEFAULT_PROJECT).await?;
    db.put_setting(KEY_SETTING, "").await?;
    Ok(StatusCode::NO_CONTENT)
}
