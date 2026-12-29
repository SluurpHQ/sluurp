//! Syntax highlighting, on the server: code split into runs, each with the
//! kind of thing it is — a keyword, a string, a comment, a number, a
//! function's name, a tag, a type — for a stylesheet to colour.
//!
//! Small and forgiving on purpose: a lexer per family of languages, not a
//! grammar per language. What it gets wrong is a colour, never the text —
//! every character of the input is in the output, in order. It runs where a
//! page is rendered (Markdown's code blocks, `highlight()` in a server
//! component), so a page with code on it still sends no JavaScript.
//!
//! Languages: `ts`, `tsx`, `js`, `jsx`, `json`, `html`, `css`, `sh`, `sql`,
//! `http`, `yaml`, `rust`, `c`, `cpp`, `csharp`, `go`, `python`, `lua`, and anything else as text
//! with `#` comments.

/// What a run of code is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Comment,
    Keyword,
    String,
    Number,
    Function,
    Tag,
    Type,
}

impl Kind {
    /// The class a stylesheet colours it by; `None` for plain text.
    pub fn class(self) -> Option<&'static str> {
        Some(match self {
            Kind::Plain => return None,
            Kind::Comment => "c",
            Kind::Keyword => "k",
            Kind::String => "s",
            Kind::Number => "n",
            Kind::Function => "f",
            Kind::Tag => "t",
            Kind::Type => "y",
        })
    }
}

const JS: &[&str] = &[
    "as",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "null",
    "of",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "type",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "with",
    "yield",
    "satisfies",
    "readonly",
    "keyof",
];
/// TypeScript's own types, which are written in lower case.
const TS_TYPES: &[&str] = &[
    "string", "number", "boolean", "bigint", "symbol", "object", "any", "unknown", "never", "void",
];
const SQL: &[&str] = &[
    "select",
    "from",
    "where",
    "and",
    "or",
    "not",
    "group",
    "by",
    "order",
    "having",
    "limit",
    "offset",
    "join",
    "left",
    "right",
    "inner",
    "outer",
    "on",
    "as",
    "insert",
    "into",
    "values",
    "update",
    "set",
    "delete",
    "create",
    "table",
    "index",
    "for",
    "system_time",
    "of",
    "with",
    "distinct",
    "null",
    "is",
    "in",
    "like",
    "case",
    "when",
    "then",
    "else",
    "end",
    "desc",
    "asc",
    "count",
    "avg",
    "sum",
    "min",
    "max",
];
const RUST: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "else", "enum", "false", "fn",
    "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref",
    "return", "self", "Self", "static", "struct", "super", "trait", "true", "type", "use", "where",
    "while",
];
const C: &[&str] = &["auto", "break", "case", "char", "const", "continue", "default", "do", "double", "else", "enum", "extern", "float", "for", "goto", "if", "inline", "int", "long", "register", "restrict", "return", "short", "signed", "sizeof", "static", "struct", "switch", "typedef", "union", "unsigned", "void", "volatile", "while", "bool", "true", "false", "NULL", "nullptr", "class", "namespace", "template", "typename", "public", "private", "protected", "virtual", "override", "final", "new", "delete", "this", "using", "try", "catch", "throw", "noexcept", "constexpr", "operator", "friend", "explicit", "mutable", "static_cast", "reinterpret_cast", "size_t", "uint8_t", "uint16_t", "uint32_t", "uint64_t", "int8_t", "int16_t", "int32_t", "int64_t"];
const CSHARP: &[&str] = &["abstract", "as", "base", "bool", "break", "byte", "case", "catch", "char", "class", "const", "continue", "decimal", "default", "delegate", "do", "double", "else", "enum", "event", "explicit", "extern", "false", "finally", "fixed", "float", "for", "foreach", "if", "implicit", "in", "int", "interface", "internal", "is", "lock", "long", "namespace", "new", "null", "object", "out", "override", "params", "private", "protected", "public", "readonly", "ref", "return", "sbyte", "sealed", "short", "sizeof", "stackalloc", "static", "string", "struct", "switch", "this", "throw", "true", "try", "typeof", "uint", "ulong", "unchecked", "unsafe", "ushort", "using", "var", "virtual", "void", "volatile", "while", "async", "await", "nint", "nuint"];
const GO: &[&str] = &["break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go", "goto", "if", "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type", "var", "true", "false", "nil"];
const PYTHON: &[&str] = &["and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "False", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return", "True", "try", "while", "with", "yield"];
const LUA: &[&str] = &["and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in", "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while"];
const HTTP: &[&str] = &["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
const YAML: &[&str] = &["true", "false", "null"];

struct Family {
    line_comments: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    quotes: &'static [char],
    keywords: &'static [&'static str],
    case_insensitive: bool,
    tags: bool,
    /// The first word of a line is the command: a shell's.
    commands: bool,
    /// `key:` at the start of a line names something: YAML's, a header's.
    keys: bool,
    functions: bool,
}

fn family(lang: &str) -> Family {
    let base = Family {
        line_comments: &["#"],
        block_comment: None,
        quotes: &[],
        keywords: &[],
        case_insensitive: false,
        tags: false,
        commands: false,
        keys: false,
        functions: false,
    };
    match lang.to_ascii_lowercase().as_str() {
        "ts" | "typescript" | "js" | "javascript" | "mjs" => Family {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: &['"', '\'', '`'],
            keywords: JS,
            functions: true,
            ..base
        },
        // Vue and Svelte too: script and markup, as JSX is.
        "tsx" | "jsx" | "vue" | "svelte" => Family {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: &['"', '\'', '`'],
            keywords: JS,
            functions: true,
            tags: true,
            ..base
        },
        "json" | "jsonc" => Family {
            line_comments: &["//"],
            quotes: &['"'],
            keywords: &["true", "false", "null"],
            ..base
        },
        "html" | "xml" | "svg" => Family {
            line_comments: &[],
            block_comment: Some(("<!--", "-->")),
            quotes: &['"', '\''],
            tags: true,
            ..base
        },
        "css" => Family {
            line_comments: &[],
            block_comment: Some(("/*", "*/")),
            quotes: &['"', '\''],
            ..base
        },
        "sh" | "bash" | "shell" | "console" => Family {
            quotes: &['"', '\''],
            commands: true,
            ..base
        },
        "sql" => Family {
            line_comments: &["--"],
            block_comment: Some(("/*", "*/")),
            quotes: &['\''],
            keywords: SQL,
            case_insensitive: true,
            functions: true,
            ..base
        },
        "http" => Family {
            line_comments: &["//", "#"],
            quotes: &['"'],
            keywords: HTTP,
            ..base
        },
        "yaml" | "yml" => Family {
            quotes: &['"', '\''],
            keywords: YAML,
            keys: true,
            ..base
        },
        "rust" | "rs" => Family {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: &['"'],
            keywords: RUST,
            functions: true,
            ..base
        },
        "c" | "h" | "cpp" | "c++" | "cc" | "cxx" | "hpp" => Family {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: &['"', '\''],
            keywords: C,
            functions: true,
            ..base
        },
        "cs" | "csharp" | "c#" => Family {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: &['"', '\''],
            keywords: CSHARP,
            functions: true,
            ..base
        },
        "go" | "golang" => Family {
            line_comments: &["//"],
            block_comment: Some(("/*", "*/")),
            quotes: &['"', '\'', '`'],
            keywords: GO,
            functions: true,
            ..base
        },
        "py" | "python" => Family {
            quotes: &['"', '\''],
            keywords: PYTHON,
            functions: true,
            ..base
        },
        "lua" | "luajit" => Family {
            line_comments: &["--"],
            block_comment: Some(("--[[", "]]")),
            quotes: &['"', '\''],
            keywords: LUA,
            functions: true,
            ..base
        },
        _ => base,
    }
}

/// `code` in runs: every character of it, each run with its kind.
pub fn tokens(code: &str, lang: &str) -> Vec<(Kind, String)> {
    let f = family(lang);
    let chars: Vec<char> = code.chars().collect();
    let mut out: Vec<(Kind, String)> = Vec::new();
    let push = |out: &mut Vec<(Kind, String)>, kind: Kind, text: String| {
        if text.is_empty() {
            return;
        }
        match out.last_mut() {
            Some((k, t)) if *k == kind => t.push_str(&text),
            _ => out.push((kind, text)),
        }
    };
    let starts = |at: usize, s: &str| {
        s.chars()
            .enumerate()
            .all(|(j, c)| chars.get(at + j) == Some(&c))
    };
    let mut at = 0;
    let mut line_start = true;
    let mut in_tag = false;
    while at < chars.len() {
        let c = chars[at];
        let at_word_start = at == 0 || !(chars[at - 1].is_alphanumeric() || chars[at - 1] == '_');
        // A comment: to the end of the line, or of the block. `#` only at a
        // line's start or after a space, so `#/study` and `a#b` stay text.
        if let Some(marker) = f.line_comments.iter().find(|m| starts(at, m)) {
            let spaced = at == 0 || chars[at - 1].is_whitespace();
            let hash = *marker == "#";
            if !hash
                || (spaced
                    && chars
                        .get(at + 1)
                        .is_none_or(|n| n.is_whitespace() || *n == '!'))
            {
                let end = chars[at..]
                    .iter()
                    .position(|&c| c == '\n')
                    .map_or(chars.len(), |p| at + p);
                push(&mut out, Kind::Comment, chars[at..end].iter().collect());
                at = end;
                continue;
            }
        }
        if let Some((open, close)) = f.block_comment
            && starts(at, open)
        {
            let from = at + open.chars().count();
            let close_len = close.chars().count();
            let end = (from..chars.len())
                .find(|&i| starts(i, close))
                .map_or(chars.len(), |i| i + close_len);
            push(&mut out, Kind::Comment, chars[at..end].iter().collect());
            at = end;
            continue;
        }
        // A string, to its closing quote; a backslash escapes.
        if f.quotes.contains(&c)
            && !(f.tags && c == '\'' && !in_tag && at > 0 && chars[at - 1].is_alphanumeric())
        {
            let mut end = at + 1;
            while end < chars.len() && chars[end] != c && !(chars[end] == '\n' && c != '`') {
                end += if chars[end] == '\\' { 2 } else { 1 };
            }
            let end = (end + 1).min(chars.len());
            push(&mut out, Kind::String, chars[at..end].iter().collect());
            at = end;
            line_start = false;
            continue;
        }
        // A tag: `<name`, `</name`, and `>` or `/>` ending it.
        if f.tags
            && c == '<'
            && chars
                .get(at + 1)
                .is_some_and(|n| n.is_alphabetic() || *n == '/' || *n == '>')
        {
            let mut end = at + 1;
            if chars.get(end) == Some(&'/') {
                end += 1;
            }
            while end < chars.len() && (chars[end].is_alphanumeric() || "-_.:".contains(chars[end]))
            {
                end += 1;
            }
            push(&mut out, Kind::Tag, chars[at..end].iter().collect());
            in_tag = true;
            at = end;
            continue;
        }
        if f.tags && in_tag && (c == '>' || starts(at, "/>")) {
            let end = at + if c == '>' { 1 } else { 2 };
            push(&mut out, Kind::Tag, chars[at..end].iter().collect());
            in_tag = false;
            at = end;
            continue;
        }
        // A number.
        if c.is_ascii_digit() && at_word_start {
            let end = (at..chars.len())
                .find(|&i| {
                    !(chars[i].is_ascii_alphanumeric() || chars[i] == '.' || chars[i] == '_')
                })
                .unwrap_or(chars.len());
            push(&mut out, Kind::Number, chars[at..end].iter().collect());
            at = end;
            line_start = false;
            continue;
        }
        // A word: a keyword, a command, a key, a function's name, a type.
        if (c.is_alphabetic() || c == '_' || c == '$') && at_word_start {
            let end = (at..chars.len())
                .find(|&i| {
                    !(chars[i].is_alphanumeric()
                        || "_$".contains(chars[i])
                        || (f.commands && "-.".contains(chars[i])))
                })
                .unwrap_or(chars.len());
            let word: String = chars[at..end].iter().collect();
            let next = chars[end..].iter().find(|c| **c != ' ');
            let keyword = if f.case_insensitive {
                f.keywords.contains(&word.to_ascii_lowercase().as_str())
            } else {
                f.keywords.contains(&word.as_str())
            };
            let kind = if f.commands && line_start {
                Kind::Function
            } else if (f.keys && line_start && chars.get(end) == Some(&':')) || keyword {
                Kind::Keyword
            } else if f.keywords == JS && TS_TYPES.contains(&word.as_str()) {
                Kind::Type
            } else if in_tag {
                Kind::Plain
            } else if f.functions && next == Some(&'(') {
                Kind::Function
            } else if f.functions
                && word.chars().next().is_some_and(char::is_uppercase)
                && word.chars().any(char::is_lowercase)
            {
                Kind::Type
            } else {
                Kind::Plain
            };
            push(&mut out, kind, word);
            at = end;
            line_start = false;
            continue;
        }
        if c == '\n' {
            line_start = true;
        } else if !c.is_whitespace() {
            line_start = false;
        }
        push(&mut out, Kind::Plain, c.to_string());
        at += 1;
    }
    out
}

/// `code` as HTML: escaped, each run that has a kind in a `<span>` of its class.
pub fn to_html(code: &str, lang: &str) -> String {
    let mut out = String::with_capacity(code.len() * 2);
    for (kind, text) in tokens(code, lang) {
        let text = text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        match kind.class() {
            Some(class) => out.push_str(&format!("<span class=\"{class}\">{text}</span>")),
            None => out.push_str(&text),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(code: &str, lang: &str) -> Vec<(Kind, String)> {
        tokens(code, lang)
            .into_iter()
            .filter(|(k, _)| *k != Kind::Plain)
            .collect()
    }

    #[test]
    fn c_and_its_kin_read_as_themselves() {
        let got = kinds("/* a */ static int f(void) { return 0; } // b\n", "c");
        assert!(got.contains(&(Kind::Comment, "/* a */".into())), "{got:?}");
        assert!(got.contains(&(Kind::Keyword, "static".into())), "{got:?}");
        assert!(got.contains(&(Kind::Function, "f".into())), "{got:?}");
        // (a C preprocessor line is not a comment, as it is in the fallback)
        assert!(!kinds("#include <ooidget.h>\n", "c").iter().any(|(k, _)| *k == Kind::Comment));
        assert!(kinds("var w = Ooidget.Open();", "csharp").contains(&(Kind::Keyword, "var".into())));
        assert!(kinds("func main() {}", "go").contains(&(Kind::Keyword, "func".into())));
        assert!(kinds("def f(): # x\n", "python").contains(&(Kind::Comment, "# x".into())));
        assert!(kinds("local x = 1 -- y\n", "lua").contains(&(Kind::Comment, "-- y".into())));
        for (code, lang) in [("int x = 'a'; /* */", "cpp"), ("--[[ a ]] x = \"b\"", "lua")] {
            let joined: String = tokens(code, lang).into_iter().map(|(_, t)| t).collect();
            assert_eq!(joined, code, "{lang}");
        }
    }

    #[test]
    fn every_character_is_kept() {
        for (code, lang) in [
            ("const a = `x ${b}`; // c\n/* d */ f(1.5)", "ts"),
            (
                "<ul>{items.map((t) => <li class=\"x\">{t}</li>)}</ul>",
                "tsx",
            ),
            ("SELECT avg(value) FROM grades -- x\n", "sql"),
            ("cargo run -- serve # comment\n", "sh"),
            ("anything # at all", "text"),
        ] {
            let joined: String = tokens(code, lang).into_iter().map(|(_, t)| t).collect();
            assert_eq!(joined, code, "{lang}");
        }
    }

    #[test]
    fn typescript_reads_as_typescript() {
        let got = kinds(
            "export async function addTodo(title: string) {\n  \"use server\"; // here\n  return server.collection(\"todos\").create({ n: 2 });\n}",
            "ts",
        );
        assert!(got.contains(&(Kind::Keyword, "export".into())), "{got:?}");
        assert!(got.contains(&(Kind::Function, "addTodo".into())), "{got:?}");
        assert!(
            got.contains(&(Kind::String, "\"use server\"".into())),
            "{got:?}"
        );
        assert!(got.contains(&(Kind::Comment, "// here".into())), "{got:?}");
        assert!(
            got.contains(&(Kind::Function, "collection".into())),
            "{got:?}"
        );
        assert!(got.contains(&(Kind::Number, "2".into())), "{got:?}");
        assert!(got.contains(&(Kind::Type, "string".into())), "{got:?}");
    }

    #[test]
    fn jsx_tags_and_types() {
        let got = kinds(
            "return <Card className=\"p-4\"><Badge>{count}</Badge></Card>;",
            "tsx",
        );
        let tags: String = got
            .iter()
            .filter(|(k, _)| *k == Kind::Tag)
            .map(|(_, t)| t.as_str())
            .collect();
        assert_eq!(tags, "<Card><Badge></Badge></Card>", "{got:?}");
        assert!(got.contains(&(Kind::String, "\"p-4\"".into())), "{got:?}");
        // An apostrophe in JSX text is not a string.
        let got = kinds("<p>don't</p>", "tsx");
        assert!(!got.iter().any(|(k, _)| *k == Kind::String), "{got:?}");
    }

    #[test]
    fn a_shells_command_and_comment_and_sql_keywords() {
        let got = kinds("sluurp add npm:d3 # vendored\n", "sh");
        assert_eq!(got[0], (Kind::Function, "sluurp".into()));
        assert_eq!(got.last().unwrap(), &(Kind::Comment, "# vendored".into()));
        let got = kinds(
            "select avg(value) from grades for system_time as of '2026-06-30'",
            "sql",
        );
        assert!(got.contains(&(Kind::Keyword, "select".into())), "{got:?}");
        assert!(
            got.contains(&(Kind::String, "'2026-06-30'".into())),
            "{got:?}"
        );
    }

    #[test]
    fn html_is_escaped() {
        assert_eq!(to_html("a < b", "text"), "a &lt; b");
        assert_eq!(
            to_html("// <x>", "ts"),
            "<span class=\"c\">// &lt;x&gt;</span>"
        );
    }
}
