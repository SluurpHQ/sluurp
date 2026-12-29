//! Tailwind's selector parser (`selector-parser.ts`) and attribute selector check (`attribute-selector-parser.ts`).

#[derive(Debug, Clone, PartialEq)]
pub enum S {
    List(Vec<S>),
    Combinator(String),
    Complex(Vec<S>),
    Compound(Vec<S>),
    Selector(String),
    Func(String, Vec<S>),
    Value(String),
}

impl S {
    fn first_byte(&self) -> Option<u8> {
        match self {
            S::Selector(v) => v.as_bytes().first().copied(),
            _ => None,
        }
    }
}

pub fn is_universal(node: &S) -> bool {
    node.first_byte() == Some(b'*')
}

pub fn is_type_selector(node: &S) -> bool {
    match node {
        S::Selector(_) => !matches!(
            node.first_byte(),
            Some(b'*' | b'&' | b'.' | b'#' | b':' | b'[')
        ),
        _ => false,
    }
}

pub fn to_css(ast: &[S]) -> String {
    let mut css = String::new();
    for node in ast {
        match node {
            S::Selector(v) | S::Value(v) => css.push_str(v),
            S::Combinator(v) => {
                if v == " " {
                    css.push(' ');
                } else {
                    css.push(' ');
                    css.push_str(v);
                    css.push(' ');
                }
            }
            S::Func(name, nodes) => {
                css.push_str(name);
                css.push('(');
                css.push_str(&to_css(nodes));
                css.push(')');
            }
            S::Complex(nodes) | S::Compound(nodes) => css.push_str(&to_css(nodes)),
            S::List(nodes) => css.push_str(
                &nodes
                    .iter()
                    .map(|n| to_css(std::slice::from_ref(n)))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        }
    }
    css
}

/// One level of the parse: the nodes so far, a list being built, and whether a combinator was seen.
#[derive(Default)]
struct Level {
    target: Vec<S>,
    list: Option<Vec<S>>,
    combinator: bool,
}

impl Level {
    fn current(&mut self) -> S {
        let nodes = std::mem::take(&mut self.target);
        Self::wrap(nodes, self.combinator)
    }
    fn wrap(mut nodes: Vec<S>, combinator: bool) -> S {
        if nodes.len() == 1 {
            nodes.pop().unwrap()
        } else if combinator {
            S::Complex(nodes)
        } else {
            S::Compound(nodes)
        }
    }
    fn append(&mut self, node: S) {
        match self.target.last_mut() {
            Some(S::Compound(nodes)) => nodes.push(node),
            Some(existing) if !matches!(existing, S::List(_) | S::Combinator(_)) => {
                let prev = std::mem::replace(existing, S::Value(String::new()));
                *existing = S::Compound(vec![prev, node]);
            }
            _ => self.target.push(node),
        }
    }
    /// Returns what the level is once closed (by `)` or the end).
    fn finish(mut self) -> Vec<S> {
        if let Some(mut list) = self.list.take() {
            let last = self.current();
            list.push(last);
            vec![S::List(list)]
        } else if self.combinator {
            let nodes = std::mem::take(&mut self.target);
            vec![S::Complex(nodes)]
        } else {
            self.target
        }
    }
}

pub fn parse(input: &str) -> Vec<S> {
    let input = input.replace("\r\n", "\n");
    let b = input.as_bytes();
    let text = |s: usize, e: usize| String::from_utf8_lossy(&b[s..e]).into_owned();
    let mut level = Level::default();
    // Functions open, innermost last: their name and the level outside them.
    let mut stack: Vec<(String, Level)> = Vec::new();
    let mut buffer = String::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b',' => {
                if !buffer.is_empty() {
                    level.append(S::Selector(std::mem::take(&mut buffer)));
                }
                while i + 1 < b.len() && matches!(b[i + 1], b'\n' | b' ' | b'\t') {
                    i += 1;
                }
                let item = level.current();
                match &mut level.list {
                    Some(list) => list.push(item),
                    None => level.list = Some(vec![item]),
                }
                level.combinator = false;
            }
            b'>' | b'\n' | b' ' | b'+' | b'\t' | b'~' => {
                if !buffer.is_empty() {
                    level.append(S::Selector(std::mem::take(&mut buffer)));
                }
                let start = i;
                let mut end = i + 1;
                while end < b.len() && matches!(b[end], b'>' | b'\n' | b' ' | b'+' | b'\t' | b'~') {
                    end += 1;
                }
                i = end - 1;
                let value = text(start, end).trim().to_string();
                if value.is_empty() && (level.target.is_empty() || end >= b.len() || b[end] == b',')
                {
                    i += 1;
                    continue;
                }
                level.target.push(S::Combinator(if value.is_empty() {
                    " ".into()
                } else {
                    value
                }));
                level.combinator = true;
            }
            b'(' => {
                let name = std::mem::take(&mut buffer);
                if name != ":not" && name != ":where" && name != ":has" && name != ":is" {
                    let start = i + 1;
                    let mut nesting = 0;
                    let mut j = i + 1;
                    while j < b.len() {
                        if b[j] == b'(' {
                            nesting += 1;
                            j += 1;
                            continue;
                        }
                        if b[j] == b')' {
                            if nesting == 0 {
                                i = j;
                                break;
                            }
                            nesting -= 1;
                        }
                        j += 1;
                    }
                    let end = i;
                    let contents = text(start, end.max(start));
                    let mut nodes = Vec::new();
                    if (name == ":nth-child" || name == ":nth-last-child")
                        && let Some(idx) = contents.find("of ")
                    {
                        nodes.push(S::Value(contents[..idx + 3].to_string()));
                        nodes.extend(parse(&contents[idx + 3..]));
                        level.append(S::Func(name, nodes));
                        i = end + 1;
                        continue;
                    }
                    nodes.push(S::Value(contents));
                    level.append(S::Func(name, nodes));
                    i = end + 1;
                    continue;
                }
                stack.push((name, std::mem::take(&mut level)));
            }
            b')' => {
                if !buffer.is_empty() {
                    level.append(S::Selector(std::mem::take(&mut buffer)));
                }
                let inner = std::mem::take(&mut level).finish();
                match stack.pop() {
                    Some((name, outer)) => {
                        level = outer;
                        level.append(S::Func(name, inner));
                    }
                    None => {
                        // A `)` with nothing open: the level starts over from the top, as Tailwind's does.
                        level = Level {
                            target: inner,
                            ..Default::default()
                        };
                    }
                }
            }
            b'.' | b':' | b'#' => {
                if c == b':' && buffer == ":" {
                    buffer.push(':');
                } else {
                    if !buffer.is_empty() {
                        level.append(S::Selector(std::mem::take(&mut buffer)));
                    }
                    buffer = (c as char).to_string();
                }
            }
            b'[' => {
                if !buffer.is_empty() {
                    level.append(S::Selector(std::mem::take(&mut buffer)));
                }
                let start = i;
                let mut nesting = 0;
                let mut j = i + 1;
                while j < b.len() {
                    if b[j] == b'[' {
                        nesting += 1;
                        j += 1;
                        continue;
                    }
                    if b[j] == b']' {
                        if nesting == 0 {
                            i = j;
                            break;
                        }
                        nesting -= 1;
                    }
                    j += 1;
                }
                level.append(S::Selector(text(start, (i + 1).min(b.len()))));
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
                buffer.push_str(&text(start, (i + 1).min(b.len())));
            }
            b'&' | b'*' => {
                if !buffer.is_empty() {
                    level.append(S::Selector(std::mem::take(&mut buffer)));
                }
                level.append(S::Selector((c as char).to_string()));
            }
            b'\\' => {
                buffer.push_str(&text(i, (i + 2).min(b.len())));
                i += 1;
            }
            _ => {
                // A whole character, however many bytes.
                let ch = input[i..].chars().next().unwrap();
                buffer.push(ch);
                i += ch.len_utf8() - 1;
            }
        }
        i += 1;
    }
    if !buffer.is_empty() {
        level.append(S::Selector(buffer));
    }
    // Functions left open keep what they had.
    let mut nodes = level.finish();
    while let Some((name, mut outer)) = stack.pop() {
        outer.append(S::Func(name, nodes));
        nodes = outer.target;
    }
    nodes
}

/// Returns whether `[…]` is an attribute selector Tailwind accepts.
pub fn is_attribute_selector(input: &str) -> bool {
    let b = input.as_bytes();
    if b.first() != Some(&b'[') || b.last() != Some(&b']') {
        return false;
    }
    let ws = |c: Option<&u8>| matches!(c, Some(b' ' | b'\t' | b'\n' | b'\r'));
    let end = b.len() - 1;
    let mut i = 1;
    while ws(b.get(i)) {
        i += 1;
    }
    let start = i;
    while i < end {
        let c = b[i];
        if c == b'\\' {
            i += 2;
            continue;
        }
        if c.is_ascii_alphanumeric() || c == b'-' || c == b'_' || c >= 128 {
            i += 1;
            continue;
        }
        break;
    }
    if start == i {
        return false;
    }
    while ws(b.get(i)) {
        i += 1;
    }
    if i == end {
        return true;
    }
    let c = b.get(i).copied().unwrap_or(0);
    if c == b'=' {
        i += 1;
    } else if matches!(c, b'~' | b'|' | b'^' | b'$' | b'*') && b.get(i + 1) == Some(&b'=') {
        i += 2;
    } else {
        return false;
    }
    while ws(b.get(i)) {
        i += 1;
    }
    if i == end {
        return false;
    }
    let c = b.get(i).copied().unwrap_or(0);
    if c == b'\'' || c == b'"' {
        i += 1;
        let mut j = i;
        while j < end {
            if b[j] == c {
                i = j + 1;
            } else if b[j] == b'\\' {
                j += 1;
            }
            j += 1;
        }
    } else {
        while i < end && !ws(b.get(i)) {
            i += 1;
        }
    }
    while ws(b.get(i)) {
        i += 1;
    }
    if i == end {
        return true;
    }
    match b.get(i) {
        Some(b'i' | b'I' | b's' | b'S') => i += 1,
        _ => return false,
    }
    while ws(b.get(i)) {
        i += 1;
    }
    i == end
}
