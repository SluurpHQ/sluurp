//! The subset, measured against the thing it is a subset of.
//!
//! Every component of a Tailwind component kit, its source scanned and generated. The question is
//! not whether it all resolves — a subset by definition need not — but
//! whether anything it fails on is a *utility*, because that is the only kind
//! of failure that makes a page silently wrong.
//!
//! # Why this is opt-in
//!
//! The corpus is somebody else's source, and this repository does not vendor
//! anybody else's source. So the test fetches nothing and vendors nothing: it
//! runs when a directory of components is pointed at it and skips otherwise.
//!
//!     TAILWIND_CORPUS=/path/to/components cargo test --test corpus
//!
//! The directory is whatever the kit's `add` command writes, or its registry's JSON
//! unpacked one file per component.

use std::collections::BTreeSet;
use updraft as tailwind;

/// Things the scanner picks up that are not classes and never were.
///
/// A generous scanner is the right trade — a false positive costs a failed
/// parse, a false negative costs a missing style — but it means the residue
/// has to be categorised rather than counted, or the number means nothing.
fn is_noise(token: &str) -> bool {
    // A `data-slot="menu-item"` attribute *value*, which is a name this file
    // gives a part of itself and not a class anybody styles.
    let attribute_value = token
        .chars()
        .all(|c| c.is_ascii_lowercase() || c == '-' || c == '/')
        && !token.contains(':');

    // TypeScript, which shares a great deal of punctuation with Tailwind.
    let typescript = token.contains('[')
        && (token.contains(" as ")
            || token.contains("typeof")
            || token.contains(", ")
            || token.chars().any(|c| c.is_ascii_uppercase())
            || token.starts_with('[') && !token.contains(':'));

    attribute_value || typescript
}

#[test]
fn every_utility_in_the_corpus_resolves() {
    let Ok(dir) = std::env::var("TAILWIND_CORPUS") else {
        eprintln!("TAILWIND_CORPUS is not set; skipping");
        return;
    };

    let sources: Vec<String> = std::fs::read_dir(&dir)
        .expect("corpus directory")
        .filter_map(|e| e.ok())
        .map(|e| std::fs::read_to_string(e.path()).unwrap_or_default())
        .collect();
    assert!(!sources.is_empty(), "no files in {dir}");

    let mut classes = BTreeSet::new();
    for source in &sources {
        classes.extend(tailwind::scan(source));
    }
    let sheet = tailwind::generate(&classes);

    let gaps: Vec<&String> = sheet.unknown.iter().filter(|t| !is_noise(t)).collect();

    println!(
        "{} files, {} candidate classes, {} bytes of CSS",
        sources.len(),
        classes.len(),
        sheet.css.len()
    );
    println!(
        "{} unresolved, of which {} are utilities",
        sheet.unknown.len(),
        gaps.len()
    );
    for gap in &gaps {
        println!("  MISSING: {gap}");
    }

    assert!(
        classes.len() > 800,
        "the scanner found {} classes, which is too few to be reading the corpus",
        classes.len()
    );
    assert!(
        gaps.is_empty(),
        "utilities this engine does not implement: {gaps:?}"
    );

    // The whole of such a kit's vocabulary in well under a hundred kilobytes,
    // which is the argument for generating rather than shipping Tailwind.
    assert!(
        sheet.css.len() < 120_000,
        "{} bytes is more than expected",
        sheet.css.len()
    );
}
