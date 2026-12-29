//! Compiling an app into a binary, and running it.
//!
//! The unit tests in `compile.rs` cover the archive. This covers the claim
//! that matters and that nothing smaller can check: that `sluurp compile`
//! produces a file which, run on its own with no arguments and nothing
//! installed, serves the app.
//!
//! It shells out to the real binary rather than calling the functions,
//! because the thing being tested is the file on disk — that appending to an
//! executable leaves it executable, that it can find its own tail, and that a
//! process started from it comes up.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

/// A directory that deletes itself.
struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("sluurp-compiled-{}-{tag}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch dir");
        Scratch(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, body: &str) {
        let path = self.0.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, body).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A child that is killed when the test ends, however it ends.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Sluurp as people run it: Bun around the core (`bun host/build.ts`), which runs server code. The core's own
/// binary cannot, so it is not what a compiled app is made from.
fn sluurp() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("host/dist").join(if cfg!(windows) { "sluurp.exe" } else { "sluurp" })
}

const PAGE: &str = r#"
export const rule = "";
export function load(ctx) { return { who: ctx.params.who ?? "nobody" }; }
export function render(data, html) { return html`<h1>hello ${data.who}</h1>`; }
"#;

#[tokio::test]
async fn a_compiled_binary_serves_its_app() {
    if !sluurp().exists() {
        // `cargo test` builds the binary, but a test run some other way may
        // not have. Saying so is better than failing for the wrong reason.
        eprintln!("skipping: {} has not been built (bun host/build.ts)", sluurp().display());
        return;
    }

    let app = Scratch::new("app");
    app.write("index.html", "<!doctype html><h1>from inside</h1>");
    app.write("routes/hello/[who].js", PAGE);
    app.write("assets/thing.txt", "a file");

    let out = Scratch::new("out");
    let binary = out
        .path()
        .join(if cfg!(windows) { "demo.exe" } else { "demo" });

    let compiled = Command::new(sluurp())
        .arg("compile")
        .arg(app.path())
        .arg("--out")
        .arg(&binary)
        .output()
        .expect("running compile");
    assert!(
        compiled.status.success(),
        "compile failed: {}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    assert!(binary.exists(), "no binary was written");

    // Bigger than the app, because the app is inside a copy of the server.
    let size = std::fs::metadata(&binary).unwrap().len();
    assert!(size > 1_000_000, "{size} bytes is not a whole server");

    // The data directory is given explicitly, so the test does not write to
    // wherever this machine keeps application data.
    let data = Scratch::new("data");
    let mut child = Command::new(&binary)
        .arg("--no-browser")
        .arg("--dir")
        .arg(data.path())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("starting the compiled binary");

    // The binary says where it is listening, which is also how a person
    // finds a second copy that fell forward to another port.
    let url = {
        let stdout = child.stdout.take().expect("piped");
        let mut lines = BufReader::new(stdout).lines();
        let mut found = None;
        for _ in 0..400 {
            match lines.next() {
                Some(Ok(line)) if line.contains("running at ") => {
                    found = line
                        .split("running at ")
                        .nth(1)
                        .map(|u| u.trim().to_string());
                    break;
                }
                Some(Ok(_)) => continue,
                _ => break,
            }
        }
        // Keep reading what it prints. Dropping the pipe here closes it, and
        // on Linux the server's next line of output then fails, println!
        // panics, and the server is gone before the first request: it passed
        // on Windows, where the write fails quietly, and not in CI.
        std::thread::spawn(move || for _ in lines {});
        found
    };

    let _running = Running(child);
    let url = url.expect("the binary did not say where it is listening");
    assert!(url.starts_with("http://127.0.0.1:"), "listening at {url}");

    let base = url.trim_end_matches('/').to_string();
    let client = reqwest::Client::new();
    let get = |path: &str| {
        let url = format!("{base}{path}");
        let client = client.clone();
        async move {
            // A short retry: the line is printed before the listener is
            // necessarily accepting, and a flake here would be maddening.
            // Thirty seconds: a shared Windows runner, busy with the rest of
            // the suite, has been seen to take longer than four.
            for _ in 0..300 {
                if let Ok(response) = client.get(&url).send().await {
                    let status = response.status().as_u16();
                    let body = response.text().await.unwrap_or_default();
                    return (status, body);
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            (0u16, String::new())
        }
    };

    let (status, body) = get("/").await;
    assert_eq!(status, 200, "the app's own page");
    assert!(body.contains("from inside"), "{body}");

    let (status, body) = get("/hello/ada").await;
    assert_eq!(status, 200, "a server-rendered page");
    assert!(body.contains("hello ada"), "{body}");

    let (status, _) = get("/assets/thing.txt").await;
    assert_eq!(status, 200, "a static asset");

    // And everything the server is, not only the files it was given.
    let (status, _) = get("/api/health").await;
    assert_eq!(status, 200, "the API");
}

#[test]
fn a_binary_that_was_never_compiled_has_no_app() {
    // The ordinary `sluurp` must not think it is somebody's application: it
    // reads its own tail on every start, and a false positive there would
    // make the server unusable.
    if !sluurp().exists() {
        return;
    }
    let payload = sluurp::compile::read_payload(&sluurp()).expect("reads its own tail");
    assert!(payload.is_none(), "a plain binary reported an embedded app");
}

/// A compiled app carries its data model, and applies it once.
///
/// Compiling only the frontend produces a binary that serves a page and then
/// answers every request with "collection not found" — which is what happened
/// the first time this was tried on a real application. An app is not only
/// its files.
#[tokio::test]
async fn a_compiled_binary_brings_its_schema_and_applies_it_once() {
    if !sluurp().exists() {
        return;
    }

    let app = Scratch::new("schema-app");
    app.write("index.html", "<!doctype html><h1>hi</h1>");
    app.write(
        "schema.json",
        r#"{
          "collections": [
            { "name": "notes",
              "schema": [{ "name": "body", "type": "text" }],
              "rules": { "list": "", "view": "" } }
          ],
          "records": { "notes": [{ "body": "seeded" }] }
        }"#,
    );

    let out = Scratch::new("schema-out");
    let binary = out
        .path()
        .join(if cfg!(windows) { "demo.exe" } else { "demo" });

    let compiled = Command::new(sluurp())
        .args(["compile"])
        .arg(app.path())
        .arg("--out")
        .arg(&binary)
        .output()
        .expect("running compile");
    assert!(
        compiled.status.success(),
        "compile failed: {}",
        String::from_utf8_lossy(&compiled.stderr)
    );
    let said = String::from_utf8_lossy(&compiled.stdout).to_string();
    assert!(
        said.contains("schema:"),
        "compile did not pack a schema: {said}"
    );

    // The data directory is shared between the two runs on purpose: the
    // second run is a person reopening their application.
    let data = Scratch::new("schema-data");

    let read_notes = |data_dir: PathBuf| {
        let binary = binary.clone();
        async move {
            let mut child = Command::new(&binary)
                .arg("--no-browser")
                .arg("--dir")
                .arg(&data_dir)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .expect("starting");

            let url = {
                let stdout = child.stdout.take().expect("piped");
                let mut lines = BufReader::new(stdout).lines();
                let mut found = None;
                for _ in 0..400 {
                    match lines.next() {
                        Some(Ok(line)) if line.contains("running at ") => {
                            found = line
                                .split("running at ")
                                .nth(1)
                                .map(|u| u.trim().to_string());
                            break;
                        }
                        Some(Ok(_)) => continue,
                        _ => break,
                    }
                }
                // Drained for the same reason as above.
                std::thread::spawn(move || for _ in lines {});
                found.expect("the binary said where it is listening")
            };
            let _running = Running(child);

            let client = reqwest::Client::new();
            let target = format!(
                "{}/api/collections/notes/records",
                url.trim_end_matches('/')
            );
            // Thirty seconds: a shared Windows runner, busy with the rest of
            // the suite, has been seen to take longer than four.
            for _ in 0..300 {
                if let Ok(response) = client.get(&target).send().await
                    && response.status().is_success()
                {
                    return response
                        .json::<serde_json::Value>()
                        .await
                        .unwrap_or_default();
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            serde_json::Value::Null
        }
    };

    let first = read_notes(data.path().to_path_buf()).await;
    let items = first["items"].as_array().cloned().unwrap_or_default();
    assert_eq!(items.len(), 1, "the schema was not applied: {first}");
    assert_eq!(items[0]["body"], "seeded");

    // Running it again must not import over what is there. A seed applied
    // twice is somebody's work quietly replaced by the factory contents.
    let again = read_notes(data.path().to_path_buf()).await;
    let items = again["items"].as_array().cloned().unwrap_or_default();
    assert_eq!(
        items.len(),
        1,
        "the schema was applied a second time: {again}"
    );
}
