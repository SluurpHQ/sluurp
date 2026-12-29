//! Source maps as Tailwind makes them: `createSourceMap` (source-maps/source-map.ts) over the printed tree, written
//! out as source-map-js's `SourceMapGenerator` writes them (`serializeSourceMap` of @tailwindcss/node).

use std::collections::HashMap;
use std::rc::Rc;

use crate::css::{Printed, Source};

/// Line starts of a text, to turn a byte offset into a line and a column in UTF-16 units (JavaScript's).
struct LineTable {
    starts: Vec<usize>,
}

impl LineTable {
    fn new(text: &str) -> Self {
        let mut starts = vec![0];
        for (i, b) in text.bytes().enumerate() {
            if b == b'\n' {
                starts.push(i + 1);
            }
        }
        LineTable { starts }
    }

    /// Returns the 1-based line and 0-based column of `offset` in `text`.
    fn find(&self, text: &str, offset: usize) -> (u32, u32) {
        let line = match self.starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        let start = self.starts[line];
        let end = offset.min(text.len());
        let column = if end > start {
            text.get(start..end)
                .map(|s| s.encode_utf16().count())
                .unwrap_or(end - start)
        } else {
            0
        };
        (line as u32 + 1, column as u32)
    }
}

struct Mapping {
    generated: (u32, u32),
    original: (u32, u32),
    source: Rc<Source>,
}

/// Returns the source map of a printed tree, as JSON.
pub fn source_map(printed: &[Printed], output: &str) -> String {
    // A declaration printed more than once has the place it was printed last.
    let mut last: HashMap<u32, (usize, usize)> = HashMap::new();
    for p in printed {
        if let Some(id) = p.id {
            last.insert(id, (p.start, p.end));
        }
    }
    let generated = LineTable::new(output);
    let mut tables: Vec<(Rc<Source>, LineTable)> = Vec::new();
    let mut mappings: Vec<Mapping> = Vec::new();
    for p in printed {
        let Some(src) = &p.src else { continue };
        if src.source.code.is_empty() {
            continue;
        }
        let (dst_start, dst_end) = match p.id {
            Some(id) => last[&id],
            None => (p.start, p.end),
        };
        let index = match tables.iter().position(|(s, _)| Rc::ptr_eq(s, &src.source)) {
            Some(i) => i,
            None => {
                tables.push((src.source.clone(), LineTable::new(&src.source.code)));
                tables.len() - 1
            }
        };
        let original = &tables[index].1;
        let code = &src.source.code;
        let slice = code.get(src.start..src.end.min(code.len())).unwrap_or("");
        let mut offset = 0;
        for line in slice.split('\n') {
            if !line.trim().is_empty() {
                mappings.push(Mapping {
                    generated: generated.find(output, dst_start),
                    original: original.find(code, src.start + offset),
                    source: src.source.clone(),
                });
            }
            offset += line.len() + 1;
        }
        mappings.push(Mapping {
            generated: generated.find(output, dst_end),
            original: original.find(code, src.end),
            source: src.source.clone(),
        });
    }
    mappings.sort_by(|a, b| {
        a.generated
            .cmp(&b.generated)
            .then(a.original.cmp(&b.original))
    });
    serialize(&mappings)
}

fn url(source: &Source) -> String {
    source.file.clone().unwrap_or_else(|| "<unknown 1>".into())
}

/// Serializes mappings as source-map-js's generator does: sources in the order first used, VLQ mappings without
/// repeats, and the sources' text.
fn serialize(mappings: &[Mapping]) -> String {
    let mut sources: Vec<String> = Vec::new();
    let mut contents: HashMap<String, String> = HashMap::new();
    for m in mappings {
        let u = url(&m.source);
        if !sources.contains(&u) {
            sources.push(u.clone());
        }
        contents.insert(u, m.source.code.clone());
    }
    let mut out = String::new();
    let (
        mut prev_gen_col,
        mut prev_gen_line,
        mut prev_orig_col,
        mut prev_orig_line,
        mut prev_source,
    ) = (0i64, 1i64, 0i64, 0i64, 0i64);
    for (i, m) in mappings.iter().enumerate() {
        let (line, col) = (m.generated.0 as i64, m.generated.1 as i64);
        if line != prev_gen_line {
            prev_gen_col = 0;
            for _ in 0..(line - prev_gen_line) {
                out.push(';');
            }
            prev_gen_line = line;
        } else if i > 0 {
            let p = &mappings[i - 1];
            if p.generated == m.generated
                && url(&p.source) == url(&m.source)
                && p.original == m.original
            {
                continue;
            }
            out.push(',');
        }
        vlq(&mut out, col - prev_gen_col);
        prev_gen_col = col;
        let source = sources.iter().position(|s| *s == url(&m.source)).unwrap() as i64;
        vlq(&mut out, source - prev_source);
        prev_source = source;
        vlq(&mut out, m.original.0 as i64 - 1 - prev_orig_line);
        prev_orig_line = m.original.0 as i64 - 1;
        vlq(&mut out, m.original.1 as i64 - prev_orig_col);
        prev_orig_col = m.original.1 as i64;
    }
    let mut json = String::from("{\"version\":3,\"sources\":[");
    json.push_str(
        &sources
            .iter()
            .map(|s| json_string(s))
            .collect::<Vec<_>>()
            .join(","),
    );
    json.push_str("],\"names\":[],\"mappings\":");
    json.push_str(&json_string(&out));
    if !sources.is_empty() {
        json.push_str(",\"sourcesContent\":[");
        json.push_str(
            &sources
                .iter()
                .map(|s| json_string(&contents[s]))
                .collect::<Vec<_>>()
                .join(","),
        );
        json.push(']');
    }
    json.push('}');
    json
}

fn vlq(out: &mut String, value: i64) {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut v: u64 = if value < 0 {
        ((-value as u64) << 1) | 1
    } else {
        (value as u64) << 1
    };
    loop {
        let mut digit = (v & 31) as u8;
        v >>= 5;
        if v > 0 {
            digit |= 32;
        }
        out.push(CHARS[digit as usize] as char);
        if v == 0 {
            break;
        }
    }
}

// ------------------------------------------------------------------ `@media not (` after Lightning CSS

/// Rewrites `@media not (` as `@media not all and (`, as @tailwindcss/node does after Lightning CSS (with
/// magic-string), and remaps `map`, Lightning CSS's map of `code`, through magic-string's (`hires: 'boundary'`) with
/// @jridgewell/remapping.
pub fn replace_media_not(code: &str, map: &str) -> (String, String) {
    const FROM: &str = "@media not (";
    const TO: &str = "@media not all and (";
    let replaced = code.replace(FROM, TO);
    if replaced == code {
        return (replaced, map.to_string());
    }
    let units: Vec<u16> = code.encode_utf16().collect();
    let from: Vec<u16> = FROM.encode_utf16().collect();
    let to_len = TO.encode_utf16().count();

    // The chunks: unedited stretches and the replaced ones, as [start, end) in UTF-16 units.
    let mut edits: Vec<usize> = Vec::new();
    let mut i = 0;
    while i + from.len() <= units.len() {
        if units[i..i + from.len()] == from[..] {
            edits.push(i);
            i += from.len();
        } else {
            i += 1;
        }
    }
    // magic-string's mappings: [generated column, source, line, column] per line.
    let mut raw: Vec<Vec<[i64; 4]>> = vec![Vec::new()];
    let (mut gen_line, mut gen_col) = (0usize, 0i64);
    let locate = |offset: usize| -> (i64, i64) {
        let mut line = 0;
        let mut start = 0;
        for (k, u) in units[..offset].iter().enumerate() {
            if *u == b'\n' as u16 {
                line += 1;
                start = k + 1;
            }
        }
        (line, (offset - start) as i64)
    };
    let word = |u: u16| u < 128 && ((u as u8).is_ascii_alphanumeric() || u == b'_' as u16);
    let unedited = |start: usize,
                    end: usize,
                    raw: &mut Vec<Vec<[i64; 4]>>,
                    gen_line: &mut usize,
                    gen_col: &mut i64| {
        let (mut line, mut col) = locate(start);
        let mut in_boundary = false;
        for &u in &units[start..end] {
            if u == b'\n' as u16 {
                line += 1;
                col = 0;
                *gen_line += 1;
                raw.push(Vec::new());
                *gen_col = 0;
                in_boundary = false;
                continue;
            }
            let segment = [*gen_col, 0, line, col];
            if word(u) {
                if !in_boundary {
                    raw[*gen_line].push(segment);
                    in_boundary = true;
                }
            } else {
                raw[*gen_line].push(segment);
                in_boundary = false;
            }
            col += 1;
            *gen_col += 1;
        }
    };
    let mut at = 0;
    for &start in &edits {
        if start > at {
            unedited(at, start, &mut raw, &mut gen_line, &mut gen_col);
        }
        let (line, col) = locate(start);
        raw[gen_line].push([gen_col, 0, line, col]);
        gen_col += to_len as i64;
        at = start + from.len();
    }
    if at < units.len() {
        unedited(at, units.len(), &mut raw, &mut gen_line, &mut gen_col);
    }

    // Lightning CSS's map, decoded.
    let parsed: serde_json::Value = serde_json::from_str(map).unwrap_or_default();
    let strings = |key: &str| -> Vec<Option<String>> {
        parsed[key]
            .as_array()
            .map(|a| a.iter().map(|v| v.as_str().map(str::to_string)).collect())
            .unwrap_or_default()
    };
    let root = parsed["sourceRoot"]
        .as_str()
        .filter(|r| !r.is_empty())
        .map(|r| format!("{r}/"))
        .unwrap_or_default();
    let sources: Vec<String> = strings("sources")
        .into_iter()
        .map(|s| format!("{root}{}", s.unwrap_or_default()))
        .collect();
    let contents = strings("sourcesContent");
    let ignored: Vec<i64> = parsed["ignoreList"]
        .as_array()
        .or(parsed["x_google_ignoreList"].as_array())
        .map(|a| a.iter().filter_map(|v| v.as_i64()).collect())
        .unwrap_or_default();
    let decoded = decode(parsed["mappings"].as_str().unwrap_or(""));

    // Each magic-string segment traced through Lightning CSS's map, kept unless it repeats the one before.
    let mut out_sources: Vec<String> = Vec::new();
    let mut out_contents: Vec<Option<String>> = Vec::new();
    let mut out_ignore: Vec<usize> = Vec::new();
    let mut lines: Vec<Vec<Vec<i64>>> = Vec::new();
    for (line_index, segments) in raw.iter().enumerate() {
        for seg in segments {
            let (line, column) = (seg[2] as usize, seg[3]);
            let Some(found) = decoded.get(line).and_then(|segs| trace(segs, column)) else {
                continue;
            };
            while lines.len() <= line_index {
                lines.push(Vec::new());
            }
            let target = &mut lines[line_index];
            let index = target
                .iter()
                .rposition(|s| seg[0] >= s[0])
                .map(|i| i + 1)
                .unwrap_or(0);
            if found.len() == 1 {
                // A segment without a source: skipped at the start of a line or after another one.
                if index == 0 || target[index - 1].len() == 1 {
                    continue;
                }
                target.insert(index, vec![seg[0]]);
                continue;
            }
            let source = &sources[found[1] as usize];
            let sources_index = match out_sources.iter().position(|s| s == source) {
                Some(i) => i,
                None => {
                    out_sources.push(source.clone());
                    out_contents.push(None);
                    out_sources.len() - 1
                }
            };
            let skip = index > 0 && {
                let prev = &target[index - 1];
                prev.len() != 1
                    && prev[1] == sources_index as i64
                    && prev[2] == found[2]
                    && prev[3] == found[3]
            };
            if !skip {
                target.insert(
                    index,
                    vec![seg[0], sources_index as i64, found[2], found[3]],
                );
            }
            if let Some(Some(content)) = contents.get(found[1] as usize) {
                out_contents[sources_index] = Some(content.clone());
            }
            if ignored.contains(&found[1]) && !out_ignore.contains(&sources_index) {
                out_ignore.push(sources_index);
            }
        }
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let mut json = String::from("{\"version\":3,\"mappings\":");
    json.push_str(&json_string(&encode(&lines)));
    json.push_str(",\"names\":[],\"ignoreList\":[");
    json.push_str(
        &out_ignore
            .iter()
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(","),
    );
    json.push_str("],\"sources\":[");
    json.push_str(
        &out_sources
            .iter()
            .map(|s| json_string(s))
            .collect::<Vec<_>>()
            .join(","),
    );
    json.push_str("],\"sourcesContent\":[");
    json.push_str(
        &out_contents
            .iter()
            .map(|c| {
                c.as_deref()
                    .map(json_string)
                    .unwrap_or_else(|| "null".into())
            })
            .collect::<Vec<_>>()
            .join(","),
    );
    json.push_str("]}");
    (replaced, json)
}

/// Returns the segment at or before `column` (the first of equal ones), as @jridgewell/trace-mapping finds it.
fn trace(segments: &[Vec<i64>], column: i64) -> Option<Vec<i64>> {
    let (mut low, mut high) = (0i64, segments.len() as i64 - 1);
    let mut found = None;
    while low <= high {
        let mid = low + ((high - low) >> 1);
        let cmp = segments[mid as usize][0] - column;
        if cmp == 0 {
            found = Some(mid);
            break;
        }
        if cmp < 0 {
            low = mid + 1;
        } else {
            high = mid - 1;
        }
    }
    let mut index = match found {
        Some(i) => i,
        None => low - 1,
    };
    if found.is_some() {
        while index > 0 && segments[index as usize - 1][0] == column {
            index -= 1;
        }
    }
    if index < 0 || index as usize >= segments.len() {
        return None;
    }
    Some(segments[index as usize].clone())
}

fn decode(mappings: &str) -> Vec<Vec<Vec<i64>>> {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let (mut source, mut line, mut column) = (0i64, 0i64, 0i64);
    for l in mappings.split(';') {
        let mut segs: Vec<Vec<i64>> = Vec::new();
        let mut generated = 0i64;
        for seg in l.split(',').filter(|s| !s.is_empty()) {
            let mut vals = Vec::new();
            let (mut v, mut shift) = (0i64, 0);
            for c in seg.bytes() {
                let d = CHARS.iter().position(|x| *x == c).unwrap_or(0) as i64;
                v += (d & 31) << shift;
                if d & 32 != 0 {
                    shift += 5;
                } else {
                    vals.push(if v & 1 == 1 { -(v >> 1) } else { v >> 1 });
                    v = 0;
                    shift = 0;
                }
            }
            generated += vals[0];
            if vals.len() > 1 {
                source += vals[1];
                line += vals[2];
                column += vals[3];
                segs.push(vec![generated, source, line, column]);
            } else {
                segs.push(vec![generated]);
            }
        }
        if segs.windows(2).any(|w| w[0][0] > w[1][0]) {
            segs.sort_by_key(|s| s[0]);
        }
        out.push(segs);
    }
    out
}

fn encode(lines: &[Vec<Vec<i64>>]) -> String {
    let mut out = String::new();
    let (mut source, mut line, mut column) = (0i64, 0i64, 0i64);
    for (i, segs) in lines.iter().enumerate() {
        if i > 0 {
            out.push(';');
        }
        let mut generated = 0i64;
        for (j, s) in segs.iter().enumerate() {
            if j > 0 {
                out.push(',');
            }
            vlq(&mut out, s[0] - generated);
            generated = s[0];
            if s.len() == 1 {
                continue;
            }
            vlq(&mut out, s[1] - source);
            vlq(&mut out, s[2] - line);
            vlq(&mut out, s[3] - column);
            source = s[1];
            line = s[2];
            column = s[3];
        }
    }
    out
}

/// Quotes a string as `JSON.stringify` does.
pub fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Returns the comment that carries the source map `raw` inside the stylesheet as a base64 data URL, as
/// `toSourceMap(…).inline` does.
pub fn inline_comment(raw: &str) -> String {
    format!(
        "/*# sourceMappingURL=data:application/json;base64,{} */\n",
        base64(raw.as_bytes())
    )
}

/// Returns the comment that points the stylesheet at its source map, at `url`.
pub fn comment(url: &str) -> String {
    format!("/*# sourceMappingURL={url} */\n")
}

fn base64(bytes: &[u8]) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(CHARS[(n >> 18) as usize & 63] as char);
        out.push(CHARS[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            CHARS[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            CHARS[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}
