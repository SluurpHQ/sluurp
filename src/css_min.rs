//! Stylesheets sent without their comments and runs of whitespace, in a
//! release build: `tw.css` and `theme.css` carry long prose that explains
//! them to whoever reads the source, and nobody reads it over the network.
//!
//! Deliberately conservative: comments go, whitespace collapses to one space
//! and goes entirely beside `{ } ; ,` and after `:` in a declaration. Strings
//! and `url(…)` are left exactly as written. Nothing is reordered or merged.

use axum::body::Body;
use axum::http::{Request, header};
use axum::middleware::Next;
use axum::response::Response;

/// The stylesheet, minus what only a reader needs.
pub fn minify(css: &str) -> String {
    let bytes = css.as_bytes();
    let mut out = String::with_capacity(css.len());
    let mut i = 0;
    let mut space = false;
    // Inside braces with a property name before a `:`: a declaration, where a
    // space after the colon can go (not in a selector's `a :hover`).
    let mut depth = 0usize;
    let push_space = |out: &mut String, space: &mut bool| {
        if *space {
            if let Some(last) = out.chars().last()
                && !matches!(last, '{' | '}' | ';' | ',' | '(' | '>')
            {
                out.push(' ');
            }
            *space = false;
        }
    };
    while i < bytes.len() {
        let c = bytes[i];
        match c {
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let end = css[i + 2..]
                    .find("*/")
                    .map(|e| i + 2 + e + 2)
                    .unwrap_or(bytes.len());
                i = end;
                space = true;
                continue;
            }
            b'"' | b'\'' => {
                push_space(&mut out, &mut space);
                let quote = c;
                let start = i;
                i += 1;
                while i < bytes.len() && bytes[i] != quote {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i = (i + 1).min(bytes.len());
                out.push_str(&css[start..i]);
                continue;
            }
            b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' => {
                space = !out.is_empty();
            }
            b'{' | b'}' | b';' | b',' => {
                space = false;
                if c == b'{' {
                    depth += 1;
                }
                if c == b'}' {
                    depth = depth.saturating_sub(1);
                    if out.ends_with(';') {
                        out.pop();
                    }
                }
                out.push(c as char);
            }
            b':' if depth > 0 => {
                push_space(&mut out, &mut space);
                out.push(':');
                // Skip the spaces after a declaration's colon.
                while i + 1 < bytes.len() && matches!(bytes[i + 1], b' ' | b'\t') {
                    i += 1;
                }
            }
            _ => {
                push_space(&mut out, &mut space);
                // A multi-byte character, whole.
                let len = utf8_len(c);
                out.push_str(&css[i..(i + len).min(css.len())]);
                i += len;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn utf8_len(first: u8) -> usize {
    match first {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        _ => 4,
    }
}

/// A `text/css` response minified, in a build that minifies.
pub async fn layer(request: Request<Body>, next: Next) -> Response {
    let response = next.run(request).await;
    if !crate::transpile::minifying() {
        return response;
    }
    let is_css = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|t| t.starts_with("text/css"));
    if !is_css || response.headers().contains_key(header::CONTENT_ENCODING) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, usize::MAX).await else {
        return Response::from_parts(parts, Body::empty());
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Response::from_parts(parts, Body::from(bytes));
    };
    let small = minify(text);
    parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(parts, Body::from(small))
}

#[cfg(test)]
mod tests {
    use super::minify;

    #[test]
    fn comments_and_whitespace_go_meaning_stays() {
        let css = "/* a long note\n about it */\n*, ::before {\n  box-sizing: border-box;\n  border: 0 solid var(--border);\n}\na :hover > b { content: \"  keep  /* this */ \"; }\n@media (min-width: 40rem) {\n  .x { color: red }\n}\n";
        let out = minify(css);
        assert_eq!(
            out,
            "*,::before{box-sizing:border-box;border:0 solid var(--border)}a :hover >b{content:\"  keep  /* this */ \"}@media (min-width: 40rem){.x{color:red}}"
        );
    }

    #[test]
    fn unicode_and_urls_are_left_whole() {
        let css = ".a::after { content: \"→ é\"; background: url(data:image/svg+xml;utf8,<svg/>) }";
        let out = minify(css);
        assert!(out.contains("\"→ é\""), "{out}");
        assert!(out.contains("url(data:image/svg+xml;utf8,<svg/>)"), "{out}");
    }
}
