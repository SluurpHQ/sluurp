//! What the server tells a person at a terminal: a banner when it is ready,
//! a line for each hot update, and a table of what a production build made.
//! Coloured on a terminal; plain when the output is a file, a pipe or CI, or
//! `NO_COLOR` is set.

use std::io::IsTerminal;
use std::sync::LazyLock;
use std::time::Instant;

/// When the process started, for "ready in".
pub static STARTED: LazyLock<Instant> = LazyLock::new(Instant::now);

static COLOR: LazyLock<bool> =
    LazyLock::new(|| std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none());

fn paint(code: &str, text: &str) -> String {
    if *COLOR { format!("\x1b[{code}m{text}\x1b[0m") } else { text.to_string() }
}
pub fn bold(t: &str) -> String {
    paint("1", t)
}
pub fn dim(t: &str) -> String {
    paint("2", t)
}
pub fn orange(t: &str) -> String {
    paint("38;5;208", t)
}
pub fn cyan(t: &str) -> String {
    paint("36", t)
}
pub fn green(t: &str) -> String {
    paint("32", t)
}
pub fn yellow(t: &str) -> String {
    paint("33", t)
}

/// Whether a person is likely reading: output on a terminal.
pub fn interactive() -> bool {
    std::io::stdout().is_terminal()
}

/// This machine's address on its network, when it has one: the one it would
/// send from. Nothing is sent to find it.
fn network_address() -> Option<std::net::IpAddr> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    socket.local_addr().ok().map(|a| a.ip()).filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
}

/// The banner, once the server listens.
pub fn ready(bound: std::net::SocketAddr, app: bool, hot: bool) {
    // Bun's address when it is in front (host/main.ts): where people go, not the core's own port behind it.
    let bound = std::env::var("SLUURP_FRONT").ok().and_then(|f| f.parse().ok()).unwrap_or(bound);
    let port = bound.port();
    let local = if bound.ip().is_unspecified() || bound.ip().is_loopback() {
        format!("http://localhost:{port}/")
    } else {
        format!("http://{bound}/")
    };
    let ms = STARTED.elapsed().as_millis();
    let arrow = |t: &str| format!("  {} {t}", green("➜"));
    println!();
    println!("  {}  {}", orange(&bold(&format!("SLUURP v{}", env!("CARGO_PKG_VERSION")))), dim(&format!("ready in {} ms", bold(&ms.to_string()))));
    println!();
    if app {
        println!("{}", arrow(&format!("{}{}", bold("App:     "), cyan(&local))));
    }
    println!("{}", arrow(&format!("{}{}", bold("Admin:   "), cyan(&format!("{local}_/")))));
    println!("{}", arrow(&format!("{}{}", bold("API:     "), cyan(&format!("{local}api/")))));
    if bound.ip().is_unspecified() {
        match network_address() {
            Some(ip) => println!("{}", arrow(&format!("{}{}", bold("Network: "), cyan(&format!("http://{ip}:{port}/"))))),
            None => println!("{}", arrow(&dim("Network: none found"))),
        }
    } else if bound.ip().is_loopback() {
        println!("{}", arrow(&dim(&format!("{} use {} to expose", "Network: ", bold(&format!("--addr 0.0.0.0:{port}"))))));
    }
    if hot && app {
        println!("{}", arrow(&dim("Hot reload is on")));
    }
    if interactive() {
        println!("{}", arrow(&dim(&format!("press {} to show help", bold("h + enter")))));
        keys(local);
    }
    println!();
}

/// Keys a person can press while the server runs.
fn keys(local: String) {
    std::thread::spawn(move || {
        let mut line = String::new();
        while std::io::stdin().read_line(&mut line).map(|n| n > 0).unwrap_or(false) {
            match line.trim() {
                "h" => {
                    println!();
                    println!("  {}", bold("Shortcuts"));
                    println!("  {} {}", bold("o + enter"), dim("open the app in the browser"));
                    println!("  {} {}", bold("a + enter"), dim("open the admin"));
                    println!("  {} {}", bold("c + enter"), dim("clear the screen"));
                    println!("  {} {}", bold("q + enter"), dim("quit"));
                    println!();
                }
                "o" => open(&local),
                "a" => open(&format!("{local}_/")),
                "c" => print!("\x1b[2J\x1b[H"),
                "q" => std::process::exit(0),
                _ => {}
            }
            line.clear();
        }
    });
}

fn open(url: &str) {
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd").args(["/C", "start", "", url]).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(url).spawn();
    #[cfg(all(unix, not(target_os = "macos")))]
    let _ = std::process::Command::new("xdg-open").arg(url).spawn();
}

fn clock() -> String {
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    format!("{:02}:{:02}:{:02}", now.hour(), now.minute(), now.second())
}

/// A line for each hot update: what changed, as the page will load it.
pub fn updated(paths: &[String]) {
    if !interactive() {
        return;
    }
    let what = if paths.is_empty() { "several files".to_string() } else { paths.join(", ") };
    println!("{} {} {} {}", dim(&clock()), cyan(&bold("[sluurp]")), green("hmr update"), dim(&what));
}

fn kb(bytes: usize) -> String {
    let whole = format!("{:.2}", bytes as f64 / 1000.0);
    let (int, frac) = whole.split_once('.').unwrap_or((&whole, "00"));
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    format!("{grouped}.{frac} kB")
}

/// Where a build's code came from, largest first, and anything bundled twice.
pub fn sources(sources: &[(String, usize)], twice: &[String]) {
    if !interactive() || sources.is_empty() {
        return;
    }
    let total: usize = sources.iter().map(|(_, b)| b).sum::<usize>().max(1);
    let width = sources.iter().map(|(n, _)| n.len()).max().unwrap_or(0).min(48);
    println!("{}", dim("where it comes from:"));
    for (name, bytes) in sources.iter().take(15) {
        let share = *bytes as f64 * 100.0 / total as f64;
        let bar = "█".repeat(((share / 4.0).round() as usize).max(1));
        println!("  {:<width$}  {:>12}  {:>5.1}%  {}", name, kb(*bytes), share, cyan(&bar));
    }
    if sources.len() > 15 {
        println!("  {}", dim(&format!("and {} more", sources.len() - 15)));
    }
    for what in twice {
        println!("{} {}", yellow("(!) bundled twice:"), what);
    }
    println!();
}

/// What a production build made: each file with its size and compressed size.
pub fn built(app: &str, files: &[(String, usize, usize)], modules: usize, ms: u128) {
    if !interactive() {
        return;
    }
    println!();
    println!("{} {}", cyan("sluurp"), dim(&format!("built {app} for production")));
    if modules > 0 {
        println!("{} {}", green("✓"), dim(&format!("{modules} modules bundled.")));
    }
    let width = files.iter().map(|(n, ..)| n.len()).max().unwrap_or(0);
    for (name, size, br) in files {
        let (dir, file) = name.rsplit_once('/').map(|(d, f)| (format!("{d}/"), f.to_string())).unwrap_or((String::new(), name.clone()));
        let tint = if file.ends_with(".css") { paint("35", &file) } else if file.ends_with(".html") { green(&file) } else { cyan(&file) };
        let pad = " ".repeat(width.saturating_sub(name.len()) + 2);
        let big = *size > 500_000;
        let size_text = format!("{:>12}", kb(*size));
        println!(
            "{}{}{pad}{}  {}",
            dim(&dir),
            tint,
            if big { yellow(&bold(&size_text)) } else { bold(&size_text) },
            dim(&format!("│ br: {}", kb(*br)))
        );
    }
    println!("{} {}", green("✓"), green(&format!("built in {ms}ms")));
    if files.iter().any(|(_, s, _)| *s > 500_000) {
        println!("{}", yellow("(!) Some chunks are larger than 500 kB. Split them with import(), or see Packages, bundles, budgets in the docs."));
    }
    println!();
}
