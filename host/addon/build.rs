fn main() {
    napi_build::setup();
    // embed(text) for another SQLite to load from this addon (see src/embed-ext.c), against SQLite's own headers.
    println!("cargo:rerun-if-changed=src/embed-ext.c");
    cc::Build::new()
        .include("../../native/sqlite-vector/sqlite")
        .file("src/embed-ext.c")
        .warnings(false)
        .compile("sluurp_embed_ext");
}
