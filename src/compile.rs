//! Turning an app into a binary that runs it.
//!
//! ```text
//! sluurp compile ./myapp --out myapp.exe
//! ./myapp.exe
//! ```
//!
//! The result is one file that needs nothing installed: double-clicking it
//! serves the app on localhost and shows it. Built with `--features
//! desktop`, it shows it in a window of its own, rendered by the system's web
//! view; built without, or run where that web view is missing, it opens a
//! browser instead. `--browser` asks for the browser either way.
//!
//! # How the app gets inside
//!
//! By being *appended*. `compile` copies the running executable, writes the
//! app's files after the end of it, and finishes with a trailer saying how
//! long the payload is. At startup a binary reads its own tail, and if the
//! trailer is there it serves what follows.
//!
//! The obvious alternative — rebuilding with the files embedded — would need
//! a Rust toolchain on the machine doing the compiling, which is most of what
//! this exists to avoid. Appending needs nothing but the binary that is
//! already running, which also means cross-compiling is only a matter of
//! appending to a different base.
//!
//! An executable with bytes after its end still runs. Every format in use
//! locates its sections from a header rather than from the file's length:
//! PE, ELF and Mach-O all ignore the tail. It is how self-extracting archives
//! have always worked, and how `pkg`, `nexe` and Deno's `compile` work now.
//!
//! # The tail is read backwards
//!
//! The trailer is last because that is the only fixed point: the payload's
//! length varies, and the executable's length varies with every rebuild, so
//! neither can say where anything starts. Reading the final bytes and working
//! back is what makes the offset knowable without a manifest somewhere else.
//!
//! # What it costs
//!
//! Startup extracts the app to a directory, once, keyed by the payload's
//! hash. Serving it from memory instead would mean teaching the static file
//! service, the stylesheet scanner, the route catalogue and the file watcher
//! to read from somewhere that is not a filesystem — four seams, for a copy
//! that happens once and is then reused. Honest about it rather than proud of
//! it: a later version can serve from memory, and nothing about the format
//! here would have to change.

use anyhow::{Context, Result, bail};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// The last bytes of a compiled binary, so the tail can be recognised.
///
/// Long enough not to occur by accident in a binary that was never compiled,
/// and fixed-width so the read is one seek.
const MAGIC: &[u8; 16] = b"SLUURP-APP-v1\0\0\0";

/// Magic, plus the payload's length.
const TRAILER: usize = MAGIC.len() + 8;

/// Where a compiled app's schema is kept inside the payload.
///
/// Under a name no served file can have, because it is not one: it is
/// applied to an empty database on the first run and never reaches the
/// browser. Putting it in the app directory instead would serve somebody's
/// data model at a URL.
pub const SCHEMA: &str = "\u{0}schema.json";

/// One file inside the payload.
pub struct Entry {
    pub path: String,
    pub contents: Vec<u8>,
}

/// Pack a directory into the archive format.
///
/// Deliberately minimal: a length, a path, a length, the bytes. Reaching for
/// zip would bring a dependency and a format with thirty years of edge cases,
/// to solve a problem that is a loop.
pub fn pack(entries: &[Entry]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(entries.len() as u64).to_le_bytes());
    for entry in entries {
        let path = entry.path.as_bytes();
        out.extend_from_slice(&(path.len() as u32).to_le_bytes());
        out.extend_from_slice(path);
        out.extend_from_slice(&(entry.contents.len() as u64).to_le_bytes());
        out.extend_from_slice(&entry.contents);
    }
    out
}

pub fn unpack(bytes: &[u8]) -> Result<Vec<Entry>> {
    let mut at = 0usize;

    let mut take = |n: usize| -> Result<&[u8]> {
        let end = at.checked_add(n).filter(|end| *end <= bytes.len());
        let Some(end) = end else {
            bail!("the embedded app is truncated");
        };
        let slice = &bytes[at..end];
        at = end;
        Ok(slice)
    };

    let count = u64::from_le_bytes(take(8)?.try_into()?) as usize;
    // A corrupt length would otherwise ask for an allocation the size of the
    // number it happened to contain.
    if count > 100_000 {
        bail!("the embedded app claims {count} files, which is not plausible");
    }

    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let length = u32::from_le_bytes(take(4)?.try_into()?) as usize;
        let path = String::from_utf8(take(length)?.to_vec())
            .context("a path inside the embedded app is not text")?;
        let length = u64::from_le_bytes(take(8)?.try_into()?) as usize;
        let contents = take(length)?.to_vec();
        entries.push(Entry { path, contents });
    }

    Ok(entries)
}

/// Read every file under `source`, as paths relative to it.
pub fn collect(source: &Path) -> Result<Vec<Entry>> {
    let mut found = Vec::new();
    walk(source, source, &mut found)?;
    if found.is_empty() {
        bail!("{} holds no files", source.display());
    }
    // Sorted, so the same directory always produces the same bytes and
    // therefore the same hash — which is what makes the extraction cache
    // able to recognise an app it has already unpacked.
    found.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(found)
}

fn walk(root: &Path, dir: &Path, found: &mut Vec<Entry>) -> Result<()> {
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();

        // The things nobody means to ship. A `node_modules` inside an app
        // directory would multiply the binary's size by ten without being
        // asked about.
        if matches!(
            name.as_str(),
            "node_modules" | ".git" | "target" | "sluurp_data"
        ) {
            continue;
        }

        if path.is_dir() {
            walk(root, &path, found)?;
        } else {
            let relative = path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            found.push(Entry {
                path: relative,
                contents: std::fs::read(&path)?,
            });
        }
    }
    Ok(())
}

/// Write a copy of this executable with `payload` appended.
pub fn write_binary(payload: &[u8], out: &Path) -> Result<()> {
    let own = std::env::current_exe().context("finding this executable")?;

    // Copied rather than opened and appended in place, because the file being
    // read is the one currently running — and on Windows it cannot be opened
    // for writing at all while it is.
    std::fs::copy(&own, out)
        .with_context(|| format!("copying {} to {}", own.display(), out.display()))?;

    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(out)
        .with_context(|| format!("opening {}", out.display()))?;

    file.write_all(payload)?;
    file.write_all(&(payload.len() as u64).to_le_bytes())?;
    file.write_all(MAGIC)?;
    file.flush()?;
    drop(file);

    make_executable(out)?;
    Ok(())
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    // `copy` carries the mode across, but only when the source had one to
    // carry — a binary fetched by a downloader that dropped the bit would
    // produce a compiled app nobody can run.
    let mut permissions = std::fs::metadata(path)?.permissions();
    permissions.set_mode(permissions.mode() | 0o755);
    std::fs::set_permissions(path, permissions)?;
    Ok(())
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<()> {
    Ok(())
}

/// The app inside this executable, if there is one.
///
/// `None` is the ordinary case — a plain `sluurp` has no payload — so this
/// returns it rather than an error. A trailer that is present but unreadable
/// *is* an error: something appended something, and quietly ignoring it would
/// serve the wrong thing without saying so.
pub fn embedded() -> Result<Option<Vec<u8>>> {
    let own = std::env::current_exe().context("finding this executable")?;
    read_payload(&own)
}

pub fn read_payload(binary: &Path) -> Result<Option<Vec<u8>>> {
    let mut file = std::fs::File::open(binary)?;
    let length = file.metadata()?.len();
    if length < TRAILER as u64 {
        return Ok(None);
    }

    file.seek(SeekFrom::End(-(TRAILER as i64)))?;
    let mut trailer = [0u8; TRAILER];
    file.read_exact(&mut trailer)?;

    if &trailer[8..] != MAGIC {
        return Ok(None);
    }

    let payload_length = u64::from_le_bytes(trailer[..8].try_into()?);
    let start = length
        .checked_sub(TRAILER as u64)
        .and_then(|end| end.checked_sub(payload_length))
        .context("the embedded app's trailer describes more than the file holds")?;

    file.seek(SeekFrom::Start(start))?;
    let mut payload = vec![0u8; payload_length as usize];
    file.read_exact(&mut payload)?;
    Ok(Some(payload))
}

/// The schema packed into a payload, if it carries one.
pub fn schema_of(payload: &[u8]) -> Result<Option<String>> {
    for entry in unpack(payload)? {
        if entry.path == SCHEMA {
            return Ok(Some(
                String::from_utf8(entry.contents).context("the embedded schema is not text")?,
            ));
        }
    }
    Ok(None)
}

/// A short, stable name for a payload, used to cache what it unpacks to.
pub fn fingerprint(payload: &[u8]) -> String {
    // FNV-1a over the bytes. Not a security boundary — the payload came out
    // of this same file — so what matters is that the same app gets the same
    // name and a changed one does not.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in payload {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Unpack the app beside the data, once, and give back where it went.
///
/// Keyed by the payload's hash, so a second run of the same binary finds it
/// already there and a rebuilt app unpacks somewhere new rather than mixing
/// with what it replaced.
pub fn extract(payload: &[u8], into: &Path) -> Result<PathBuf> {
    let dir = into.join(format!("app-{}", fingerprint(payload)));

    // A marker written last. Without one, a run interrupted half way through
    // unpacking leaves a directory that exists, looks finished, and is
    // missing files — and every run afterwards trusts it.
    let done = dir.join(".complete");
    if done.exists() {
        return Ok(dir);
    }

    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;

    for entry in unpack(payload)? {
        // The schema is not a file of the app's; it is applied, not served.
        if entry.path == SCHEMA {
            continue;
        }
        // Nothing may climb out of the directory it is being unpacked into,
        // whatever the archive claims its paths are.
        //
        // Checked on the entry's own path rather than on the joined one.
        // Joining and then asking whether the result is still inside does not
        // work: `dir/../escaped` compares as starting with `dir`, because
        // `starts_with` walks components and never resolves `..`. The check
        // looked right and rejected nothing.
        if !is_safe(&entry.path) {
            bail!(
                "the embedded app contains a path outside itself: {}",
                entry.path
            );
        }
        let path = dir.join(&entry.path);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, &entry.contents)
            .with_context(|| format!("writing {}", path.display()))?;
    }

    std::fs::write(&done, fingerprint(payload))?;
    Ok(dir)
}

/// Is this a path that stays inside the directory it is unpacked into?
fn is_safe(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.starts_with('\\')
        // A Windows drive letter is absolute without a leading separator.
        && !path.chars().nth(1).is_some_and(|c| c == ':')
        && std::path::Path::new(path)
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
}

/// Where a compiled app keeps its data.
///
/// Beside the binary is the wrong answer for something people double-click:
/// it is run from wherever it was downloaded, and would leave a database in
/// everybody's Downloads folder. The platform's own answer is a directory per
/// application, which is also where an uninstaller knows to look.
pub fn data_directory(name: &str) -> PathBuf {
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            })
    };

    match base {
        Some(base) => base.join("sluurp").join(name),
        // No home to put it in is unusual and not a reason to refuse to run.
        None => PathBuf::from("sluurp_data"),
    }
}

/// A name for the running binary, for its data directory.
pub fn own_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().to_string())
        })
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "app".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_archive_round_trips() {
        let entries = vec![
            Entry {
                path: "index.html".into(),
                contents: b"<h1>hi</h1>".to_vec(),
            },
            Entry {
                path: "assets/app.js".into(),
                contents: vec![0, 159, 146, 150],
            },
        ];

        let unpacked = unpack(&pack(&entries)).expect("unpacks");
        assert_eq!(unpacked.len(), 2);
        assert_eq!(unpacked[0].path, "index.html");
        assert_eq!(unpacked[1].contents, vec![0, 159, 146, 150]);
    }

    #[test]
    fn an_empty_archive_is_fine() {
        // A binary compiled from a directory that turned out to hold nothing
        // servable should say so rather than crash reading its own tail.
        assert!(unpack(&pack(&[])).expect("unpacks").is_empty());
    }

    #[test]
    fn a_truncated_archive_is_an_error_not_a_panic() {
        let packed = pack(&[Entry {
            path: "a.txt".into(),
            contents: b"hello".to_vec(),
        }]);
        for cut in [1, 5, 12, packed.len() - 1] {
            assert!(unpack(&packed[..cut]).is_err(), "cut at {cut} should fail");
        }
    }

    #[test]
    fn a_nonsense_count_is_refused_before_it_allocates() {
        let mut bytes = u64::MAX.to_le_bytes().to_vec();
        bytes.extend_from_slice(&[0; 8]);
        assert!(unpack(&bytes).is_err());
    }

    #[test]
    fn the_same_app_hashes_the_same_and_a_different_one_does_not() {
        let a = pack(&[Entry {
            path: "a".into(),
            contents: b"one".to_vec(),
        }]);
        let b = pack(&[Entry {
            path: "a".into(),
            contents: b"two".to_vec(),
        }]);
        assert_eq!(fingerprint(&a), fingerprint(&a));
        assert_ne!(fingerprint(&a), fingerprint(&b));
    }

    #[test]
    fn a_binary_with_nothing_appended_has_no_app() {
        let dir = std::env::temp_dir().join(format!("sluurp-compile-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let plain = dir.join("plain");
        std::fs::write(&plain, b"not really a binary, but it has no trailer").unwrap();

        assert!(read_payload(&plain).expect("reads").is_none());

        // And a file shorter than the trailer itself, which is the edge the
        // length check exists for.
        let tiny = dir.join("tiny");
        std::fs::write(&tiny, b"x").unwrap();
        assert!(read_payload(&tiny).expect("reads").is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extraction_refuses_a_path_that_climbs_out() {
        let dir = std::env::temp_dir().join(format!("sluurp-escape-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let payload = pack(&[Entry {
            path: "../escaped.txt".into(),
            contents: b"no".to_vec(),
        }]);
        assert!(extract(&payload, &dir).is_err());
        assert!(!dir.parent().unwrap().join("escaped.txt").exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn extraction_is_done_once() {
        let dir = std::env::temp_dir().join(format!("sluurp-extract-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        let payload = pack(&[Entry {
            path: "nested/index.html".into(),
            contents: b"<h1>hi</h1>".to_vec(),
        }]);

        let first = extract(&payload, &dir).expect("extracts");
        assert_eq!(
            std::fs::read_to_string(first.join("nested/index.html")).unwrap(),
            "<h1>hi</h1>"
        );

        // Edited by hand, then extracted again: the marker says it is already
        // done, so the edit survives. That is the cache working, and it is
        // also why a changed app unpacks somewhere new.
        std::fs::write(first.join("nested/index.html"), "edited").unwrap();
        let again = extract(&payload, &dir).expect("extracts");
        assert_eq!(first, again);
        assert_eq!(
            std::fs::read_to_string(again.join("nested/index.html")).unwrap(),
            "edited"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
