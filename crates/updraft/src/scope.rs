//! A `@scope` written inside a style rule, lifted out of it as Tailwind 4 does:
//! `.m { @scope (.i) to (.l) { color: red } }` becomes
//! `@scope (.m .i) to (.l) { :where(:scope) { color: red } }`. Chromium resolves a
//! rule-nested scope without the scope round it; lifted, every browser agrees.

enum Node {
    Text(String),
    Block { prelude: String, body: Vec<Node> },
}

fn parse(css: &str, at: &mut usize) -> Vec<Node> {
    let b = css.as_bytes();
    let mut out = Vec::new();
    let mut start = *at;
    let mut quote = 0u8;
    while *at < b.len() {
        let c = b[*at];
        if quote != 0 {
            if c == quote && b[*at - 1] != b'\\' {
                quote = 0;
            }
        } else if c == b'"' || c == b'\'' {
            quote = c;
        } else if c == b'{' {
            // What came before the brace, back to the last `;` or `}`, is the block's prelude.
            let chunk = &css[start..*at];
            let split = chunk.rfind(';').map_or(0, |i| i + 1);
            if split > 0 {
                out.push(Node::Text(chunk[..split].to_string()));
            }
            let prelude = chunk[split..].trim().to_string();
            *at += 1;
            let body = parse(css, at);
            out.push(Node::Block { prelude, body });
            start = *at;
            continue;
        } else if c == b'}' {
            if start < *at {
                out.push(Node::Text(css[start..*at].to_string()));
            }
            *at += 1;
            return out;
        }
        *at += 1;
    }
    if start < b.len() {
        out.push(Node::Text(css[start..].to_string()));
    }
    out
}

fn lift(nodes: Vec<Node>) -> Vec<Node> {
    let mut out = Vec::new();
    for node in nodes {
        let Node::Block { prelude, body } = node else {
            out.push(node);
            continue;
        };
        let body = lift(body);
        if prelude.starts_with('@') {
            out.push(Node::Block { prelude, body });
            continue;
        }
        // A style rule: its nested scopes come out after it, their start under its selector.
        let mut kept = Vec::new();
        let mut lifted = Vec::new();
        for child in body {
            match child {
                Node::Block {
                    prelude: inner,
                    body: scoped,
                } if inner.starts_with("@scope") => {
                    let rest = inner["@scope".len()..].trim();
                    let (start, limit) = match rest
                        .strip_prefix('(')
                        .and_then(|r| r.find(')').map(|i| (&r[..i], r[i + 1..].trim())))
                    {
                        Some((s, l)) => (s.trim().to_string(), l.to_string()),
                        None => (String::new(), rest.to_string()),
                    };
                    let parent = if prelude.contains(',') {
                        format!(":is({prelude})")
                    } else {
                        prelude.clone()
                    };
                    let start = if start.is_empty() {
                        parent
                    } else if start.contains('&') {
                        start.replace('&', &parent)
                    } else {
                        format!("{parent} {start}")
                    };
                    // Declarations straight in the scope are its root's.
                    let (decls, rules): (Vec<Node>, Vec<Node>) =
                        scoped.into_iter().partition(|n| matches!(n, Node::Text(_)));
                    let mut inner_body = Vec::new();
                    let said: String = decls
                        .iter()
                        .map(|n| {
                            if let Node::Text(t) = n {
                                t.as_str()
                            } else {
                                ""
                            }
                        })
                        .collect();
                    if !said.trim().is_empty() {
                        inner_body.push(Node::Block {
                            prelude: ":where(:scope)".into(),
                            body: vec![Node::Text(said)],
                        });
                    }
                    inner_body.extend(rules);
                    let head = if limit.is_empty() {
                        format!("@scope ({start})")
                    } else {
                        format!("@scope ({start}) {limit}")
                    };
                    lifted.push(Node::Block {
                        prelude: head,
                        body: inner_body,
                    });
                }
                other => kept.push(other),
            }
        }
        if kept
            .iter()
            .any(|n| !matches!(n, Node::Text(t) if t.trim().is_empty()))
        {
            out.push(Node::Block {
                prelude,
                body: kept,
            });
        }
        out.extend(lifted);
    }
    out
}

fn write(nodes: &[Node], out: &mut String) {
    for node in nodes {
        match node {
            Node::Text(t) => out.push_str(t),
            Node::Block { prelude, body } => {
                out.push_str(prelude);
                out.push_str(" {");
                write(body, out);
                out.push('}');
            }
        }
    }
}

/// Lifts every rule-nested `@scope` to the top; a stylesheet without any comes back as it was.
pub fn hoist(css: &str) -> String {
    if !css.contains("@scope") {
        return css.to_string();
    }
    let mut at = 0;
    let nodes = lift(parse(css, &mut at));
    let mut out = String::with_capacity(css.len());
    write(&nodes, &mut out);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_scope_inside_a_rule_is_lifted_out_of_it() {
        let css = "@scope (.o) to (.ol) { .m { @scope (.i) to (.il) { text-decoration-line: underline; } } }";
        let out: String = super::hoist(css)
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        assert_eq!(
            out,
            "@scope(.o)to(.ol){@scope(.m.i)to(.il){:where(:scope){text-decoration-line:underline;}}}"
        );
    }
}
