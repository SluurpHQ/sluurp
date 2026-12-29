//! XML for an app's server code, as `Sluurp.XML` (beside YAML, TOML and JSON5): a document read into a
//! tree the sandbox walks or makes an object of (see `webapi.js`). Read with roxmltree, safely: a document with a DTD is refused
//! (so no entities are expanded, "billion laughs"), nothing outside the document is ever read (no external
//! entities), and its size is capped.

use crate::error::{Error, Result};
use serde_json::{Map, Value, json};

/// The most a document may hold: 10 MB of text, 1,000,000 nodes.
const MAX_BYTES: usize = 10 * 1024 * 1024;
const MAX_NODES: u32 = 1_000_000;

/// A document as a tree: each element `{ n, a, c }` (its name, its attributes, its children), each run of
/// text a string. Names are local, their namespace's prefix left off; `xmlns` declarations are attributes.
pub fn parse(text: &str) -> Result<Value> {
    if text.len() > MAX_BYTES {
        return Err(Error::bad("XML: larger than 10 MB"));
    }
    let options = roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: MAX_NODES, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(text, options).map_err(|e| Error::bad(format!("XML: {e}")))?;
    Ok(element(doc.root_element()))
}

fn element(n: roxmltree::Node) -> Value {
    let mut a = Map::new();
    for ns in n.namespaces() {
        if n.parent_element().is_none_or(|p| !p.namespaces().any(|q| q == ns)) {
            let key = ns.name().map(|p| format!("xmlns:{p}")).unwrap_or_else(|| "xmlns".into());
            a.insert(key, json!(ns.uri()));
        }
    }
    for at in n.attributes() {
        a.insert(at.name().to_string(), json!(at.value()));
    }
    let c: Vec<Value> = n
        .children()
        .filter_map(|c| {
            if c.is_element() {
                Some(element(c))
            } else if c.is_text() {
                c.text().map(|t| json!(t))
            } else {
                None
            }
        })
        .collect();
    json!({ "n": n.tag_name().name(), "a": a, "c": c })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_of_names_attributes_and_text() {
        let v = parse(r#"<?xml version="1.0"?><cbc:Invoice xmlns:cbc="urn:x"><cbc:ID>INV-42</cbc:ID><Line n="1">a &amp; b<![CDATA[<c>]]></Line></cbc:Invoice>"#).unwrap();
        assert_eq!(v["n"], "Invoice");
        assert_eq!(v["a"]["xmlns:cbc"], "urn:x");
        assert_eq!(v["c"][0]["c"][0], "INV-42");
        assert_eq!(v["c"][1]["a"]["n"], "1");
        let text: String = v["c"][1]["c"].as_array().unwrap().iter().filter_map(|t| t.as_str()).collect();
        assert_eq!(text, "a & b<c>");
    }

    #[test]
    fn attacks_are_refused() {
        assert!(parse(r#"<!DOCTYPE l [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;&a;">]><r>&b;</r>"#).is_err());
        assert!(parse(r#"<!DOCTYPE r [<!ENTITY x SYSTEM "file:///etc/passwd">]><r>&x;</r>"#).is_err());
        assert!(parse("<r><unclosed></r>").is_err());
    }
}
