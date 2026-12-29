//! `updraft`: Tailwind CSS v4's command line, with the same options and the same output.
//!
//!     updraft -i src/app.css -o dist/app.css --watch --minify

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use updraft::scan::{PublicSourceEntry, Scanner};

#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod optimize;

const HELP: &str = "updraft v{version}: Tailwind CSS v4, in Rust

Usage:
  updraft [--input input.css] [--output output.css] [--watch] [options…]

Options:
  -i, --input ··········· Input file
  -o, --output ·········· Output file [default: `-`]
  -w, --watch[=always] ·· Watch for changes and rebuild as needed, and use `always` to keep watching when stdin is closed
  --poll[=ms] ··········· Use polling instead of filesystem events when watching
  -m, --minify ·········· Optimize and minify the output
  --optimize ············ Optimize the output without minifying
  --cwd ················· The current working directory [default: `.`]
  --map ················· Generate a source map [default: `false`]
  -s, --silent ·········· Suppress non-error output
  -h, --help ············ Display usage information
  -v, --version ········· Display the version
";

#[derive(Default)]
struct Args {
    input: Option<String>,
    output: Option<String>,
    watch: Option<String>,
    poll: Option<u64>,
    minify: bool,
    optimize: bool,
    cwd: Option<String>,
    map: Option<String>,
    silent: bool,
}

fn args() -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = std::env::args().skip(1).peekable();
    while let Some(arg) = it.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with('-') => (f.to_string(), Some(v.to_string())),
            _ => (arg.clone(), None),
        };
        // A value after the flag, unless it is the next flag.
        let mut value = |optional: bool| -> Result<Option<String>, String> {
            if inline.is_some() {
                return Ok(inline.clone());
            }
            match it.peek() {
                Some(v) if !v.starts_with('-') || v == "-" => Ok(it.next()),
                _ if optional => Ok(None),
                _ => Err(format!("{flag} needs a value")),
            }
        };
        match flag.as_str() {
            "-i" | "--input" => a.input = value(false)?,
            "-o" | "--output" => a.output = value(false)?,
            "-w" | "--watch" => a.watch = Some(value(true)?.unwrap_or_default()),
            "--poll" => {
                a.poll = Some(
                    value(true)?
                        .map(|v| v.parse().map_err(|_| "--poll takes milliseconds"))
                        .transpose()?
                        .unwrap_or(100),
                )
            }
            "-m" | "--minify" => a.minify = true,
            "--optimize" => a.optimize = true,
            "--cwd" => a.cwd = value(false)?,
            "--map" => a.map = Some(value(true)?.unwrap_or_default()),
            "-s" | "--silent" => a.silent = true,
            "-h" | "--help" => {
                print!("{}", HELP.replace("{version}", &updraft::version()));
                std::process::exit(0);
            }
            "-v" | "--version" => {
                println!("updraft v{}", updraft::version());
                std::process::exit(0);
            }
            other => return Err(format!("Unknown option: {other}")),
        }
    }
    Ok(a)
}

/// Resolves `p` from `base`, as `path.resolve` does.
fn resolve(base: &Path, p: &str) -> PathBuf {
    let joined = base.join(p);
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn path_string(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// Returns the way from a folder to a file, `..` where needed, as `path.relative` does; the file itself when it is on
/// another drive.
fn relative(from: &Path, to: &Path) -> String {
    let parts = |p: &Path| -> Vec<String> {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect()
    };
    let (a, b) = (parts(from), parts(to));
    let same = |x: &String, y: &String| {
        if cfg!(windows) {
            x.eq_ignore_ascii_case(y)
        } else {
            x == y
        }
    };
    if cfg!(windows) && !a.first().zip(b.first()).is_some_and(|(x, y)| same(x, y)) {
        return path_string(to);
    }
    let common = a.iter().zip(&b).take_while(|(x, y)| same(x, y)).count();
    let mut out: Vec<String> = vec!["..".into(); a.len() - common];
    out.extend(b[common..].iter().cloned());
    out.join(std::path::MAIN_SEPARATOR_STR)
}

/// Returns where Tailwind's CLI looks for classes (see `updraft::scan`), never including the program itself.
fn sources(
    compiler: &updraft::tw::Compiler,
    base: &Path,
    input: Option<&Path>,
) -> Vec<PublicSourceEntry> {
    let mut out = updraft::scan::sources(compiler, base, input);
    if let Ok(exe) = std::env::current_exe()
        && let (Some(dir), Some(name)) = (exe.parent(), exe.file_name())
    {
        out.push(PublicSourceEntry {
            base: path_string(dir),
            pattern: name.to_string_lossy().into_owned(),
            negated: true,
        });
    }
    out
}

fn main() {
    let a = match args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n\n{}", HELP.replace("{version}", &updraft::version()));
            std::process::exit(1);
        }
    };
    if !a.silent {
        eprintln!("≈ updraft v{}\n", updraft::version());
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let base = resolve(&cwd, a.cwd.as_deref().unwrap_or("."));
    let output = a
        .output
        .as_deref()
        .filter(|o| *o != "-")
        .map(|o| resolve(&base, o));
    let input = a
        .input
        .as_deref()
        .filter(|i| *i != "-")
        .map(|i| resolve(&base, i));
    if let Some(i) = &input {
        if !i.exists() {
            eprintln!("Specified input file {} does not exist.", i.display());
            std::process::exit(1);
        }
        if Some(i) == output.as_ref() {
            eprintln!(
                "Specified input file {} and output file {} are identical.",
                i.display(),
                i.display()
            );
            std::process::exit(1);
        }
    }
    if a.map.as_deref() == Some("-") {
        eprintln!("Use --map without a value to inline the source map.");
        std::process::exit(1);
    }
    // `--map` alone puts the map inline; `--map file` writes it there, resolved from `--cwd`.
    let map_file = a
        .map
        .as_deref()
        .filter(|m| !m.is_empty() && *m != "true")
        .map(|m| resolve(&base, m));
    let stdin_css = if a.input.as_deref() == Some("-") {
        let mut s = String::new();
        let _ = std::io::stdin().read_to_string(&mut s);
        Some(s)
    } else {
        None
    };
    let read_input = || -> String {
        match (&stdin_css, &input) {
            (Some(s), _) => s.clone(),
            (None, Some(i)) => std::fs::read_to_string(i).unwrap_or_default(),
            (None, None) => "\n        @import 'tailwindcss';\n      ".into(),
        }
    };
    // Imports resolve from the input file's folder, the working folder without one.
    let input_base = input
        .as_ref()
        .and_then(|i| i.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| cwd.clone());

    // What the input is called in source maps, and in `--optimize`'s.
    let from = input
        .as_ref()
        .map(|i| path_string(i))
        .unwrap_or_else(|| "stdin.css".into());
    let optimize_file = input
        .as_ref()
        .map(|i| path_string(i))
        .or(a.input.clone())
        .unwrap_or_else(|| "input.css".into());
    let mut previous: Option<String> = None;
    let mut write = |css: &str, map: Option<String>| {
        let (mut out, map) = if a.minify || a.optimize {
            optimize::optimize_with_map(css, a.minify, &optimize_file, map.as_deref())
        } else {
            (css.to_string(), map)
        };
        if let Some(raw) = map {
            match &map_file {
                None => {
                    out.push('\n');
                    out.push_str(&updraft::tw::sourcemap::inline_comment(&raw));
                }
                Some(file) => {
                    let base = output
                        .as_ref()
                        .and_then(|o| o.parent().map(Path::to_path_buf))
                        .unwrap_or_else(|| cwd.clone());
                    out.push('\n');
                    out.push_str(&updraft::tw::sourcemap::comment(&relative(&base, file)));
                    if let Some(dir) = file.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    if std::fs::read_to_string(file).ok().as_deref() != Some(raw.as_str())
                        && let Err(e) = std::fs::write(file, &raw)
                    {
                        eprintln!("Could not write {}: {e}", file.display());
                    }
                }
            }
        }
        match &output {
            Some(o) => {
                if let Some(dir) = o.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                // Written only when it changed: a watcher on the output (a dev server) is not woken for nothing.
                if std::fs::read_to_string(o).ok().as_deref() != Some(out.as_str())
                    && let Err(e) = std::fs::write(o, &out)
                {
                    eprintln!("Could not write {}: {e}", o.display());
                }
            }
            None => {
                if previous.as_deref() != Some(out.as_str()) {
                    let _ = std::io::stdout().write_all(format!("{out}\n").as_bytes());
                }
            }
        }
        previous = Some(out);
    };

    let start = Instant::now();
    let make = |css: &str| -> Result<(updraft::tw::Compiler, Scanner), String> {
        let compiler = updraft::compiler_from(css, &input_base, &from)?;
        let scanner = Scanner::new(sources(&compiler, &base, input.as_deref()));
        Ok((compiler, scanner))
    };
    let (mut compiler, mut scanner) = match make(&read_input()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    };
    let candidates = scanner.scan();
    let build =
        |compiler: &mut updraft::tw::Compiler, candidates: &[String]| -> (String, Option<String>) {
            if a.map.is_some() {
                let (css, map) = compiler.build_with_map(candidates);
                (css, Some(map))
            } else {
                (compiler.build(candidates), None)
            }
        };
    let (css, map) = build(&mut compiler, &candidates);
    write(&css, map);
    if !a.silent {
        eprintln!("Done in {}ms", start.elapsed().as_millis());
    }
    if a.watch.is_none() {
        return;
    }

    // Watching: the input and every file scanned, every interval. A changed stylesheet makes a new compiler; a
    // changed source adds its classes to the ones the compiler has, as Tailwind's watcher does.
    let every = Duration::from_millis(a.poll.unwrap_or(100));
    let stamp = |p: &Path| {
        p.metadata()
            .ok()
            .map(|m| (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()))
    };
    let stamps = |scanner: &Scanner| -> Vec<(String, Option<(SystemTime, u64)>)> {
        scanner
            .get_scanned_files()
            .into_iter()
            .map(|f| {
                let s = stamp(Path::new(&f));
                (f, s)
            })
            .collect()
    };
    let mut css = read_input();
    let mut seen = stamps(&scanner);
    loop {
        std::thread::sleep(every);
        let now_css = read_input();
        let t = Instant::now();
        if now_css != css {
            css = now_css;
            match make(&css) {
                Ok((c, s)) => {
                    compiler = c;
                    scanner = s;
                    let candidates = scanner.scan();
                    let (css, map) = build(&mut compiler, &candidates);
                    write(&css, map);
                }
                Err(e) => eprintln!("Error: {e}"),
            }
            seen = stamps(&scanner);
        } else {
            let mut fresh = Scanner::new(sources(&compiler, &base, input.as_deref()));
            let candidates = fresh.scan();
            let now = stamps(&fresh);
            if now == seen {
                continue;
            }
            seen = now;
            let (css, map) = build(&mut compiler, &candidates);
            write(&css, map);
        }
        if !a.silent {
            eprintln!("Done in {}ms", t.elapsed().as_millis());
        }
    }
}
