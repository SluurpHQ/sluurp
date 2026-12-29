//! Where each element came from, for the Design tools (Hawkeye): while developing, an app's elements are drawn with
//! `data-src="<file>@<offset>"`, the byte offset in the file as it is on disk, which the canvas reads back to know
//! which source a selected element is. Markdown pages are marked as they are drawn; JSX in the file itself, as Bun
//! loads it (a component passes the attribute to the element it draws, as the kit's do).

use oxc::allocator::Allocator;
use oxc::ast::ast::{JSXAttributeItem, JSXAttributeName, JSXElement};
use oxc::ast_visit::{Visit, walk};
use oxc::parser::Parser;
use oxc::span::{GetSpan, SourceType};

pub const ATTR: &str = "data-src";

/// Marked: an app's Markdown pages, served for development.
pub fn wanted_markdown(name: &str) -> bool {
    name.ends_with(".md") && !crate::transpile::minifying() && crate::dev::HOT_SERVED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Each JSX element's mark: where to put it (after the element's name) and its start in the file.
#[derive(Default)]
struct Marks {
    at: Vec<(u32, u32)>,
}
impl<'a> Visit<'a> for Marks {
    fn visit_jsx_element(&mut self, e: &JSXElement<'a>) {
        let has = e.opening_element.attributes.iter().any(|a| matches!(a, JSXAttributeItem::Attribute(x) if matches!(&x.name, JSXAttributeName::Identifier(i) if i.name == ATTR)));
        if !has {
            self.at.push((e.opening_element.name.span().end, e.span.start));
        }
        walk::walk_jsx_element(self, e);
    }
}

/// `source` (the app's file `name`, as the app has it: `routes/index.tsx`) with each JSX element marked with where it
/// is written; `None` when it has none or does not parse (then it is loaded as it is).
pub fn marked(name: &str, source: &str) -> Option<String> {
    if !(name.ends_with(".tsx") || name.ends_with(".jsx")) {
        return None;
    }
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::from_path(name).ok()?).parse();
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    let mut marks = Marks::default();
    marks.visit_program(&parsed.program);
    if marks.at.is_empty() {
        return None;
    }
    let file = name.trim_start_matches('/');
    let mut out = String::with_capacity(source.len() + marks.at.len() * (file.len() + 20));
    let mut from = 0usize;
    marks.at.sort_by_key(|(at, _)| *at);
    for (at, start) in marks.at {
        out.push_str(&source[from..at as usize]);
        out.push_str(&format!(" {ATTR}=\"{file}@{start}\""));
        from = at as usize;
    }
    out.push_str(&source[from..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_element_says_where_it_is_written() {
        let source = "export default () => <main className=\"p-8\"><h1>Home</h1><Card title=\"x\" /></main>;\n";
        let out = marked("routes/index.tsx", source).unwrap();
        let start = |s: &str| source.find(s).unwrap();
        assert!(out.contains(&format!("<main data-src=\"routes/index.tsx@{}\" className=\"p-8\">", start("<main"))), "{out}");
        assert!(out.contains(&format!("<h1 data-src=\"routes/index.tsx@{}\">", start("<h1"))), "{out}");
        assert!(out.contains(&format!("<Card data-src=\"routes/index.tsx@{}\" title", start("<Card"))), "{out}");
        // One marked already keeps its own; a file without JSX, or that does not parse, is left as it is.
        assert_eq!(marked("a.tsx", "export const A = () => <b data-src=\"x\">1</b>;"), None);
        assert_eq!(marked("a.ts", "export const a = 1;"), None);
        assert_eq!(marked("a.tsx", "export const A = () => <b>1</c>;"), None);
    }
}
