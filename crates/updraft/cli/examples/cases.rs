//! updraft's compiler on bench/out/cases.json (made by `node bench/cases.mjs`, `fuzz.mjs` or `fuzz-css.mjs` with
//! Tailwind's): the same bytes case by case, also through `--optimize` and `--minify` where the case has them.
//! `cargo run --release -p updraft-cli --example cases [-- filter] [--show N]`.

use std::path::PathBuf;

#[path = "../src/optimize.rs"]
mod optimize;

fn main() {
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("bench");
    let text = std::fs::read_to_string(here.join("out").join("cases.json"))
        .expect("run `node bench/cases.mjs` first");
    let cases: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let show: usize = args
        .iter()
        .position(|a| a == "--show")
        .and_then(|i| args.get(i + 1))
        .and_then(|n| n.parse().ok())
        .unwrap_or(3);
    let filter = args
        .iter()
        .find(|a| !a.starts_with("--") && a.parse::<usize>().is_err())
        .cloned();
    let (mut same, mut total, mut shown) = (0, 0, 0);
    let (mut opt_same, mut opt_total) = (0, 0);
    for c in &cases {
        let name = c["name"].as_str().unwrap();
        if filter.as_ref().is_some_and(|f| !name.contains(f.as_str())) {
            continue;
        }
        total += 1;
        let input = c["input"].as_str().unwrap();
        let candidates: Vec<String> = c["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect();
        let ours = std::panic::catch_unwind(|| updraft::compile_css(input, &here, &candidates));
        let ok = match (&ours, c["expected"]["css"].as_str()) {
            (Ok(Ok(css)), Some(expected)) => css == expected,
            (Ok(Err(_)), None) => true,
            _ => false,
        };
        if ok {
            same += 1;
        } else if shown < show {
            shown += 1;
            println!(
                "=== {name}\n--- input:\n{input}\n--- candidates: {}",
                candidates.join(" ")
            );
            match &ours {
                Ok(Ok(css)) => {
                    let expected = c["expected"]["css"]
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("ERROR {}", c["expected"]["error"]));
                    diff(&expected, css);
                }
                Ok(Err(e)) => println!(
                    "ours: ERROR {e}\nexpected:\n{}",
                    c["expected"]["css"].as_str().unwrap_or("")
                ),
                Err(_) => println!("ours: PANIC"),
            }
        }
        // Lightning CSS on Tailwind's own output, so a difference here is the optimizer's alone.
        if let Some(css) = c["expected"]["css"].as_str() {
            for (key, minify) in [("optimized", false), ("minified", true)] {
                let Some(expected) = c["expected"][key].as_str() else {
                    continue;
                };
                opt_total += 1;
                let got = optimize::optimize_with_map(css, minify, "input.css", None).0;
                if got == expected {
                    opt_same += 1;
                } else if shown < show {
                    shown += 1;
                    println!("=== {name} ({key})");
                    diff(expected, &got);
                }
            }
        }
    }
    println!("\n{same} of {total} cases byte for byte");
    if opt_total > 0 {
        println!("{opt_same} of {opt_total} optimized and minified forms byte for byte");
    }
}

fn diff(expected: &str, ours: &str) {
    let e: Vec<&str> = expected.lines().collect();
    let o: Vec<&str> = ours.lines().collect();
    let mut i = 0;
    while i < e.len() && i < o.len() && e[i] == o[i] {
        i += 1;
    }
    let from = i.saturating_sub(3);
    println!("first difference at line {}:", i + 1);
    for line in &e[from..(i + 8).min(e.len())] {
        println!("  tw| {}", line.chars().take(300).collect::<String>());
    }
    for line in &o[from..(i + 8).min(o.len())] {
        println!("  up| {}", line.chars().take(300).collect::<String>());
    }
}
