//! sqlite-vector (Apache-2.0, native/sqlite-vector), compiled into the
//! binary and registered on every connection: vector search in ordinary
//! tables, with no extension file to ship or load.
//!
//! Its distance kernels are one file per instruction set, each built with
//! that set's flags; the library picks among them at run time from what the
//! CPU says it has, so one binary is fast on any machine it runs on.

/// Twist's signals and serializer (its own repository, beside this one) as Sluurp serves and builds on them: copied in
/// as generated files, written only when they differ (a dev server watching them sees no change otherwise). The
/// signals are one file, served and embedded alone: the kernel they import is put in their place.
fn from_twist() {
    let read = |from: &str| {
        let from = std::path::Path::new("../twist").join(from);
        println!("cargo:rerun-if-changed={}", from.display());
        std::fs::read_to_string(&from).unwrap_or_else(|e| panic!("{}: {e} (Twist goes beside Sluurp: ../twist)", from.display()))
    };
    let signals = read("src/signals.js");
    let import = signals.lines().find(|l| l.starts_with("import ") && l.ends_with("from \"./kernel.js\";")).expect("signals.js imports ./kernel.js");
    let kernel: String = read("src/kernel.js").lines().map(|l| format!("{}\n", l.strip_prefix("export ").unwrap_or(l))).collect();
    assert!(!kernel.contains("import "), "kernel.js imports nothing");
    let signals = signals.replacen(import, kernel.trim_end(), 1);
    for (text, to) in [(signals, "client/sluurp-reactive.js"), (read("src/serial.js"), "client/sluurp-serial.js"), (read("src/signals.d.ts"), "types/sluurp-reactive.d.ts")] {
        // (And when the copy is missing: a fresh checkout, whose files are dated older than a cached build.)
        println!("cargo:rerun-if-changed={to}");
        if std::fs::read_to_string(to).ok().as_deref() != Some(&text[..]) {
            std::fs::write(to, text).unwrap_or_else(|e| panic!("{to}: {e}"));
        }
    }
}

/// Sluurp's docs as sluurp.org has them (its own repository, beside this one: ../sluurp-website/routes/docs), embedded
/// for the admin's Help and the MCP's `help`: one source for both. Without the website beside it, a build has none.
fn core_docs() {
    let dir = std::path::Path::new("../sluurp-website/routes/docs");
    println!("cargo:rerun-if-changed={}", dir.display());
    // A page in a folder (learn/props.md) is learn-props, as its links are rewritten.
    let pages_in = |sub: &str| -> Vec<(String, std::path::PathBuf)> {
        std::fs::read_dir(dir.join(sub))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                let stem = name.strip_suffix(".md")?;
                if stem.starts_with('_') || !e.path().is_file() {
                    return None;
                }
                let slug = if sub.is_empty() { stem.to_string() } else { format!("{sub}-{stem}") };
                Some((slug, std::fs::canonicalize(e.path()).ok()?))
            })
            .collect()
    };
    let mut pages = pages_in("");
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.path().is_dir()) {
        let sub = e.file_name().to_string_lossy().to_string();
        println!("cargo:rerun-if-changed={}", e.path().display());
        pages.extend(pages_in(&sub));
    }
    if pages.is_empty() {
        println!("cargo:warning=no ../sluurp-website/routes/docs beside Sluurp: its Help has no docs of its own in this build");
    }
    pages.sort();
    // The site's sections in its reading order: the names in SECTIONS, in its _layout.js.
    let layout = dir.join("_layout.js");
    println!("cargo:rerun-if-changed={}", layout.display());
    let layout = std::fs::read_to_string(layout).unwrap_or_default();
    let sections: Vec<&str> = layout
        .split_once("const SECTIONS = [")
        .and_then(|(_, rest)| rest.split_once("\n];"))
        .map(|(list, _)| list.lines().filter_map(|l| l.trim().strip_prefix("[\"")?.split_once('"').map(|(name, _)| name)).collect())
        .unwrap_or_default();
    let mut out = String::from("/// Sluurp's own docs (sluurp.org's), by page, and its sections in reading order: embedded by build.rs.\npub static CORE_DOCS: &[(&str, &str)] = &[\n");
    for (slug, path) in &pages {
        println!("cargo:rerun-if-changed={}", path.display());
        out.push_str(&format!("    ({slug:?}, include_str!({:?})),\n", path.display().to_string()));
    }
    out.push_str(&format!("];\npub static CORE_SECTIONS: &[&str] = &{sections:?};\n"));
    let to = std::path::Path::new(&std::env::var("OUT_DIR").expect("OUT_DIR")).join("core_docs.rs");
    std::fs::write(to, out).expect("core_docs.rs");
}

fn main() {
    from_twist();
    core_docs();
    let root = std::path::Path::new("native/sqlite-vector");
    println!("cargo:rerun-if-changed=native/sqlite-vector");
    println!("cargo:rerun-if-changed=build.rs");

    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    // The bundled SQLite's own headers (libsqlite3-sys's, copied beside the
    // source): the SQLite the library is linked with.
    let sqlite: Option<String> = Some("native/sqlite-vector/sqlite".into());

    let base = || {
        let mut b = cc::Build::new();
        b.include(root)
            .include(root.join("src"))
            .define("SQLITE_CORE", None)
            .opt_level(3)
            .warnings(false);
        if let Some(dir) = &sqlite {
            b.include(dir);
        }
        // POSIX names the library uses, under the names MSVC gives them.
        if msvc {
            b.define("strcasecmp", "_stricmp")
                .define("strncasecmp", "_strnicmp");
            // And GCC's popcount as MSVC's, whose header every file is given.
            b.define("__builtin_popcount", "__popcnt")
                .flag("/FIintrin.h");
        }
        b
    };

    let mut files = vec!["sqlite-vector.c", "distance-cpu.c"];
    match arch.as_str() {
        "x86_64" | "x86" => files.push("distance-sse2.c"),
        "aarch64" | "arm" => files.push("distance-neon.c"),
        _ => {}
    }
    let mut main = base();
    for f in &files {
        main.file(root.join("src").join(f));
    }
    main.compile("sqlite_vector");

    if arch == "x86_64" {
        let mut avx2 = base();
        avx2.file(root.join("src/distance-avx2.c"));
        if msvc {
            avx2.flag("/arch:AVX2");
        } else {
            avx2.flag("-mavx2").flag("-mfma");
        }
        avx2.compile("sqlite_vector_avx2");

        let mut avx512 = base();
        avx512.file(root.join("src/distance-avx512.c"));
        if msvc {
            avx512.flag("/arch:AVX512");
        } else {
            avx512
                .flag("-mavx512f")
                .flag("-mavx512bw")
                .flag("-mavx512vl")
                .flag("-mavx512dq");
        }
        avx512.compile("sqlite_vector_avx512");
    }

    // The same library again as an extension, for another SQLite to load from this binary (Bun's, through
    // `loadExtension`): it reaches SQLite only by the routines the loading connection gives it, never this binary's
    // own SQLite. Its names are its own, so the two copies sit side by side; it shares the distance kernels, which
    // never call SQLite.
    let mut ext = cc::Build::new();
    ext.include(root).include(root.join("src")).opt_level(3).warnings(false);
    if let Some(dir) = &sqlite {
        ext.include(dir);
    }
    if msvc {
        ext.define("strcasecmp", "_stricmp").define("strncasecmp", "_strnicmp").define("__builtin_popcount", "__popcnt").flag("/FIintrin.h");
    }
    for name in [
        "sqlite3_api", "sqlite3_vector_init", "sqlite_system_exists", "sqlite_table_exists", "sqlite_trigger_exists",
        "sqlite_column_exists", "sqlite_column_is_blob", "vector_type_to_name", "vector_distance_to_name", "vector_keyvalue_callback",
        "vector_context_create", "vector_context_free", "vector_context_lookup", "vector_context_add", "vector_options_init",
        "vector_options_create",
    ] {
        ext.define(name, Some(format!("sluurp_ext_{name}").as_str()));
    }
    // Its own strcasestr where the C library has none (Windows); glibc's is used elsewhere, under its own name.
    if msvc {
        ext.define("strcasestr", "sluurp_ext_strcasestr");
    }
    ext.file(root.join("src/sqlite-vector.c")).compile("sqlite_vector_ext");
}
