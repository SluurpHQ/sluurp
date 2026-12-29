//! A served folder's dotfiles are not served (`hide_dotfiles`): a `.env`
//! beside an app's pages stays on disk, however its name is written in the
//! URL, while `/.well-known/` is still found.

use crate::harness::Server;

#[tokio::test]
async fn a_dotfile_beside_the_app_is_not_served() {
    let dir = crate::harness::scratch_dir("sluurp-dotfiles");
    for (file, text) in [
        ("index.html", "<h1>app</h1>"),
        (".env", "SECRET=1"),
        (".git/config", "[core]"),
        (".well-known/security.txt", "Contact: mailto:a@example.com"),
        ("vendor/npm/.modules/x@1/x.js", "export default 1;"),
    ] {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let s = Server::start_with(sluurp::Config {
        public_dir: Some(dir),
        hot_reload: false,
        ..Default::default()
    })
    .await;
    let get = |path: &str| {
        let url = format!("{}{path}", s.base);
        async move {
            let res = reqwest::get(url).await.unwrap();
            (res.status().as_u16(), res.text().await.unwrap())
        }
    };
    for hidden in ["/.env", "/%2eenv", "/%2Eenv", "/.git/config", "/a/../.env"] {
        let (status, body) = get(hidden).await;
        assert!(
            !body.contains("SECRET") && !body.contains("[core]"),
            "{hidden} gave {status}: {body}"
        );
    }
    assert_eq!(get("/.well-known/security.txt").await.0, 200);
    assert_eq!(get("/index.html").await.0, 200);
    // Vendored code in `.modules` is the app's, and served.
    assert_eq!(get("/vendor/npm/.modules/x@1/x.js").await.0, 200);
    // A route of the app's own is its page; a module that is not there is a 404,
    // not that page served as a script.
    let (status, body) = get("/classes/4a").await;
    assert_eq!((status, body.contains("<h1>app</h1>")), (200, true));
    assert_eq!(get("/pages/gone.tsx").await.0, 404);
    assert_eq!(get("/site.css").await.0, 404);
}
