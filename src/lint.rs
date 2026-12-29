//! The few checks worth making on every edit, from the scope analysis oxc
//! already does: a component used in JSX that nothing declares (`<Buton>`),
//! and an import nothing uses. Both are certain, not style: no rule set, no
//! configuration, nothing to argue with.

use oxc::allocator::Allocator;
use oxc::parser::Parser;
use oxc::semantic::SemanticBuilder;
use oxc::span::SourceType;
use std::path::Path;

/// One thing found, at a byte offset into the source.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Warning {
    pub message: String,
    pub at: usize,
    /// How many bytes it covers, for an editor to underline.
    pub len: usize,
}

/// Names a file may import only for the JSX transform's sake.
const PRAGMAS: [&str; 3] = ["h", "React", "Fragment"];

/// What the checks find in `source`; nothing when it does not parse, since
/// the parser's own error is the one to show then.
pub fn check(name: &str, source: &str) -> Vec<Warning> {
    let allocator = Allocator::default();
    let source_type = SourceType::from_path(Path::new(name)).unwrap_or_else(|_| SourceType::tsx());
    let parsed = Parser::new(&allocator, source, source_type).parse();
    if !parsed.diagnostics.is_empty() {
        return Vec::new();
    }
    let built = SemanticBuilder::new().build(&parsed.program);
    let semantic = built.semantic;
    let scoping = semantic.scoping();
    let mut out = Vec::new();

    // A capitalised tag nothing declares: `<Buton>` where `Button` was meant.
    struct Tags<'s, 'a> {
        scoping: &'s oxc::semantic::Scoping,
        out: &'s mut Vec<Warning>,
        _a: std::marker::PhantomData<&'a ()>,
    }
    impl<'s, 'a> oxc::ast_visit::Visit<'a> for Tags<'s, 'a> {
        fn visit_jsx_opening_element(&mut self, it: &oxc::ast::ast::JSXOpeningElement<'a>) {
            if let oxc::ast::ast::JSXElementName::IdentifierReference(r) = &it.name {
                let unresolved = r
                    .reference_id
                    .get()
                    .is_none_or(|id| self.scoping.get_reference(id).symbol_id().is_none());
                if unresolved && r.name.starts_with(|c: char| c.is_ascii_uppercase()) {
                    self.out.push(Warning {
                        message: format!("{} is not defined", r.name),
                        at: r.span.start as usize,
                        len: r.span.size() as usize,
                    });
                }
            }
            oxc::ast_visit::walk::walk_jsx_opening_element(self, it);
        }
    }
    oxc::ast_visit::Visit::visit_program(
        &mut Tags {
            scoping,
            out: &mut out,
            _a: std::marker::PhantomData,
        },
        &parsed.program,
    );

    // An import nothing reads.
    for symbol in scoping.symbol_ids() {
        if !scoping.symbol_flags(symbol).is_import()
            || !scoping.get_resolved_reference_ids(symbol).is_empty()
        {
            continue;
        }
        let name = scoping.symbol_name(symbol);
        if PRAGMAS.contains(&name) {
            continue;
        }
        out.push(Warning {
            message: format!("{name} is imported but never used"),
            at: scoping.symbol_span(symbol).start as usize,
            len: name.len(),
        });
    }
    out.sort_by_key(|w| w.at);
    out
}

/// A prop given a word its type does not list: `<Button size="huge">`,
/// where the size is one of `"sm" | "lg"`. `types(component, prop)` is the
/// prop's declared type, when the component is known.
pub fn check_values(
    name: &str,
    source: &str,
    types: impl Fn(&str, &str) -> Option<String>,
) -> Vec<Warning> {
    use oxc::ast::ast::{JSXAttributeItem, JSXAttributeName, JSXAttributeValue, JSXElementName};
    let allocator = Allocator::default();
    let source_type = SourceType::from_path(Path::new(name)).unwrap_or_else(|_| SourceType::tsx());
    let parsed = Parser::new(&allocator, source, source_type).parse();
    if !parsed.diagnostics.is_empty() {
        return Vec::new();
    }
    struct Values<'f, F: Fn(&str, &str) -> Option<String>> {
        types: &'f F,
        out: Vec<Warning>,
    }
    impl<'a, F: Fn(&str, &str) -> Option<String>> oxc::ast_visit::Visit<'a> for Values<'_, F> {
        fn visit_jsx_opening_element(&mut self, it: &oxc::ast::ast::JSXOpeningElement<'a>) {
            if let JSXElementName::IdentifierReference(r) = &it.name {
                for item in &it.attributes {
                    let JSXAttributeItem::Attribute(a) = item else {
                        continue;
                    };
                    let (
                        JSXAttributeName::Identifier(prop),
                        Some(JSXAttributeValue::StringLiteral(value)),
                    ) = (&a.name, &a.value)
                    else {
                        continue;
                    };
                    let Some(kind) = (self.types)(r.name.as_str(), prop.name.as_str()) else {
                        continue;
                    };
                    let words: Vec<&str> = kind.split('"').skip(1).step_by(2).collect();
                    // Only a type that is words and nothing else: `string | "sm"` takes anything.
                    let only_words = !words.is_empty()
                        && kind
                            .split('|')
                            .all(|part| part.trim().starts_with('"') || part.trim() == "undefined");
                    if only_words && !words.contains(&value.value.as_str()) {
                        self.out.push(Warning {
                            message: format!(
                                "\"{}\" is not a {} of {}: {}",
                                value.value,
                                prop.name,
                                r.name,
                                words.join(", ")
                            ),
                            at: value.span.start as usize + 1,
                            len: value.value.len().max(1),
                        });
                    }
                }
            }
            oxc::ast_visit::walk::walk_jsx_opening_element(self, it);
        }
    }
    let mut v = Values {
        types: &types,
        out: Vec::new(),
    };
    oxc::ast_visit::Visit::visit_program(&mut v, &parsed.program);
    v.out
}

/// `line:col`, both from 1, of a byte offset.
pub fn line_col(source: &str, at: usize) -> (usize, usize) {
    let before = &source[..at.min(source.len())];
    let line = before.matches('\n').count() + 1;
    let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, col)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_misspelt_component_is_named() {
        let found = check(
            "a.tsx",
            "import { Button } from \"k\";\nexport default () => <Buton>Hi</Buton>;\n",
        );
        let messages: Vec<_> = found.iter().map(|w| w.message.as_str()).collect();
        assert!(messages.contains(&"Buton is not defined"));
        assert!(messages.contains(&"Button is imported but never used"));
        assert_eq!(
            line_col(
                "import { Button } from \"k\";\nexport default () => <Buton>Hi</Buton>;\n",
                found[1].at
            ),
            (2, 23)
        );
    }

    #[test]
    fn what_is_declared_and_used_passes_and_globals_are_left_alone() {
        let found = check(
            "a.tsx",
            "import { Button } from \"k\";\nconst M = new Map();\nexport default () => <div><Button>{String(M.size)}</Button></div>;\n",
        );
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn a_word_the_type_does_not_list_is_named() {
        let types = |c: &str, p: &str| {
            (c == "Button" && p == "size").then(|| "\"sm\" | \"lg\"".to_string())
        };
        let found = check_values(
            "a.tsx",
            "export default () => <Button size=\"huge\">x</Button>;",
            types,
        );
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].message, "\"huge\" is not a size of Button: sm, lg");
        assert!(
            check_values(
                "a.tsx",
                "export default () => <Button size=\"sm\" />;",
                types
            )
            .is_empty()
        );
    }

    #[test]
    fn a_type_used_only_as_a_type_counts_as_used() {
        let found = check(
            "a.ts",
            "import type { Story } from \"k\";\nexport const s: Story = {} as Story;\n",
        );
        assert!(found.is_empty(), "{found:?}");
    }
}
