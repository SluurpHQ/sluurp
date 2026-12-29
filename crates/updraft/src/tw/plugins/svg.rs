//! `mini-svg-data-uri` 1.4.4: an SVG as a short `data:` URI.

const SHORTER: &[(&str, &[&str])] = &[
    ("aqua", &["00ffff", "0ff"]),
    ("azure", &["f0ffff"]),
    ("beige", &["f5f5dc"]),
    ("bisque", &["ffe4c4"]),
    ("black", &["000000", "000"]),
    ("blue", &["0000ff", "00f"]),
    ("brown", &["a52a2a"]),
    ("coral", &["ff7f50"]),
    ("cornsilk", &["fff8dc"]),
    ("crimson", &["dc143c"]),
    ("cyan", &["00ffff", "0ff"]),
    ("darkblue", &["00008b"]),
    ("darkcyan", &["008b8b"]),
    ("darkgrey", &["a9a9a9"]),
    ("darkred", &["8b0000"]),
    ("deeppink", &["ff1493"]),
    ("dimgrey", &["696969"]),
    ("gold", &["ffd700"]),
    ("green", &["008000"]),
    ("grey", &["808080"]),
    ("honeydew", &["f0fff0"]),
    ("hotpink", &["ff69b4"]),
    ("indigo", &["4b0082"]),
    ("ivory", &["fffff0"]),
    ("khaki", &["f0e68c"]),
    ("lavender", &["e6e6fa"]),
    ("lime", &["00ff00", "0f0"]),
    ("linen", &["faf0e6"]),
    ("maroon", &["800000"]),
    ("moccasin", &["ffe4b5"]),
    ("navy", &["000080"]),
    ("oldlace", &["fdf5e6"]),
    ("olive", &["808000"]),
    ("orange", &["ffa500"]),
    ("orchid", &["da70d6"]),
    ("peru", &["cd853f"]),
    ("pink", &["ffc0cb"]),
    ("plum", &["dda0dd"]),
    ("purple", &["800080"]),
    ("red", &["ff0000", "f00"]),
    ("salmon", &["fa8072"]),
    ("seagreen", &["2e8b57"]),
    ("seashell", &["fff5ee"]),
    ("sienna", &["a0522d"]),
    ("silver", &["c0c0c0"]),
    ("skyblue", &["87ceeb"]),
    ("snow", &["fffafa"]),
    ("tan", &["d2b48c"]),
    ("teal", &["008080"]),
    ("thistle", &["d8bfd8"]),
    ("tomato", &["ff6347"]),
    ("violet", &["ee82ee"]),
    ("wheat", &["f5deb3"]),
    ("white", &["ffffff", "fff"]),
];

fn word(c: Option<&u8>) -> bool {
    c.is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

/// Replaces every hex colour matching `/#rrggbb(ff)?(?!\w)|#rgb(f)?(?!\w)/gi` with `name`.
fn replace_hex(s: &str, name: &str, hexes: &[&str]) -> String {
    let b = s.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    'outer: while i < b.len() {
        if b[i] == b'#' {
            for hex in hexes {
                let n = hex.len();
                let alpha = if n == 6 { "ff" } else { "f" };
                let at = |k: usize, t: &str| {
                    b.len() >= k + t.len() && b[k..k + t.len()].eq_ignore_ascii_case(t.as_bytes())
                };
                if !at(i + 1, hex) {
                    continue;
                }
                let end = i + 1 + n;
                for len in [end + alpha.len(), end] {
                    if (len == end || at(end, alpha)) && !word(b.get(len)) {
                        out.push_str(name);
                        i = len;
                        continue 'outer;
                    }
                }
            }
        }
        let c = s[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

fn encode_uri_component(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || "-_.!~*'()".contains(c) {
            out.push(c);
        } else {
            let mut buf = [0u8; 4];
            for byte in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    out
}

pub fn svg_to_data_uri(svg: &str) -> String {
    let svg = svg.strip_prefix('\u{feff}').unwrap_or(svg);
    let mut body = svg.split_whitespace().collect::<Vec<_>>().join(" ");
    for (name, hexes) in SHORTER {
        body = replace_hex(&body, name, hexes);
    }
    let body = body.replace('"', "'");
    let encoded = encode_uri_component(&body);
    // `%XX` pairs: a few kept as the character, the rest in lower case.
    let mut out = String::new();
    let mut rest = encoded.as_str();
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let pair = &rest[i..i + 3];
        out.push_str(match pair {
            "%20" => " ",
            "%3D" => "=",
            "%3A" => ":",
            "%2F" => "/",
            _ => "",
        });
        if !matches!(pair, "%20" | "%3D" | "%3A" | "%2F") {
            out.push_str(&pair.to_lowercase());
        }
        rest = &rest[i + 3..];
    }
    out.push_str(rest);
    format!("data:image/svg+xml,{out}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_like_mini_svg_data_uri() {
        assert_eq!(
            svg_to_data_uri(r##"<svg fill="#FFFFFF" stroke="#000"><circle r="3"/></svg>"##),
            "data:image/svg+xml,%3csvg fill='white' stroke='black'%3e%3ccircle r='3'/%3e%3c/svg%3e"
        );
        assert_eq!(
            svg_to_data_uri("<p a=\"#fffa\">"),
            "data:image/svg+xml,%3cp a='%23fffa'%3e"
        );
    }
}
