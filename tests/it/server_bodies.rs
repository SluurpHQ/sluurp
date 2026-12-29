//! A module with server functions, asked for as a file, never hands out their bodies.

use crate::harness::Server;

#[tokio::test]
async fn a_server_functions_body_is_never_a_download() {
    let app = crate::harness::scratch_dir("server-bodies");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("index.html"), "<!doctype html><title>app</title>").unwrap();
    std::fs::write(
        app.join("notes.ts"),
        "export async function addNote(body: string) {\n  \"use server\";\n  const secret = \"s3cr3t\";\n  return body.toUpperCase() + secret;\n}\n",
    )
    .unwrap();
    std::fs::write(app.join("plain.ts"), "export const two = 1 + 1;\n").unwrap();
    let s = Server::start_serving(&app).await;
    let http = reqwest::Client::new();

    let got = http.get(format!("{}/notes.ts", s.base)).send().await.unwrap();
    assert_eq!(got.status(), 200);
    assert!(got.headers()["content-type"].to_str().unwrap().starts_with("text/javascript"));
    let text = got.text().await.unwrap();
    assert!(!text.contains("s3cr3t") && !text.contains("toUpperCase"), "the body was sent: {text}");
    assert!(text.contains("addNote"), "the function is still there, as a call: {text}");

    // A module without any is sent as it is, as code rather than video.
    let plain = http.get(format!("{}/plain.ts", s.base)).send().await.unwrap();
    assert!(plain.headers()["content-type"].to_str().unwrap().starts_with("text/javascript"));
    assert!(plain.text().await.unwrap().contains("1 + 1"));
}
