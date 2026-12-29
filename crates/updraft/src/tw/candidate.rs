//! Tailwind's candidate parser (`candidate.ts`): a class name as variants and a utility.

use std::rc::Rc;
use std::sync::LazyLock;

use regex::Regex;

use super::design::DesignSystem;
use super::utils::{decode_arbitrary_value, is_valid_arbitrary, segment};

#[derive(Debug, Clone, PartialEq)]
pub struct Modifier {
    pub arbitrary: bool,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UValue {
    Arbitrary {
        data_type: Option<String>,
        value: String,
    },
    Named {
        value: String,
        fraction: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct VValue {
    pub arbitrary: bool,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Variant {
    Arbitrary {
        selector: String,
        relative: bool,
    },
    Static {
        root: String,
    },
    Functional {
        root: String,
        value: Option<VValue>,
        modifier: Option<Modifier>,
    },
    Compound {
        root: String,
        modifier: Option<Modifier>,
        variant: Rc<Variant>,
    },
}

impl Variant {
    pub fn root(&self) -> &str {
        match self {
            Variant::Arbitrary { .. } => "",
            Variant::Static { root }
            | Variant::Functional { root, .. }
            | Variant::Compound { root, .. } => root,
        }
    }
    pub fn modifier(&self) -> Option<&Modifier> {
        match self {
            Variant::Functional { modifier, .. } | Variant::Compound { modifier, .. } => {
                modifier.as_ref()
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Arbitrary,
    Static,
    Functional,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub kind: Kind,
    /// The utility's name (static and functional).
    pub root: String,
    /// An arbitrary property's name and value.
    pub property: String,
    pub arbitrary_value: String,
    pub value: Option<UValue>,
    pub modifier: Option<Modifier>,
    pub variants: Vec<Rc<Variant>>,
    pub important: bool,
    pub raw: String,
}

static IS_VALID_NAMED_VALUE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9_.%-]+$").unwrap());

pub fn parse_candidate(input: &str, ds: &DesignSystem) -> Vec<Candidate> {
    let mut out = Vec::new();
    let mut raw_variants = segment(input, ':');
    if let Some(prefix) = &ds.theme.prefix {
        if raw_variants.len() == 1 || &raw_variants[0] != prefix {
            return out;
        }
        raw_variants.remove(0);
    }
    let mut base = raw_variants.pop().unwrap_or_default();
    let mut variants = Vec::new();
    for raw in raw_variants.iter().rev() {
        match ds.parse_variant(raw) {
            Some(v) => variants.push(v),
            None => return out,
        }
    }

    let mut important = false;
    if base.ends_with('!') {
        important = true;
        base.pop();
    } else if base.starts_with('!') {
        important = true;
        base.remove(0);
    }

    let make = |kind: Kind| Candidate {
        kind,
        root: String::new(),
        property: String::new(),
        arbitrary_value: String::new(),
        value: None,
        modifier: None,
        variants: variants.clone(),
        important,
        raw: input.to_string(),
    };

    if ds.utilities.has(&base, false) && !base.contains('[') {
        out.push(Candidate {
            root: base.clone(),
            ..make(Kind::Static)
        });
    }

    let parts = segment(&base, '/');
    if parts.len() > 2 && !parts[2].is_empty() {
        return out;
    }
    let mut base_without_modifier = parts[0].clone();
    let modifier_segment = parts.get(1).cloned();
    let parsed_modifier = modifier_segment.as_deref().map(parse_modifier);
    if let Some(None) = parsed_modifier {
        return out;
    }
    let parsed_modifier = parsed_modifier.flatten();

    if base_without_modifier.starts_with('[') {
        if !base_without_modifier.ends_with(']') {
            return out;
        }
        let c = base_without_modifier
            .as_bytes()
            .get(1)
            .copied()
            .unwrap_or(0);
        if c != b'-' && !c.is_ascii_lowercase() {
            return out;
        }
        base_without_modifier =
            base_without_modifier[1..base_without_modifier.len() - 1].to_string();
        let Some(idx) = base_without_modifier.find(':') else {
            return out;
        };
        if idx == 0 || idx == base_without_modifier.len() - 1 {
            return out;
        }
        let property = base_without_modifier[..idx].to_string();
        let value = decode_arbitrary_value(&base_without_modifier[idx + 1..]);
        if !is_valid_arbitrary(&value) {
            return out;
        }
        out.push(Candidate {
            property,
            arbitrary_value: value,
            modifier: parsed_modifier,
            ..make(Kind::Arbitrary)
        });
        return out;
    }

    let roots: Vec<(String, Option<String>)> = if base_without_modifier.ends_with(']') {
        let Some(idx) = base_without_modifier.find("-[") else {
            return out;
        };
        let root = &base_without_modifier[..idx];
        if !ds.utilities.has(root, true) {
            return out;
        }
        vec![(
            root.to_string(),
            Some(base_without_modifier[idx + 1..].to_string()),
        )]
    } else if base_without_modifier.ends_with(')') {
        let Some(idx) = base_without_modifier.find("-(") else {
            return out;
        };
        let root = &base_without_modifier[..idx];
        if !ds.utilities.has(root, true) {
            return out;
        }
        let mut value = base_without_modifier[idx + 2..base_without_modifier.len() - 1].to_string();
        let parts = segment(&value, ':');
        let mut data_type = None;
        if parts.len() == 2 {
            data_type = Some(parts[0].clone());
            value = parts[1].clone();
        }
        if !value.starts_with("--") {
            return out;
        }
        if !is_valid_arbitrary(&value) {
            return out;
        }
        let v = match data_type {
            None => format!("[var({value})]"),
            Some(t) => format!("[{t}:var({value})]"),
        };
        vec![(root.to_string(), Some(v))]
    } else {
        find_roots(&base_without_modifier, &|r| ds.utilities.has(r, true))
    };

    for (root, value) in roots {
        let mut candidate = Candidate {
            root,
            modifier: parsed_modifier.clone(),
            ..make(Kind::Functional)
        };
        let Some(value) = value else {
            out.push(candidate);
            continue;
        };
        if let Some(start) = value.find('[') {
            if !value.ends_with(']') {
                return out;
            }
            let mut arbitrary = decode_arbitrary_value(&value[start + 1..value.len() - 1]);
            if !is_valid_arbitrary(&arbitrary) {
                continue;
            }
            let mut typehint: Option<String> = None;
            for (i, c) in arbitrary.bytes().enumerate() {
                if c == b':' {
                    typehint = Some(arbitrary[..i].to_string());
                    arbitrary = arbitrary[i + 1..].to_string();
                    break;
                }
                if c == b'-' || c.is_ascii_lowercase() {
                    continue;
                }
                break;
            }
            if arbitrary.is_empty() || arbitrary.trim().is_empty() {
                continue;
            }
            if typehint.as_deref() == Some("") {
                continue;
            }
            candidate.value = Some(UValue::Arbitrary {
                data_type: typehint,
                value: arbitrary,
            });
        } else {
            let fraction = match (&modifier_segment, &candidate.modifier) {
                (None, _) => None,
                (Some(_), Some(m)) if m.arbitrary => None,
                (Some(m), _) => Some(format!("{value}/{m}")),
            };
            if !IS_VALID_NAMED_VALUE.is_match(&value) {
                continue;
            }
            candidate.value = Some(UValue::Named { value, fraction });
        }
        out.push(candidate);
    }
    out
}

fn parse_modifier(modifier: &str) -> Option<Modifier> {
    if modifier.starts_with('[') && modifier.ends_with(']') && modifier.len() >= 2 {
        let value = decode_arbitrary_value(&modifier[1..modifier.len() - 1]);
        if !is_valid_arbitrary(&value) || value.trim().is_empty() {
            return None;
        }
        return Some(Modifier {
            arbitrary: true,
            value,
        });
    }
    if modifier.starts_with('(') && modifier.ends_with(')') && modifier.len() >= 2 {
        let inner = &modifier[1..modifier.len() - 1];
        if !inner.starts_with("--") || !is_valid_arbitrary(inner) {
            return None;
        }
        return Some(Modifier {
            arbitrary: true,
            value: decode_arbitrary_value(&format!("var({inner})")),
        });
    }
    if !IS_VALID_NAMED_VALUE.is_match(modifier) {
        return None;
    }
    Some(Modifier {
        arbitrary: false,
        value: modifier.to_string(),
    })
}

pub fn parse_variant(variant: &str, ds: &DesignSystem) -> Option<Variant> {
    if variant.starts_with('[') && variant.ends_with(']') && variant.len() >= 2 {
        if variant.as_bytes().get(1) == Some(&b'@') && variant.contains('&') {
            return None;
        }
        let mut selector = decode_arbitrary_value(&variant[1..variant.len() - 1]);
        if !is_valid_arbitrary(&selector) || selector.trim().is_empty() {
            return None;
        }
        let relative = matches!(selector.as_bytes()[0], b'>' | b'+' | b'~');
        if !relative && !selector.starts_with('@') && !selector.contains('&') {
            selector = format!("&:is({selector})");
        }
        return Some(Variant::Arbitrary { selector, relative });
    }

    let parts = segment(variant, '/');
    if parts.len() > 2 && !parts[2].is_empty() {
        return None;
    }
    let without_modifier = &parts[0];
    let mut modifier = parts.get(1).cloned();
    let roots = find_roots(without_modifier, &|r| ds.variants.has(r));
    for (root, value) in roots {
        match ds.variants.kind(&root) {
            Some(super::variants::VKind::Static) => {
                if value.is_some() || modifier.is_some() {
                    return None;
                }
                return Some(Variant::Static { root });
            }
            Some(super::variants::VKind::Functional) => {
                let parsed_modifier = match &modifier {
                    None => None,
                    Some(m) => Some(parse_modifier(m)?),
                };
                let Some(value) = value else {
                    return Some(Variant::Functional {
                        root,
                        modifier: parsed_modifier,
                        value: None,
                    });
                };
                if value.ends_with(']') {
                    if !value.starts_with('[') {
                        continue;
                    }
                    let arbitrary = decode_arbitrary_value(&value[1..value.len() - 1]);
                    if !is_valid_arbitrary(&arbitrary) || arbitrary.trim().is_empty() {
                        return None;
                    }
                    return Some(Variant::Functional {
                        root,
                        modifier: parsed_modifier,
                        value: Some(VValue {
                            arbitrary: true,
                            value: arbitrary,
                        }),
                    });
                }
                if value.ends_with(')') {
                    if !value.starts_with('(') {
                        continue;
                    }
                    let arbitrary = decode_arbitrary_value(&value[1..value.len() - 1]);
                    if !is_valid_arbitrary(&arbitrary)
                        || arbitrary.trim().is_empty()
                        || !arbitrary.starts_with("--")
                    {
                        return None;
                    }
                    return Some(Variant::Functional {
                        root,
                        modifier: parsed_modifier,
                        value: Some(VValue {
                            arbitrary: true,
                            value: format!("var({arbitrary})"),
                        }),
                    });
                }
                if !IS_VALID_NAMED_VALUE.is_match(&value) {
                    continue;
                }
                return Some(Variant::Functional {
                    root,
                    modifier: parsed_modifier,
                    value: Some(VValue {
                        arbitrary: false,
                        value,
                    }),
                });
            }
            Some(super::variants::VKind::Compound) => {
                let mut value = value?;
                if let Some(m) = &modifier
                    && (root == "not" || root == "has" || root == "in")
                {
                    value = format!("{value}/{m}");
                    modifier = None;
                }
                let sub = ds.parse_variant(&value)?;
                if !ds.variants.compounds_with(&root, &sub) {
                    return None;
                }
                let parsed_modifier = match &modifier {
                    None => None,
                    Some(m) => Some(parse_modifier(m)?),
                };
                return Some(Variant::Compound {
                    root,
                    modifier: parsed_modifier,
                    variant: sub,
                });
            }
            None => {}
        }
    }
    None
}

/// Returns the ways a name splits into a known root and a value, longest root first.
pub fn find_roots(input: &str, exists: &dyn Fn(&str) -> bool) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    if exists(input) {
        out.push((input.to_string(), None));
    }
    let mut idx = input.rfind('-');
    while let Some(i) = idx {
        if i == 0 {
            break;
        }
        let maybe = &input[..i];
        if exists(maybe) {
            let value = &input[i + 1..];
            if value.is_empty() {
                break;
            }
            if maybe == "@" && exists("@") && input.as_bytes()[i] == b'-' {
                break;
            }
            out.push((maybe.to_string(), Some(value.to_string())));
        }
        idx = input[..i].rfind('-');
    }
    if input.starts_with('@') && exists("@") {
        out.push(("@".to_string(), Some(input[1..].to_string())));
    }
    out
}
