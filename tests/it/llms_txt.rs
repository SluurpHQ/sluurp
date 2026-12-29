//! `/llms.txt` and `/llms-full.txt`, made from a site's Markdown pages.

use crate::harness::Server;

#[tokio::test]
async fn a_site_with_markdown_pages_says_what_it_is_to_a_model() {
    let dir = crate::harness::scratch_dir("sluurp-llms");
    for (file, text) in [
        (
            "routes/_llms.md",
            "---\nsections: [Start, Data]\n---\n\n# Tiny\n\n> A tiny site.",
        ),
        (
            "routes/docs/rows.md",
            "---\ntitle: Rows\ndescription: What a row is.\nsection: Data\n---\n\n# Rows\n\nA row is a record.",
        ),
        (
            "routes/docs/begin.md",
            "---\ntitle: Begin\nsection: Start\n---\n\n# Begin\n\nRun it.",
        ),
    ] {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let s = Server::start_with(sluurp::Config {
        public_dir: Some(dir.clone()),
        hot_reload: false,
        ..Default::default()
    })
    .await;
    let get = |path: &str| {
        let url = format!("{}{path}", s.base);
        async move { reqwest::get(url).await.unwrap().text().await.unwrap() }
    };

    let index = get("/llms.txt").await;
    assert!(index.starts_with("# Tiny\n\n> A tiny site."), "{index}");
    let (start, data) = (
        index.find("## Start").unwrap(),
        index.find("## Data").unwrap(),
    );
    assert!(start < data, "in the order _llms.md gives: {index}");
    assert!(
        index.contains("- [Rows](/docs/rows.md): What a row is."),
        "{index}"
    );
    assert!(index.contains("- [Begin](/docs/begin.md)"), "{index}");
    assert!(
        !index.contains("_llms"),
        "the intro is not a page of its own: {index}"
    );

    let full = get("/llms-full.txt").await;
    assert!(
        full.contains("<page url=\"/docs/rows\">\n\n# Rows\n\nA row is a record."),
        "{full}"
    );
    assert!(
        !full.contains("description: What a row is."),
        "front matter left out: {full}"
    );

    // A site's own file wins.
    std::fs::write(dir.join("llms.txt"), "mine").unwrap();
    assert_eq!(get("/llms.txt").await, "mine");
}
