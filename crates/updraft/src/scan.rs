//! Finding a project's classes as Tailwind's CLI finds them.
//!
//! It uses Tailwind's own scanner (Oxide, vendored) and Tailwind's rules for where to look: the folder, or
//! `source(…)`, or nowhere; then the `@source`s; then the stylesheet's own file. The `updraft` command uses it, and so
//! can anything that builds a stylesheet as files change, so both write what Tailwind's CLI writes.
use std::path::Path;

pub use crate::oxide::{PublicSourceEntry, Scanner};

use crate::tw::{Compiler, Root};

fn text(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Returns where to look for classes for `compiler`'s stylesheet.
///
/// `base` is the folder Tailwind's CLI would run in, and `input` the stylesheet's own file, when it has one.
pub fn sources(compiler: &Compiler, base: &Path, input: Option<&Path>) -> Vec<PublicSourceEntry> {
    let mut out = match &compiler.root {
        Root::None => Vec::new(),
        Root::Auto => vec![PublicSourceEntry {
            base: text(base),
            pattern: "**/*".into(),
            negated: false,
        }],
        Root::Path { base, pattern } => vec![PublicSourceEntry {
            base: text(base),
            pattern: pattern.clone(),
            negated: false,
        }],
    };
    for s in &compiler.sources {
        out.push(PublicSourceEntry {
            base: text(&s.base),
            pattern: s.pattern.clone(),
            negated: s.negated,
        });
    }
    if let Some(i) = input
        && let (Some(dir), Some(name)) = (i.parent(), i.file_name())
    {
        out.push(PublicSourceEntry {
            base: text(dir),
            pattern: name.to_string_lossy().into_owned(),
            negated: false,
        });
    }
    out
}

/// Builds the stylesheet at `input` with every class found from `base`, as `tailwindcss -i input` run in `base` does.
///
/// Returns the stylesheet and the files that were scanned.
///
/// # Errors
///
/// Returns a message when `input` cannot be read or does not compile (see [`compile_css`](crate::compile_css)).
pub fn build(input: &Path, base: &Path) -> Result<(String, Vec<String>), String> {
    let css = std::fs::read_to_string(input).map_err(|e| format!("{}: {e}", input.display()))?;
    let dir = input.parent().unwrap_or(base);
    let mut compiler = crate::compiler_from(&css, dir, &text(input))?;
    let mut scanner = Scanner::new(sources(&compiler, base, Some(input)));
    let candidates = scanner.scan();
    let files = scanner.get_scanned_files();
    Ok((compiler.build(&candidates), files))
}
