// Sluurp's command line lives in the library (src/cli.rs), so a host process can run it too.

#[cfg(not(all(windows, debug_assertions)))]
fn main() -> anyhow::Result<()> {
    sluurp::cli::run(std::env::args_os())
}

/// A Windows debug build, on a thread with room to spare: Windows gives the
/// main thread 1 MB, and unoptimised command-line parsing alone overflows it.
/// Release builds (and a desktop window, which wants the real main thread) stay put.
#[cfg(all(windows, debug_assertions))]
fn main() -> anyhow::Result<()> {
    std::thread::Builder::new()
        .name("main".into())
        .stack_size(8 << 20)
        .spawn(|| sluurp::cli::run(std::env::args_os()))
        .expect("starting the main thread")
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

