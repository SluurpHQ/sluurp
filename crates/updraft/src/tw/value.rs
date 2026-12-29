//! Tailwind's value parser (`value-parser.ts`): words, functions and separators.

#[derive(Debug, Clone, PartialEq)]
pub enum V {
    Word(String),
    Func(String, Vec<V>),
    Sep(String),
}

impl V {
    pub fn value(&self) -> &str {
        match self {
            V::Word(v) | V::Func(v, _) | V::Sep(v) => v,
        }
    }
    pub fn is_word(&self, w: &str) -> bool {
        matches!(self, V::Word(v) if v == w)
    }
}

pub fn to_css(ast: &[V]) -> String {
    let mut css = String::new();
    for node in ast {
        match node {
            V::Word(v) | V::Sep(v) => css.push_str(v),
            V::Func(name, nodes) => {
                css.push_str(name);
                css.push('(');
                css.push_str(&to_css(nodes));
                css.push(')');
            }
        }
    }
    css
}

fn is_sep(c: u8) -> bool {
    matches!(c, b':' | b',' | b'=' | b'>' | b'<' | b'\n' | b' ' | b'\t')
}

pub fn parse(input: &str) -> Vec<V> {
    let input = input.replace("\r\n", "\n");
    let b = input.as_bytes();
    let mut ast: Vec<V> = Vec::new();
    // Open functions: their name and nodes so far.
    let mut stack: Vec<(String, Vec<V>)> = Vec::new();
    let mut buffer: Vec<u8> = Vec::new();
    let text = |v: &[u8]| String::from_utf8_lossy(v).into_owned();

    fn push(stack: &mut [(String, Vec<V>)], ast: &mut Vec<V>, node: V) {
        match stack.last_mut() {
            Some((_, nodes)) => nodes.push(node),
            None => ast.push(node),
        }
    }

    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b'\\' => {
                buffer.push(c);
                if let Some(n) = b.get(i + 1) {
                    buffer.push(*n);
                }
                i += 1;
            }
            b'/' => {
                if !buffer.is_empty() {
                    push(&mut stack, &mut ast, V::Word(text(&buffer)));
                    buffer.clear();
                }
                push(&mut stack, &mut ast, V::Word("/".into()));
            }
            _ if is_sep(c) => {
                if !buffer.is_empty() {
                    push(&mut stack, &mut ast, V::Word(text(&buffer)));
                    buffer.clear();
                }
                let start = i;
                let mut end = i + 1;
                while end < b.len() && is_sep(b[end]) {
                    end += 1;
                }
                i = end - 1;
                push(&mut stack, &mut ast, V::Sep(text(&b[start..end])));
            }
            b'\'' | b'"' => {
                let start = i;
                let mut j = i + 1;
                while j < b.len() {
                    if b[j] == b'\\' {
                        j += 1;
                    } else if b[j] == c {
                        i = j;
                        break;
                    }
                    j += 1;
                }
                buffer.extend_from_slice(&b[start..(i + 1).min(b.len())]);
            }
            b'(' => {
                stack.push((text(&buffer), Vec::new()));
                buffer.clear();
            }
            b')' => {
                if let Some((name, mut nodes)) = stack.pop() {
                    if !buffer.is_empty() {
                        nodes.push(V::Word(text(&buffer)));
                        buffer.clear();
                    }
                    push(&mut stack, &mut ast, V::Func(name, nodes));
                } else if !buffer.is_empty() {
                    // A stray `)`: what came before it is lost, as in Tailwind.
                    buffer.clear();
                }
            }
            _ => buffer.push(c),
        }
        i += 1;
    }
    // Functions left open still belong to the tree, as Tailwind attached them when they opened.
    while let Some((name, nodes)) = stack.pop() {
        push(&mut stack, &mut ast, V::Func(name, nodes));
    }
    if !buffer.is_empty() {
        ast.push(V::Word(text(&buffer)));
    }
    ast
}

pub enum Walk {
    Continue,
    Skip,
    Stop,
    Replace(Vec<V>),
    ReplaceSkip(Vec<V>),
    ReplaceStop(Vec<V>),
}

/// Walks a value's nodes, as `walk` does; the callback gets each node, its index and its siblings' count.
pub fn walk(ast: &mut Vec<V>, f: &mut dyn FnMut(&mut V) -> Walk) {
    walk_in(ast, f);
}

fn walk_in(nodes: &mut Vec<V>, f: &mut dyn FnMut(&mut V) -> Walk) -> bool {
    let mut i = 0;
    while i < nodes.len() {
        match f(&mut nodes[i]) {
            Walk::Continue => {
                if let V::Func(_, children) = &mut nodes[i]
                    && !children.is_empty()
                    && walk_in(children, f)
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
