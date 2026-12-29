//! Where the time goes in building an app's stylesheet as the CLI does, phase by phase: the stylesheet read (theme,
//! imports), the sources scanned (Tailwind's scanner), the CSS built. Median of runs, each from cold caches.
//!
//!     cargo run --release --features scan --example phases -- <input.css> [runs]

use std::path::Path;
use std::time::Instant;

// The allocator the CLI and the addon use: with Windows' own, most of a build is malloc and free.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn main() {
    let input = std::path::PathBuf::from(std::env::args().nth(1).expect("an input stylesheet"));
    let runs: usize = std::env::args()
        .nth(2)
        .and_then(|n| n.parse().ok())
        .unwrap_or(15);
    let input = std::fs::canonicalize(&input).unwrap();
    let base = input.parent().unwrap().to_path_buf();
    let css = std::fs::read_to_string(&input).unwrap();
    let (mut read, mut scan, mut build, mut total) = (vec![], vec![], vec![], vec![]);
    let (mut files, mut found, mut bytes) = (0, 0, 0);
    for _ in 0..runs {
        updraft::forget();
        let t0 = Instant::now();
        let mut compiler = updraft::compiler_from(&css, &base, &input.to_string_lossy()).unwrap();
        let t1 = Instant::now();
        let mut scanner = updraft::scan::Scanner::new(updraft::scan::sources(
            &compiler,
            &base,
            Some(Path::new(&input)),
        ));
        let candidates = scanner.scan();
        let t2 = Instant::now();
        let out = compiler.build(&candidates);
        let t3 = Instant::now();
        read.push((t1 - t0).as_secs_f64() * 1e3);
        scan.push((t2 - t1).as_secs_f64() * 1e3);
        build.push((t3 - t2).as_secs_f64() * 1e3);
        total.push((t3 - t0).as_secs_f64() * 1e3);
        files = scanner.get_scanned_files().len();
        found = candidates.len();
        bytes = out.len();
    }
    println!(
        "{} — {files} files, {found} candidates, {} kB out, median of {runs}",
        input.display(),
        bytes / 1024
    );
    println!("  read stylesheet  {:8.2} ms", median(read));
    println!("  scan sources     {:8.2} ms", median(scan));
    println!("  build css        {:8.2} ms", median(build));
    println!("  total            {:8.2} ms", median(total));
}
