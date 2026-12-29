// A file that is not text (a `.br` beside a bundle) is scanned without a panic: a CSS variable in its bytes need not
// be UTF-8.
#[test]
fn a_file_that_is_not_text_is_scanned_without_a_panic() {
    let dir = std::env::temp_dir().join(format!("updraft-binary-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    // As a brotli-compressed bundle had them: `--`, bytes that are not UTF-8, an escape (`\U`) and more of them.
    let bytes = [0x20, 0x2d, 0x2d, 0x91, 0xf0, 0x2d, 0x5c, 0x55, 0xb9, 0xbf, 0xca, 0x38, 0x77, 0xc6, 0xe9, 0x20];
    std::fs::write(dir.join("src/chunk.js.br"), &bytes).unwrap();
    std::fs::write(dir.join("entry.css"), "@import \"tailwindcss\";\n@source \"./src\";\n").unwrap();
    let built = updraft::scan::build(&dir.join("entry.css"), &dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(built.is_ok());
}
