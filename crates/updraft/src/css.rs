//! Tailwind's CSS parser and printer (`css-parser.ts`, `toCss` in `ast.ts`), ported as they are: the same tree
//! from the same text, and the same text from the same tree, so a stylesheet comes out byte for byte as Tailwind's.

use std::rc::Rc;

/// What a context node says about what it holds: where it was imported from, whether it is a reference, theme.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ctx {
    pub base: Option<String>,
    pub source_base: Option<String>,
    pub reference: Option<bool>,
    pub theme: Option<bool>,
    /// Where the utilities go (`@tailwind utilities`), and where the theme's variables go (the first `@theme`).
    pub utilities: bool,
    pub theme_rule: bool,
}

impl Ctx {
    /// Merges `other` over these, as `Object.assign` does.
    pub fn merge(&mut self, other: &Ctx) {
        if other.base.is_some() {
            self.base = other.base.clone();
        }
        if other.source_base.is_some() {
            self.source_base = other.source_base.clone();
        }
        if other.reference.is_some() {
            self.reference = other.reference;
        }
        if other.theme.is_some() {
            self.theme = other.theme;
        }
    }
    pub fn is_reference(&self) -> bool {
        self.reference == Some(true)
    }
}

/// A stylesheet's text, and the file it came from (none for the output).
#[derive(Debug)]
pub struct Source {
    pub file: Option<String>,
    pub code: String,
}

/// Where a node came from: a range of a source's text, in bytes.
#[derive(Debug, Clone)]
pub struct Loc {
    pub source: Rc<Source>,
    pub start: usize,
    pub end: usize,
}

/// Locations do not make two nodes different.
impl PartialEq for Loc {
    fn eq(&self, _: &Loc) -> bool {
        true
    }
}

thread_local! {
    static NEXT_ID: std::cell::Cell<u32> = const { std::cell::Cell::new(1) };
}

/// Returns a new declaration identity. Tailwind shares declaration objects between rules (a variant with two selectors)
/// and its printer records each one's last position; a clone that keeps the id is that sharing.
pub fn next_id() -> u32 {
    NEXT_ID.with(|n| {
        let id = n.get();
        n.set(id.wrapping_add(1));
        id
    })
}

/// Gives every declaration a new identity, as `cloneAstNode` makes new objects.
pub fn fresh_ids(nodes: &mut [Node]) {
    for n in nodes {
        match n {
            Node::Decl { id, .. } => *id = next_id(),
            other => {
                if let Some(c) = other.children_mut() {
                    fresh_ids(c);
                }
            }
        }
    }
}

/// Sets `loc` on every node that has no location (`node.src ??= …`).
pub fn default_src(nodes: &mut [Node], loc: &Option<Loc>) {
    for n in nodes {
        match n {
            Node::Rule { src, .. }
            | Node::AtRule { src, .. }
            | Node::Decl { src, .. }
            | Node::Comment { src, .. }
                if src.is_none() =>
            {
                *src = loc.clone();
            }
            _ => {}
        }
        if let Some(c) = n.children_mut() {
            default_src(c, loc);
        }
    }
}

/// Sets `loc` on every node (`node.src = …`).
pub fn set_src(nodes: &mut [Node], loc: &Option<Loc>) {
    for n in nodes {
        match n {
            Node::Rule { src, .. }
            | Node::AtRule { src, .. }
            | Node::Decl { src, .. }
            | Node::Comment { src, .. } => *src = loc.clone(),
            _ => {}
        }
        if let Some(c) = n.children_mut() {
            set_src(c, loc);
        }
    }
}

/// A node of a stylesheet.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Rule {
        selector: String,
        nodes: Vec<Node>,
        src: Option<Loc>,
    },
    AtRule {
        name: String,
        params: String,
        nodes: Vec<Node>,
        src: Option<Loc>,
    },
    Decl {
        property: String,
        value: Option<String>,
        important: bool,
        src: Option<Loc>,
        id: u32,
    },
    Comment {
        value: String,
        src: Option<Loc>,
    },
    /// Nodes printed as they are, with what they were read under.
    Context {
        context: Ctx,
        nodes: Vec<Node>,
    },
    /// Nodes that go to the top level when printed (`@keyframes` and `@property` from inside a rule).
    AtRoot(Vec<Node>),
}

impl Node {
    pub fn children(&self) -> Option<&Vec<Node>> {
        match self {
            Node::Rule { nodes, .. }
            | Node::AtRule { nodes, .. }
            | Node::Context { nodes, .. }
            | Node::AtRoot(nodes) => Some(nodes),
            _ => None,
        }
    }
    pub fn children_mut(&mut self) -> Option<&mut Vec<Node>> {
        match self {
            Node::Rule { nodes, .. }
            | Node::AtRule { nodes, .. }
            | Node::Context { nodes, .. }
            | Node::AtRoot(nodes) => Some(nodes),
            _ => None,
        }
    }
    /// Returns the node without its children, for a walk's path.
    pub fn shallow(&self) -> Node {
        match self {
            Node::Rule { selector, src, .. } => Node::Rule {
                selector: selector.clone(),
                nodes: Vec::new(),
                src: src.clone(),
            },
            Node::AtRule {
                name, params, src, ..
            } => Node::AtRule {
                name: name.clone(),
                params: params.clone(),
                nodes: Vec::new(),
                src: src.clone(),
            },
            Node::Context { context, .. } => Node::Context {
                context: context.clone(),
                nodes: Vec::new(),
            },
            Node::AtRoot(_) => Node::AtRoot(Vec::new()),
            other => other.clone(),
        }
    }
    pub fn is_rule(&self) -> bool {
        matches!(self, Node::Rule { .. })
    }
    pub fn is_at_rule(&self) -> bool {
        matches!(self, Node::AtRule { .. })
    }
    pub fn is_at_rule_named(&self, n: &str) -> bool {
        matches!(self, Node::AtRule { name, .. } if name == n)
    }
    pub fn src(&self) -> Option<&Loc> {
        match self {
            Node::Rule { src, .. }
            | Node::AtRule { src, .. }
            | Node::Decl { src, .. }
            | Node::Comment { src, .. } => src.as_ref(),
            _ => None,
        }
    }
    pub fn set_src(&mut self, loc: Option<Loc>) {
        if let Node::Rule { src, .. }
        | Node::AtRule { src, .. }
        | Node::Decl { src, .. }
        | Node::Comment { src, .. } = self
        {
            *src = loc;
        }
    }
    pub fn with_src(mut self, loc: Option<Loc>) -> Node {
        self.set_src(loc);
        self
    }
}

pub fn comment(value: impl Into<String>) -> Node {
    Node::Comment {
        value: value.into(),
        src: None,
    }
}

/// Returns a declaration whose value may be missing (`undefined`).
pub fn decl_opt(property: impl Into<String>, value: Option<String>) -> Node {
    Node::Decl {
        property: property.into(),
        value,
        important: false,
        src: None,
        id: next_id(),
    }
}

pub fn rule(selector: impl Into<String>, nodes: Vec<Node>) -> Node {
    Node::Rule {
        selector: selector.into(),
        nodes,
        src: None,
    }
}

pub fn at_rule(name: impl Into<String>, params: impl Into<String>, nodes: Vec<Node>) -> Node {
    Node::AtRule {
        name: name.into(),
        params: params.into(),
        nodes,
        src: None,
    }
}

pub fn decl(property: impl Into<String>, value: impl Into<String>) -> Node {
    Node::Decl {
        property: property.into(),
        value: Some(value.into()),
        important: false,
        src: None,
        id: next_id(),
    }
}

/// Returns a rule, or an at-rule when the selector starts with `@`, as `rule()` of `ast.ts` does.
pub fn rule_or_at(selector: &str, nodes: Vec<Node>) -> Node {
    if selector.starts_with('@') {
        at_rule_of(selector, nodes)
    } else {
        rule(selector, nodes)
    }
}

/// What a walk callback asks for next.
pub enum Walk {
    Continue,
    Skip,
    Stop,
    Replace(Vec<Node>),
    ReplaceSkip(Vec<Node>),
    ReplaceStop(Vec<Node>),
}

/// Walks the tree like [`walk`], for a visitor that does not look at the nodes above: no path of copies is kept.
pub fn visit(ast: &mut Vec<Node>, f: &mut dyn FnMut(&mut Node) -> Walk) {
    visit_in(ast, f);
}

fn visit_in(nodes: &mut Vec<Node>, f: &mut dyn FnMut(&mut Node) -> Walk) -> bool {
    let mut i = 0;
    while i < nodes.len() {
        match f(&mut nodes[i]) {
            Walk::Continue => {
                if let Some(children) = nodes[i].children_mut().filter(|c| !c.is_empty())
                    && visit_in(children, f)
                {
                    return true;
                }
                i += 1;
            }
            Walk::Skip => i += 1,
            Walk::Stop => return true,
            Walk::Replace(with) => {
                nodes.splice(i..i + 1, with);
            }
            Walk::ReplaceSkip(with) => {
                let n = with.len();
                nodes.splice(i..i + 1, with);
                i += n;
            }
            Walk::ReplaceStop(with) => {
                nodes.splice(i..i + 1, with);
                return true;
            }
        }
    }
    false
}

/// Walks the tree as `walk` of `walk.ts` does, on entering only: the callback gets each node and its ancestors
/// (without their children).
pub fn walk(ast: &mut Vec<Node>, f: &mut dyn FnMut(&mut Node, &[Node]) -> Walk) {
    let mut path = Vec::new();
    walk_in(ast, &mut path, f);
}

fn walk_in(
    nodes: &mut Vec<Node>,
    path: &mut Vec<Node>,
    f: &mut dyn FnMut(&mut Node, &[Node]) -> Walk,
) -> bool {
    let mut i = 0;
    while i < nodes.len() {
        match f(&mut nodes[i], path) {
            Walk::Continue => {
                if nodes[i].children().is_some_and(|c| !c.is_empty()) {
                    path.push(nodes[i].shallow());
                    let stop = walk_in(nodes[i].children_mut().unwrap(), path, f);
                    path.pop();
                    if stop {
                        return true;
                    }
                }
                i += 1;
            }
            Walk::Skip => i += 1,
            Walk::Stop => return true,
            Walk::Replace(with) => {
                nodes.splice(i..i + 1, with);
            }
            Walk::ReplaceSkip(with) => {
                let n = with.len();
                nodes.splice(i..i + 1, with);
                i += n;
            }
            Walk::ReplaceStop(with) => {
                nodes.splice(i..i + 1, with);
                return true;
            }
        }
    }
    false
}

/// Returns what the context nodes in `path` say, the nearer over the farther, as `cssContext(ctx).context` does.
pub fn context_of(path: &[Node]) -> Ctx {
    let mut ctx = Ctx::default();
    for n in path {
        if let Node::Context { context, .. } = n {
            ctx.merge(context);
        }
    }
    ctx
}

/// Returns the nearest ancestor in `path` that is not a context node, as `cssContext(ctx).parent` does.
pub fn parent_of(path: &[Node]) -> Option<&Node> {
    path.iter()
        .rev()
        .find(|n| !matches!(n, Node::Context { .. }))
}

/// Parses a stylesheet as Tailwind does: whitespace collapsed outside custom properties (whose values are kept as
/// written), and comments dropped except `/*! … */` ones, which go first.
pub fn parse(input: &str) -> Result<Vec<Node>, String> {
    parse_with(input, None)
}

/// Like [`parse`], with each node knowing where it came from in `source` (whose text is `input`).
pub fn parse_with(input: &str, source: Option<Rc<Source>>) -> Result<Vec<Node>, String> {
    // A byte order mark is a space, as wide as the mark so that positions stay those of the text.
    let owned;
    let input = if let Some(rest) = input.strip_prefix('\u{feff}') {
        owned = format!("   {rest}");
        owned.as_str()
    } else {
        input
    };
    let b = input.as_bytes();
    let at = |i: usize| -> u8 { b.get(i).copied().unwrap_or(0) };
    let loc = |start: usize, end: usize| {
        source.as_ref().map(|s| Loc {
            source: s.clone(),
            start,
            end,
        })
    };

    let mut ast: Vec<Node> = Vec::new();
    let mut licenses: Vec<Node> = Vec::new();
    // The open blocks, innermost last.
    let mut stack: Vec<Node> = Vec::new();
    let mut buffer: Vec<u8> = Vec::new();
    let mut buffer_start = 0;
    let mut closing: Vec<u8> = Vec::new();

    fn push(stack: &mut [Node], ast: &mut Vec<Node>, node: Node) {
        match stack.last_mut() {
            Some(Node::Rule { nodes, .. }) | Some(Node::AtRule { nodes, .. }) => nodes.push(node),
            _ => ast.push(node),
        }
    }
    let text = |v: &[u8]| String::from_utf8_lossy(v).into_owned();

    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == b'\r' && at(i + 1) == b'\n' {
            i += 1;
            continue;
        }
        if c == b'\\' {
            if buffer.is_empty() {
                buffer_start = i;
            }
            buffer.extend_from_slice(&b[i..(i + 2).min(b.len())]);
            i += 2;
            continue;
        } else if c == b'/' && at(i + 1) == b'*' {
            let start = i;
            let mut j = i + 2;
            while j < b.len() {
                if b[j] == b'\\' {
                    j += 1;
                } else if b[j] == b'*' && at(j + 1) == b'/' {
                    i = j + 1;
                    break;
                }
                j += 1;
            }
            let comment = &b[start..(i + 1).min(b.len())];
            if comment.get(2) == Some(&b'!') && comment.len() >= 4 {
                licenses.push(Node::Comment {
                    value: text(&comment[2..comment.len() - 2]),
                    src: loc(start, i + 1),
                });
            }
        } else if c == b'\'' || c == b'"' {
            let end = string_end(b, i, c)?;
            buffer.extend_from_slice(&b[i..=end]);
            i = end;
        } else if (c == b' ' || c == b'\n' || c == b'\t')
            && (matches!(at(i + 1), b' ' | b'\n' | b'\t')
                || at(i + 1) == b'\r' && at(i + 2) == b'\n')
        {
            i += 1;
            continue;
        } else if c == b'\n' {
            if !buffer.is_empty() && !matches!(buffer.last(), Some(b' ' | b'\n' | b'\t')) {
                buffer.push(b' ');
            }
        } else if c == b'-' && at(i + 1) == b'-' && buffer.is_empty() {
            // A custom property: its value as written, up to its `;`.
            let mut brackets: Vec<u8> = Vec::new();
            let start = i;
            let mut colon: Option<usize> = None;
            let mut j = i + 2;
            while j < b.len() {
                let p = b[j];
                if p == b'\\' {
                    j += 1;
                } else if p == b'\'' || p == b'"' {
                    j = string_end(b, j, p)?;
                } else if p == b'/' && at(j + 1) == b'*' {
                    let mut k = j + 2;
                    while k < b.len() {
                        if b[k] == b'\\' {
                            k += 1;
                        } else if b[k] == b'*' && at(k + 1) == b'/' {
                            j = k + 1;
                            break;
                        }
                        k += 1;
                    }
                } else if colon.is_none() && p == b':' {
                    colon = Some(buffer.len() + j - start);
                } else if p == b';' && brackets.is_empty() {
                    buffer.extend_from_slice(&b[start..j]);
                    i = j;
                    break;
                } else if p == b'(' {
                    brackets.push(b')');
                } else if p == b'[' {
                    brackets.push(b']');
                } else if p == b'{' {
                    brackets.push(b'}');
                } else if (p == b'}' || j == b.len() - 1) && brackets.is_empty() {
                    i = j - 1;
                    buffer.extend_from_slice(&b[start..j]);
                    break;
                } else if (p == b')' || p == b']' || p == b'}') && brackets.last() == Some(&p) {
                    brackets.pop();
                }
                j += 1;
            }
            let declaration = declaration(&text(&buffer), colon)
                .ok_or("Invalid custom property, expected a value")?;
            push(&mut stack, &mut ast, declaration.with_src(loc(start, i)));
            buffer.clear();
        } else if c == b';' && buffer.first() == Some(&b'@') {
            push(
                &mut stack,
                &mut ast,
                at_rule_of(&text(&buffer), Vec::new()).with_src(loc(buffer_start, i)),
            );
            buffer.clear();
        } else if c == b';' && closing.last() != Some(&b')') {
            match declaration(&text(&buffer), None) {
                Some(d) => push(&mut stack, &mut ast, d.with_src(loc(buffer_start, i))),
                None if buffer.is_empty() => {}
                None => return Err(format!("Invalid declaration: `{}`", text(&buffer).trim())),
            }
            buffer.clear();
        } else if c == b'{' && closing.last() != Some(&b')') {
            closing.push(b'}');
            let head = text(&buffer).trim().to_string();
            stack.push(rule_or_at(&head, Vec::new()).with_src(loc(buffer_start, i)));
            buffer.clear();
        } else if c == b'}' && closing.last() != Some(&b')') {
            if closing.is_empty() {
                return Err("Missing opening {".into());
            }
            closing.pop();
            if !buffer.is_empty() {
                let t = text(&buffer);
                if buffer[0] == b'@' {
                    push(
                        &mut stack,
                        &mut ast,
                        at_rule_of(&t, Vec::new()).with_src(loc(buffer_start, i)),
                    );
                } else if !stack.is_empty() {
                    let d = declaration(&t, None)
                        .ok_or_else(|| format!("Invalid declaration: `{}`", t.trim()))?;
                    push(&mut stack, &mut ast, d.with_src(loc(buffer_start, i)));
                }
            }
            if let Some(done) = stack.pop() {
                push(&mut stack, &mut ast, done);
            }
            buffer.clear();
        } else if c == b'(' {
            closing.push(b')');
            buffer.push(b'(');
        } else if c == b')' {
            if closing.last() != Some(&b')') {
                return Err("Missing opening (".into());
            }
            closing.pop();
            buffer.push(b')');
        } else {
            if buffer.is_empty() && (c == b' ' || c == b'\n' || c == b'\t') {
                i += 1;
                continue;
            }
            if buffer.is_empty() {
                buffer_start = i;
            }
            buffer.push(c);
        }
        i += 1;
    }
    if buffer.first() == Some(&b'@') {
        ast.push(at_rule_of(&text(&buffer), Vec::new()).with_src(loc(buffer_start, b.len())));
    }
    if !closing.is_empty()
        && let Some(open) = stack.last()
    {
        return Err(match open {
            Node::Rule { selector, .. } => format!("Missing closing }} at {selector}"),
            Node::AtRule { name, params, .. } => {
                format!("Missing closing }} at {name} {params}")
            }
            _ => "Missing closing }".into(),
        });
    }
    licenses.extend(ast);
    Ok(licenses)
}

fn string_end(b: &[u8], start: usize, quote: u8) -> Result<usize, String> {
    let mut i = start + 1;
    while i < b.len() {
        let p = b[i];
        if p == b'\\' {
            i += 1;
        } else if p == quote {
            return Ok(i);
        } else if p == b';'
            && (b.get(i + 1) == Some(&b'\n')
                || (b.get(i + 1) == Some(&b'\r') && b.get(i + 2) == Some(&b'\n')))
        {
            return Err(format!(
                "Unterminated string: {}",
                String::from_utf8_lossy(&b[start..=i])
            ));
        } else if p == b'\n' || (p == b'\r' && b.get(i + 1) == Some(&b'\n')) {
            return Err(format!(
                "Unterminated string: {}",
                String::from_utf8_lossy(&b[start..i])
            ));
        }
        i += 1;
    }
    Ok(start)
}

/// Splits `@media (…)` into a name and its params; a name is at least `@page` long.
pub fn at_rule_of(buffer: &str, nodes: Vec<Node>) -> Node {
    let mut name = buffer;
    let mut params = "";
    for (i, c) in buffer.char_indices().skip(5) {
        if c == ' ' || c == '\t' || c == '(' {
            name = &buffer[..i];
            params = &buffer[i..];
            break;
        }
    }
    at_rule(name.trim(), params.trim(), nodes)
}

fn declaration(buffer: &str, colon: Option<usize>) -> Option<Node> {
    let colon = colon.or_else(|| buffer.find(':'))?;
    let important = buffer[colon + 1..]
        .find("!important")
        .map(|i| i + colon + 1);
    Some(Node::Decl {
        property: buffer[..colon].trim().to_string(),
        value: Some(
            buffer[colon + 1..important.unwrap_or(buffer.len())]
                .trim()
                .to_string(),
        ),
        important: important.is_some(),
        src: None,
        id: next_id(),
    })
}

/// Prints a tree as Tailwind does: two spaces a level, one declaration a line.
pub fn to_css(ast: &[Node]) -> String {
    let mut out = String::new();
    for node in ast {
        print(node, 0, &mut out, &mut None);
    }
    out
}

/// A printed node's place in the output (`dst`), in bytes, with where it came from (`src`). Declarations carry their
/// identity: Tailwind keeps only the last place of a declaration printed more than once.
pub struct Printed {
    pub src: Option<Loc>,
    pub start: usize,
    pub end: usize,
    pub id: Option<u32>,
}

/// Like [`to_css`], with each printed node's place, in the order printed.
pub fn to_css_tracked(ast: &[Node]) -> (String, Vec<Printed>) {
    let mut out = String::new();
    let mut places = Some(Vec::new());
    for node in ast {
        print(node, 0, &mut out, &mut places);
    }
    (out, places.unwrap())
}

fn print(node: &Node, depth: usize, out: &mut String, places: &mut Option<Vec<Printed>>) {
    let indent = "  ".repeat(depth);
    let mut place = |src: &Option<Loc>, start: usize, end: usize, id: Option<u32>| {
        if let Some(p) = places.as_mut() {
            p.push(Printed {
                src: src.clone(),
                start,
                end,
                id,
            });
        }
    };
    match node {
        Node::Decl {
            property,
            value,
            important,
            src,
            id,
        } => {
            let start = out.len() + indent.len();
            let value = value.as_deref().unwrap_or("undefined");
            let end = start + property.len() + 2 + value.len() + if *important { 11 } else { 0 };
            place(src, start, end, Some(*id));
            out.push_str(&format!(
                "{indent}{property}: {value}{};\n",
                if *important { " !important" } else { "" }
            ));
        }
        Node::Rule {
            selector,
            nodes,
            src,
        } => {
            let start = out.len() + indent.len();
            place(src, start, start + selector.len() + 1, None);
            out.push_str(&format!("{indent}{selector} {{\n"));
            for n in nodes {
                print(n, depth + 1, out, places);
            }
            out.push_str(&format!("{indent}}}\n"));
        }
        Node::AtRule {
            name,
            params,
            nodes,
            src,
        } => {
            let start = out.len() + indent.len();
            if nodes.is_empty() {
                place(src, start, start + name.len() + 1 + params.len(), None);
                out.push_str(&format!("{indent}{name} {params};\n"));
                return;
            }
            let end = start
                + name.len()
                + if params.is_empty() {
                    0
                } else {
                    1 + params.len()
                }
                + 1;
            place(src, start, end, None);
            out.push_str(&format!(
                "{indent}{name}{}{{\n",
                if params.is_empty() {
                    " ".to_string()
                } else {
                    format!(" {params} ")
                }
            ));
            for n in nodes {
                print(n, depth + 1, out, places);
            }
            out.push_str(&format!("{indent}}}\n"));
        }
        Node::Comment { value, src } => {
            let start = out.len() + indent.len();
            place(src, start, start + 2 + value.len() + 2, None);
            out.push_str(&format!("{indent}/*{value}*/\n"));
        }
        Node::Context { .. } | Node::AtRoot(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints_what_it_parses_as_tailwind_does() {
        let css = "/*! license */\n.a { color: red; /* gone */ &:hover { color: blue !important } }\n@media (width >= 40rem) {\n  .b {\n    --x: a,\n      b;\n  }\n}\n@layer theme, base;";
        assert_eq!(
            to_css(&parse(css).unwrap()),
            "/*! license */\n.a {\n  color: red;\n  &:hover {\n    color: blue !important;\n  }\n}\n@media (width >= 40rem) {\n  .b {\n    --x: a,\n      b;\n  }\n}\n@layer theme, base;\n"
        );
    }
}
