//! How fast this is, on the same work as `bench/tailwind.mjs` gives Tailwind:
//!
//! - generate: every candidate of Tailwind's own tests (data/tailwind-conformance.json) to a stylesheet;
//! - scan: the classes in a folder of sources (the first argument; Sluurp's UI kit by default).
//!
//!     cargo run --release --example bench -- [sources]

use std::collections::BTreeSet;
use std::time::Instant;

fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    times[times.len() / 2]
}

fn sources(dir: &std::path::Path, out: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, out);
        } else if p
            .extension()
            .is_some_and(|x| ["ts", "tsx", "js", "jsx", "html"].contains(&x.to_str().unwrap_or("")))
        {
            out.push(std::fs::read_to_string(&p).unwrap_or_default());
        }
    }
}

fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let data: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("data/tailwind-conformance.json")).unwrap(),
    )
    .unwrap();
    let candidates: BTreeSet<String> = data["cases"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|c| {
            c["candidates"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
        })
        .collect();

    let runs = 30;
    let time = |forget: bool, extra: Option<usize>| {
        let mut times = Vec::new();
        let mut bytes = 0;
        for i in 0..runs {
            if forget {
                updraft::forget();
            }
            let mut these = candidates.clone();
            // One class more than last time, as after an edit: `mt-[<n>px]`, new each run.
            if let Some(base) = extra {
                these.insert(format!("mt-[{}px]", base + i));
            }
            let t = Instant::now();
            let sheet = updraft::generate(&these);
            times.push(t.elapsed().as_secs_f64() * 1000.0);
            bytes = sheet.css.len();
        }
        (median(times), bytes)
    };
    let (fresh, bytes) = time(true, None);
    updraft::generate(&candidates);
    let (again, _) = time(false, None);
    let (one_more, _) = time(false, Some(1000));
    let n = candidates.len();
    println!(
        "generate  {n} candidates, from scratch  {fresh:.2} ms (median of {runs})  {} kB",
        bytes / 1024
    );
    println!("generate  the same again                 {again:.3} ms");
    println!("generate  one class more                 {one_more:.2} ms");

    let dir = std::env::args()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| root.join("../../client/kit"));
    let mut files = Vec::new();
    sources(&dir, &mut files);
    let size: usize = files.iter().map(String::len).sum();
    let scan = |forget: bool, change: bool| {
        let mut times = Vec::new();
        let mut found = 0;
        for i in 0..runs {
            if forget {
                updraft::forget();
            }
            let mut these = files.clone();
            // One file edited, as in a dev server: a class added to it, new each run.
            if change {
                these[0].push_str(&format!(" mt-[{}px]", 2000 + i));
            }
            let t = Instant::now();
            found = updraft::scan_all(these.iter().map(String::as_str)).len();
            times.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        (median(times), found)
    };
    let (fresh, found) = scan(true, false);
    let (again, _) = scan(false, false);
    let (edited, _) = scan(false, true);
    println!(
        "scan      {} files, {} kB, from scratch  {fresh:.2} ms (median of {runs})  {found} candidates",
        files.len(),
        size / 1024
    );
    println!("scan      the same files again           {again:.2} ms");
    println!("scan      one file changed                {edited:.2} ms");
}
