//! Pages written in Markdown: `routes/**/*.md`.
//!
//! ~~~text
//! ---
//! title: Sync
//! description: Shapes of collections kept current in the browser.
//! order: 3
//! ---
//!
//! # Sync
//!
//! A shape is a collection narrowed by a filter…
//!
//! ```ts title="app.ts"
//! const marks = sync.shape("grades");   // comments are dimmed
//! ```
//!
//! <sluurp-island src="chart-playground"></sluurp-island>
//! ~~~
//!
//! Nothing to declare: the file's place is its URL, as any route's is; its
//! frontmatter is its data — `title` and `description` for the document's
//! head, anything else for its layout — and its body is rendered on the
//! server, once per request, to HTML. Markdown's raw HTML is kept, since the
//! app's author wrote it, so an island is just its tag, hydrated in the browser
//! by the islands runtime as any island is.
//!
//! What a page needs around it — a docs sidebar, a footer — is the
//! `_layout.js` of its directory, which is handed every Markdown page beside
//! it (see `routes`): a new file appears in the sidebar by being written.

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd, html};
use serde_json::{Map, Value};

/// The frontmatter, as data, and the Markdown after it.
pub fn split(source: &str) -> (Value, &str) {
    let text = source.strip_prefix('\u{feff}').unwrap_or(source);
    let Some(rest) = text
        .strip_prefix("---")
        .filter(|r| r.starts_with('\n') || r.starts_with("\r\n"))
    else {
        return (Value::Object(Map::new()), text);
    };
    let Some(end) = rest.find("\n---") else {
        return (Value::Object(Map::new()), text);
    };
    let yaml = &rest[..end];
    let after = &rest[end + 4..];
    let body = after.split_once('\n').map(|(_, b)| b).unwrap_or("");
    // Not YAML (an unquoted "description: a: b" is enough): said, and read a line at a time instead, each key to the
    // first ": ", rather than as nothing — frontmatter that vanished put a page in no section, with no title.
    let data = match yaml_rust2::YamlLoader::load_from_str(yaml) {
        Ok(docs) => docs.into_iter().next().map(|doc| from_yaml(&doc)).filter(Value::is_object),
        Err(e) => {
            tracing::warn!("frontmatter is not YAML ({e}), read a line at a time; quote a value that holds \": \"");
            Some(by_line(yaml))
        }
    };
    (data.unwrap_or_else(|| Value::Object(Map::new())), body)
}

/// Frontmatter read a line at a time: `key: value` at the start of a line, the value read as YAML when it is a plain
/// one (a number, true, a quoted string) and kept as written otherwise.
fn by_line(yaml: &str) -> Value {
    let mut data = Map::new();
    for line in yaml.lines() {
        let Some((key, value)) = line.split_once(':') else { continue };
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            continue;
        }
        let value = value.trim();
        let read = yaml_rust2::YamlLoader::load_from_str(value).ok().and_then(|d| d.into_iter().next()).map(|d| from_yaml(&d));
        let value = match read {
            Some(v @ (Value::Number(_) | Value::Bool(_) | Value::Array(_))) => v,
            Some(Value::String(s)) if value.starts_with(['"', '\'']) => Value::String(s),
            _ => Value::String(value.to_string()),
        };
        data.insert(key.to_string(), value);
    }
    Value::Object(data)
}

fn from_yaml(y: &yaml_rust2::Yaml) -> Value {
    use yaml_rust2::Yaml;
    match y {
        Yaml::String(s) => Value::String(s.clone()),
        Yaml::Real(s) => s
            .parse::<f64>()
            .ok()
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
            .unwrap_or(Value::String(s.clone())),
        Yaml::Integer(n) => Value::from(*n),
        Yaml::Boolean(b) => Value::Bool(*b),
        Yaml::Array(items) => Value::Array(items.iter().map(from_yaml).collect()),
        Yaml::Hash(h) => Value::Object(
            h.iter()
                .filter_map(|(k, v)| {
                    Some((
                        k.as_str()
                            .map(str::to_string)
                            .or_else(|| k.as_i64().map(|n| n.to_string()))?,
                        from_yaml(v),
                    ))
                })
                .collect(),
        ),
        _ => Value::Null,
    }
}

/// An id for a heading, for `#links` to it: lowercase words joined by `-`.
fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A fenced block's info string: ```` ```tsx title="app.tsx" label="React" src="…" try ````.
#[derive(Default)]
struct Fence {
    lang: String,
    /// A file's name, shown above it; any other title is left unsaid.
    title: Option<String>,
    /// Shown above it whatever it says: "React", "What you write".
    label: Option<String>,
    /// The file it shows, filled from `include`.
    src: Option<String>,
    /// Run beside the code, editable: the app's `try` island (Code and Result).
    try_it: bool,
}

fn fence(info: &str) -> Fence {
    let lang = info.split_whitespace().next().unwrap_or("").to_string();
    let said = |key: &str| {
        info.find(&format!("{key}=")).map(|at| {
            let rest = &info[at + key.len() + 1..];
            match rest.chars().next() {
                Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or("").to_string(),
                _ => rest.split_whitespace().next().unwrap_or("").to_string(),
            }
        })
    };
    let try_it = info.split_whitespace().skip(1).any(|w| w == "try");
    Fence { lang, title: said("title"), label: said("label"), src: said("src"), try_it }
}

/// Whether inline code is code rather than a name: brackets, quotes, an arrow, an assignment, a call or a keyword.
fn reads_as_code(text: &str) -> bool {
    static CODE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"[(){}\[\]"'`]|=>|\s=\s|\b(import|export|const|let|await|async|new|return|from|function|typeof)\b"#).expect("a fixed pattern")
    });
    CODE.is_match(text)
}

/// A code block as the site shows one: highlighted (see `highlight`), with its label or file name above it; one marked
/// `try` inside the app's `try` island, which runs it, editable (shown as it is until the island comes).
fn code_block(f: &Fence, code: &str) -> String {
    let shown = shown_block(&f.lang, f.label.as_deref().or(f.title.as_deref()), f.label.is_some(), code);
    if !f.try_it {
        return shown;
    }
    let props = serde_json::json!({ "code": code.replace("\r\n", "\n").trim_end_matches('\n') });
    format!("<sluurp-island src=\"try\" client=\"visible\" class=\"try-it\" props=\"{}\">{shown}</sluurp-island>", escape(&props.to_string()))
}

fn shown_block(lang: &str, title: Option<&str>, labelled: bool, code: &str) -> String {
    let mut out = String::from("<figure class=\"code-block\">");
    // A terminal says so with its prompt, not a caption: `$` before each
    // command (`>` in PowerShell), not selectable, so a copy is the commands.
    let prompt = match title {
        Some("Terminal") => Some("$"),
        Some("PowerShell") => Some("&gt;"),
        _ => None,
    };
    // Captioned only by a file's name (`app.tsx`, `index.html`): a word such
    // as "Browser" or "HTTP" says what the code already shows.
    let a_file = |t: &&str| labelled || (t.contains('.') && !t.contains(' '));
    if let Some(title) = title.filter(|_| prompt.is_none()).filter(a_file) {
        out.push_str(&format!("<figcaption>{}</figcaption>", escape(title)));
    }
    let class = if lang.is_empty() {
        String::new()
    } else {
        format!(" class=\"language-{}\"", escape(lang))
    };
    let code = code.replace("\r\n", "\n");
    let code = code.trim_end_matches('\n');
    let mut html = crate::highlight::to_html(code, lang);
    if let Some(prompt) = prompt {
        // Line by line, the source beside its highlighting: a command gets
        // the prompt; a comment, a blank line, or a line going on from one
        // that ends in `\` or a backtick does not.
        let mut continued = false;
        html = code
            .lines()
            .zip(html.split('\n'))
            .map(|(source, shown)| {
                let text = source.trim();
                let command = !continued && !text.is_empty() && !text.starts_with('#');
                continued = text.ends_with('\\') || text.ends_with('`');
                if command {
                    format!("<span class=\"prompt\" aria-hidden=\"true\">{prompt} </span>{shown}")
                } else {
                    shown.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
    }
    out.push_str(&format!(
        "<pre class=\"code\"><code{class}>{html}</code></pre></figure>"
    ));
    out
}

/// Markdown to HTML: GitHub's tables, strikethrough and task lists, headings
/// with ids, code blocks with titles, and raw HTML kept.
/// The top-level blocks of Markdown (a paragraph, a heading, a list, a
/// fence…), as byte ranges into it, in order; raw HTML blocks left out.
/// `{{ … }}` in a page, computed from its frontmatter: `{{ score }}`,
/// `{{ round(score * 2, -2) }}`. Numbers, `+ - * / %`, brackets, the page's
/// values by name (`a.b` for one inside another), and `round(x, places)`,
/// `ceil`, `floor`, `min`, `max` and `abs`. A whole number is written with
/// thousands separators. Code, fenced or inline, is left as it is, and so is
/// an expression that can't be computed.
pub fn fill(markdown: &str, front: &Value) -> String {
    if !markdown.contains("{{") {
        return markdown.to_string();
    }
    let mut out = String::with_capacity(markdown.len());
    let mut fenced = false;
    for line in markdown.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            out.push_str(line);
            continue;
        }
        if fenced || !line.contains("{{") {
            out.push_str(line);
            continue;
        }
        // Outside inline code only: split at backticks, fill the even parts.
        for (i, part) in line.split('`').enumerate() {
            if i > 0 {
                out.push('`');
            }
            if i % 2 == 1 {
                out.push_str(part);
                continue;
            }
            let mut rest = part;
            while let Some(start) = rest.find("{{") {
                let Some(len) = rest[start + 2..].find("}}") else { break };
                let expr = &rest[start + 2..start + 2 + len];
                out.push_str(&rest[..start]);
                match calc::show(expr, front) {
                    Some(text) => out.push_str(&text),
                    None => out.push_str(&rest[start..start + 4 + len]),
                }
                rest = &rest[start + 4 + len..];
            }
            out.push_str(rest);
        }
    }
    out
}

mod calc {
    use serde_json::Value;

    enum V {
        N(f64),
        S(String),
    }

    struct P<'a> {
        s: &'a [u8],
        i: usize,
        front: &'a Value,
    }

    impl P<'_> {
        fn ws(&mut self) {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
        }
        fn eat(&mut self, c: u8) -> bool {
            self.ws();
            if self.s.get(self.i) == Some(&c) {
                self.i += 1;
                true
            } else {
                false
            }
        }
        fn sum(&mut self) -> Option<V> {
            let mut a = self.product()?;
            loop {
                if self.eat(b'+') {
                    a = match (a, self.product()?) {
                        (V::N(x), V::N(y)) => V::N(x + y),
                        (x, y) => V::S(format!("{}{}", text(&x), text(&y))),
                    };
                } else if self.eat(b'-') {
                    a = V::N(num(&a)? - num(&self.product()?)?);
                } else {
                    return Some(a);
                }
            }
        }
        fn product(&mut self) -> Option<V> {
            let mut a = self.unary()?;
            loop {
                if self.eat(b'*') {
                    a = V::N(num(&a)? * num(&self.unary()?)?);
                } else if self.eat(b'/') {
                    a = V::N(num(&a)? / num(&self.unary()?)?);
                } else if self.eat(b'%') {
                    a = V::N(num(&a)? % num(&self.unary()?)?);
                } else {
                    return Some(a);
                }
            }
        }
        fn unary(&mut self) -> Option<V> {
            if self.eat(b'-') {
                return Some(V::N(-num(&self.unary()?)?));
            }
            self.atom()
        }
        fn atom(&mut self) -> Option<V> {
            self.ws();
            if self.eat(b'(') {
                let v = self.sum()?;
                return self.eat(b')').then_some(v);
            }
            let start = self.i;
            let c = *self.s.get(self.i)?;
            if c.is_ascii_digit() || c == b'.' {
                while self.i < self.s.len() && (self.s[self.i].is_ascii_digit() || self.s[self.i] == b'.' || self.s[self.i] == b'_') {
                    self.i += 1;
                }
                let t: String = std::str::from_utf8(&self.s[start..self.i]).ok()?.replace('_', "");
                return t.parse().ok().map(V::N);
            }
            if c.is_ascii_alphabetic() || c == b'_' {
                while self.i < self.s.len() && (self.s[self.i].is_ascii_alphanumeric() || self.s[self.i] == b'_' || self.s[self.i] == b'.' || self.s[self.i] == b'-') {
                    self.i += 1;
                }
                let name = std::str::from_utf8(&self.s[start..self.i]).ok()?.to_string();
                if self.eat(b'(') {
                    let mut args = Vec::new();
                    if !self.eat(b')') {
                        loop {
                            args.push(num(&self.sum()?)?);
                            if self.eat(b')') {
                                break;
                            }
                            if !self.eat(b',') {
                                return None;
                            }
                        }
                    }
                    let first = *args.first()?;
                    return Some(V::N(match name.as_str() {
                        "round" => {
                            let places = args.get(1).copied().unwrap_or(0.0) as i32;
                            let k = 10f64.powi(places);
                            (first * k).round() / k
                        }
                        "ceil" => first.ceil(),
                        "floor" => first.floor(),
                        "abs" => first.abs(),
                        "min" => args.iter().copied().fold(f64::INFINITY, f64::min),
                        "max" => args.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                        _ => return None,
                    }));
                }
                let mut at = self.front;
                for key in name.split('.') {
                    at = at.get(key)?;
                }
                return match at {
                    Value::Number(n) => n.as_f64().map(V::N),
                    Value::String(s) => Some(s.parse::<f64>().map(V::N).unwrap_or_else(|_| V::S(s.clone()))),
                    Value::Bool(b) => Some(V::S(b.to_string())),
                    _ => None,
                };
            }
            None
        }
    }

    fn num(v: &V) -> Option<f64> {
        match v {
            V::N(n) => Some(*n),
            V::S(_) => None,
        }
    }

    fn text(v: &V) -> String {
        match v {
            V::S(s) => s.clone(),
            V::N(n) if n.fract() == 0.0 && n.abs() < 1e15 => {
                let digits = format!("{}", n.abs() as i64);
                let mut out = String::new();
                for (i, c) in digits.chars().enumerate() {
                    if i > 0 && (digits.len() - i) % 3 == 0 {
                        out.push(',');
                    }
                    out.push(c);
                }
                if *n < 0.0 { format!("-{out}") } else { out }
            }
            V::N(n) => {
                let t = format!("{n:.2}");
                t.trim_end_matches('0').trim_end_matches('.').to_string()
            }
        }
    }

    /// The expression's value, written for a reader; None when it can't be computed.
    pub fn show(expr: &str, front: &Value) -> Option<String> {
        let mut p = P { s: expr.as_bytes(), i: 0, front };
        let v = p.sum()?;
        p.ws();
        if p.i != p.s.len() {
            return None;
        }
        if let V::N(n) = v
            && !n.is_finite()
        {
            return None;
        }
        Some(text(&v))
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn works_out_what_a_page_says() {
            let front = serde_json::json!({ "score": 2048, "bench": { "ms": 1.25 }, "name": "Sluurp" });
            let show = |e| super::show(e, &front);
            assert_eq!(show(" score ").as_deref(), Some("2,048"));
            assert_eq!(show("round(score * 2, -2)").as_deref(), Some("4,100"));
            assert_eq!(show("score * 2").as_deref(), Some("4,096"));
            assert_eq!(show("bench.ms * 2").as_deref(), Some("2.5"));
            assert_eq!(show("ceil(score / 1000)").as_deref(), Some("3"));
            assert_eq!(show("max(1, score, 3)").as_deref(), Some("2,048"));
            assert_eq!(show("name + ' '").as_deref(), None);
            assert_eq!(show("name").as_deref(), Some("Sluurp"));
            assert_eq!(show("missing * 2"), None);
            assert_eq!(show("1 / 0"), None);
        }
    }
}

pub fn blocks(markdown: &str) -> Vec<(usize, usize)> {
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut html = false;
    for (event, range) in Parser::new_ext(markdown, options).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                if depth == 0 {
                    start = range.start;
                    html = matches!(tag, Tag::HtmlBlock);
                }
                depth += 1;
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                if depth == 0 && !html {
                    out.push((start, start + markdown[start..range.end].trim_end().len()));
                }
            }
            Event::Rule if depth == 0 => out.push((range.start, range.end)),
            _ => {}
        }
    }
    out
}

/// As `to_html_with`, each top-level block marked with where it is written:
/// `data-src="<file>@<offset>"`, the offset into the whole file (`base` is
/// where the Markdown starts in it). For the Design tools, while developing.
pub fn to_html_marked(markdown: &str, include: &dyn Fn(&str) -> Option<String>, file: &str, base: usize) -> String {
    let mut out = String::new();
    let mut at = 0;
    for (s, e) in blocks(markdown) {
        // What lies between blocks (raw HTML around them, say) as it is.
        if s > at {
            out.push_str(&to_html_with(&markdown[at..s], include));
        }
        let html = to_html_with(&markdown[s..e], include);
        let mark = format!(" data-src=\"{}@{}\"", file, base + s);
        match html.find('<').and_then(|i| html[i + 1..].find([' ', '>']).map(|j| i + 1 + j)) {
            Some(tag_end) if !html.starts_with("</") => {
                out.push_str(&html[..tag_end]);
                out.push_str(&mark);
                out.push_str(&html[tag_end..]);
            }
            _ => out.push_str(&html),
        }
        at = e;
    }
    if at < markdown.len() {
        out.push_str(&to_html_with(&markdown[at..], include));
    }
    out
}

/// The pictures a page shows from beside it (`![…](shot.png)`, not a web address nor a path out of its folder), with
/// their types: what a plugin's docs may inline as `data:` addresses.
pub fn local_pictures(markdown: &str) -> Vec<(String, &'static str)> {
    static PICTURE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"!\[[^\]]*\]\(([^)\s]+)").expect("regex"));
    PICTURE
        .captures_iter(markdown)
        .filter_map(|cap| {
            let rel = cap[1].to_string();
            if rel.contains("://") || rel.contains("..") || rel.starts_with('/') {
                return None;
            }
            let kind = match rel.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
                "png" => "image/png",
                "jpg" | "jpeg" => "image/jpeg",
                "webp" => "image/webp",
                "gif" => "image/gif",
                _ => return None,
            };
            Some((rel, kind))
        })
        .collect()
}

/// Markdown from somewhere not trusted (a plugin's docs, from any registry) as HTML that can carry nothing but
/// text: raw HTML is dropped to its words, links go to `http(s)` and `mailto:` only, and a picture is shown only when
/// `picture` gives it an address of its own (a `data:` URI of the file beside the page).
pub fn to_safe_html(markdown: &str, picture: &dyn Fn(&str) -> Option<String>) -> String {
    static TAGS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"<[^>]*>").expect("regex"));
    let safe_link = |url: &str| url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:") || url.starts_with('#');
    let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_SMART_PUNCTUATION;
    let mut skip_link = 0usize;
    let events = Parser::new_ext(markdown, options).filter_map(|event| match event {
        Event::Html(h) | Event::InlineHtml(h) => {
            let words = TAGS.replace_all(&h, "").to_string();
            (!words.trim().is_empty()).then(|| Event::Text(words.into()))
        }
        Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
            if safe_link(&dest_url) {
                Some(Event::Start(Tag::Link { link_type, dest_url, title, id }))
            } else {
                skip_link += 1;
                None
            }
        }
        Event::End(TagEnd::Link) if skip_link > 0 => {
            skip_link -= 1;
            None
        }
        Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
            let shown = if dest_url.starts_with("https://") { Some(dest_url.to_string()) } else { picture(&dest_url) };
            Some(Event::Start(Tag::Image { link_type, dest_url: shown.unwrap_or_default().into(), title, id }))
        }
        other => Some(other),
    });
    let mut out = String::new();
    html::push_html(&mut out, events);
    out
}

pub fn to_html(markdown: &str) -> String {
    to_html_with(markdown, &|_| None)
}

/// The same, a fence's `src="…"` filled from `include`: a file shown as it
/// is, so a listing on a page is always the code that runs.
pub fn to_html_with(markdown: &str, include: &dyn Fn(&str) -> Option<String>) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_SMART_PUNCTUATION
        // GitHub's alerts: `> [!TIP]`, `[!NOTE]`, `[!WARNING]`…, as `<blockquote class="markdown-alert-tip">`.
        | Options::ENABLE_GFM;
    let mut events: Vec<Event> = Vec::new();
    let mut code: Option<(Fence, String)> = None;
    let mut heading: Option<(HeadingLevel, Vec<Event>)> = None;
    for event in Parser::new_ext(markdown, options) {
        if let Some((_, text)) = code.as_mut() {
            match event {
                Event::Text(t) => text.push_str(&t),
                Event::End(TagEnd::CodeBlock) => {
                    let (f, text) = code.take().expect("inside a code block");
                    let text = match &f.src {
                        Some(src) => include(src).unwrap_or_else(|| format!("{src}: not found")),
                        None => text,
                    };
                    events.push(Event::Html(code_block(&f, &text).into()));
                }
                _ => {}
            }
            continue;
        }
        if let Some((level, inner)) = heading.as_mut() {
            if let Event::End(TagEnd::Heading(_)) = event {
                let text: String = inner
                    .iter()
                    .filter_map(|e| match e {
                        Event::Text(t) | Event::Code(t) => Some(t.to_string()),
                        _ => None,
                    })
                    .collect();
                let mut body = String::new();
                html::push_html(&mut body, inner.drain(..));
                let n = *level as usize;
                events.push(Event::Html(
                    format!("<h{n} id=\"{}\">{body}</h{n}>", slug(&text)).into(),
                ));
                heading = None;
            } else {
                inner.push(event);
            }
            continue;
        }
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                let f = match &kind {
                    CodeBlockKind::Fenced(info) => fence(info),
                    CodeBlockKind::Indented => Fence::default(),
                };
                code = Some((f, String::new()));
            }
            Event::Start(Tag::Heading { level, .. }) => heading = Some((level, Vec::new())),
            // A table scrolls sideways in its own box rather than
            // squeezing its columns (typeset.css's `.typeset-scroll`).
            Event::Start(Tag::Table(align)) => {
                events.push(Event::Html(r#"<div class="typeset-scroll">"#.into()));
                events.push(Event::Start(Tag::Table(align)));
            }
            Event::End(TagEnd::Table) => {
                events.push(Event::End(TagEnd::Table));
                events.push(Event::Html("</div>".into()));
            }
            // Inline code that reads as code (`useLive("todos")`, `{ keep: true }`) highlighted as the blocks are;
            // a name or a path (`schema.json`, `--public`) as it is.
            Event::Code(t) if reads_as_code(&t) => events.push(Event::InlineHtml(format!("<code>{}</code>", crate::highlight::to_html(&t, "ts")).into())),
            other => events.push(other),
        }
    }
    let mut out = String::new();
    html::push_html(&mut out, events.into_iter());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fence_may_show_a_file_as_it_is() {
        let md = "```ts title=\"a.ts\" src=\"../a.ts\"\n```\n";
        let file =
            |src: &str| (src == "../a.ts").then(|| "const a = 1;\r\nconst b = 2;\r\n".to_string());
        let html = to_html_with(md, &file);
        assert!(html.contains("<figcaption>a.ts</figcaption>"), "{html}");
        assert!(html.contains("<span class=\"k\">const</span> b"), "{html}");
        assert!(!html.contains('\r'), "{html}");
        assert!(to_html_with("```ts src=\"x\"\n```\n", &|_| None).contains("x: not found"));
    }

    #[test]
    fn a_fence_may_be_labelled() {
        let html = to_html_with("```tsx label=\"React\"\nconst a = 1;\n```\n", &|_| None);
        assert!(html.contains("<figcaption>React</figcaption>"), "a label shows whatever it says: {html}");
    }

    #[test]
    fn frontmatter_is_data_and_the_rest_is_markdown() {
        let (data, body) =
            split("---\ntitle: Sync\norder: 3\ntags: [a, b]\ndraft: false\n---\n\n# Sync\n");
        assert_eq!(data["title"], "Sync");
        assert_eq!(data["order"], 3);
        assert_eq!(data["tags"][1], "b");
        assert_eq!(data["draft"], false);
        assert_eq!(body.trim(), "# Sync");
        // Not YAML (a value holding ": "): read a line at a time, not dropped.
        let (data, _) = split("---\ntitle: Twist\ndescription: Pages run on it: React's API, and Solid's.\norder: 1.5\ntags: [a, b]\n---\n# Twist\n");
        assert_eq!(data["title"], "Twist");
        assert_eq!(data["description"], "Pages run on it: React's API, and Solid's.");
        assert_eq!(data["order"], 1.5);
        assert_eq!(data["tags"][0], "a");
        let (data, body) = split("# No frontmatter\n---\n");
        assert_eq!(data, serde_json::json!({}));
        assert!(body.starts_with("# No"));
    }

    #[test]
    fn markdown_becomes_the_sites_html() {
        let html = to_html(
            "# Hello, *world*\n\nA [link](/docs) and `code`.\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n```ts title=\"app.ts\"\nconst a = 1; // one\n# not a heading\n<b>\n```\n\n<sluurp-island src=\"counter\"></sluurp-island>\n",
        );
        assert!(
            html.contains("<h1 id=\"hello-world\">Hello, <em>world</em></h1>"),
            "{html}"
        );
        assert!(html.contains("<table>"), "{html}");
        assert!(html.contains("<figcaption>app.ts</figcaption>"), "{html}");
        // Highlighted: a keyword, a number, a comment.
        assert!(
            html.contains("<span class=\"k\">const</span> a = <span class=\"n\">1</span>; <span class=\"c\">// one</span>"),
            "{html}"
        );
        assert!(html.contains("# not a heading"), "{html}");
        assert!(html.contains("&lt;b&gt;"), "{html}");
        assert!(
            html.contains("<sluurp-island src=\"counter\"></sluurp-island>"),
            "{html}"
        );
    }
}
