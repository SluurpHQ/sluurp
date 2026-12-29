//! Plugins as programs: written in any language, run beside the server.
//!
//! ```json title="plugins/oracle/plugin.json"
//! { "name": "oracle", "version": "1.0.0", "run": "bin/{platform}/oracle" }
//! ```
//!
//! A plugin whose `plugin.json` says `run` is a program the server starts the
//! first time it is called and keeps running. It reaches what Sluurp does not:
//! an Oracle database, a Redis, a printer, a library of its language. Server
//! code calls it as any plugin:
//!
//! ```ts
//! import oracle from "plugin:oracle";
//! const rows = await oracle.query("select …", [id]);
//! await oracle.transaction(async (tx) => { await tx.execute("update …"); });
//! ```
//!
//! # The wire
//!
//! Frames on the program's stdin and stdout: a 4-byte big-endian length, then
//! one CBOR map. Calls carry an id, so any number are in flight at once, and
//! the program may answer them in any order (a goroutine each, say).
//!
//! - call: `{ id, method, params: [...], tx? }`
//! - answer: `{ id, result }`, `{ id, arrow: <Arrow IPC stream> }` (rows, read
//!   column by column), or `{ id, error: "…" }`
//! - event: `{ event, data }`, from the program, unasked
//!
//! CBOR carries what JSON loses: big integers (tags 2, 3), decimals (tag 4),
//! dates (tags 0, 1) and bytes, as `BigInt`, exact decimal strings, `Date` and
//! `Uint8Array` in JavaScript.
//!
//! # Transactions
//!
//! `begin` answers a transaction's id; calls made in it carry `tx`; `commit`
//! or `rollback` ends it. One a script leaves open is rolled back when the
//! script ends, however it ends.
//!
//! # Trust
//!
//! A program runs with the server's own access to the machine, so none runs
//! unless the server allows it by name: `SLUURP_NATIVE_PLUGINS=oracle,redis`
//! (or `*`).

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};

/// The longest a call may take before it is given up on.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(30);

/// The largest frame either side may send.
const FRAME: usize = 256 * 1024 * 1024;

/// This machine, as plugins name their builds: `linux-x86_64`, `windows-x86_64`, `macos-aarch64`.
pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Whether the server lets the plugin `name` run as a program.
pub fn allowed(name: &str) -> bool {
    let list = std::env::var("SLUURP_NATIVE_PLUGINS").unwrap_or_default();
    list.split(',').map(str::trim).any(|n| n == "*" || n == name)
}

type Pending = Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>;

/// One plugin program, running.
struct Process {
    send: mpsc::UnboundedSender<Vec<u8>>,
    pending: Pending,
    next: std::sync::atomic::AtomicU64,
    alive: Arc<std::sync::atomic::AtomicBool>,
}

static RUNNING: LazyLock<Mutex<HashMap<PathBuf, Arc<Process>>>> = LazyLock::new(Default::default);

/// The command a plugin's `run` names, for this machine: a string, or a list (a command and its
/// arguments), or a map by platform (`"linux-x86_64"`, `"*"`). `{platform}` in it is this machine's.
fn command(dir: &Path, run: &Value) -> Result<Vec<String>> {
    let run = match run {
        Value::Object(by) => by.get(&platform()).or_else(|| by.get("*")).ok_or_else(|| anyhow!("no build for {}", platform()))?,
        other => other,
    };
    let mut parts: Vec<String> = match run {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        _ => bail!("run is a command, a list, or a map by platform"),
    };
    let first = parts.first_mut().ok_or_else(|| anyhow!("run is empty"))?;
    *first = first.replace("{platform}", &platform());
    // A path into the plugin's own folder; a bare name (`node`, `python3`) is the machine's.
    if first.contains('/') {
        let mut path = dir.join(&*first);
        if cfg!(windows) && !path.exists() {
            path.set_extension("exe");
        }
        *first = path.to_string_lossy().to_string();
    }
    Ok(parts)
}

fn start(dir: &Path, name: &str, run: &Value) -> Result<Arc<Process>> {
    let parts = command(dir, run)?;
    let mut child = tokio::process::Command::new(&parts[0])
        .args(&parts[1..])
        .current_dir(dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("starting plugin {name} ({})", parts[0]))?;
    // Buffered both ways: a frame is a length and a body, and many small frames are many system calls
    // otherwise. Written frames go out together when several are waiting, flushed once the queue is empty.
    let mut stdin = tokio::io::BufWriter::with_capacity(64 * 1024, child.stdin.take().expect("piped"));
    let mut stdout = tokio::io::BufReader::with_capacity(64 * 1024, child.stdout.take().expect("piped"));
    let stderr = child.stderr.take().expect("piped");
    let (send, mut outbox) = mpsc::unbounded_channel::<Vec<u8>>();
    let pending: Pending = Default::default();
    let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
    tokio::spawn(async move {
        'sending: while let Some(mut frame) = outbox.recv().await {
            loop {
                let len = (frame.len() as u32).to_be_bytes();
                if stdin.write_all(&len).await.is_err() || stdin.write_all(&frame).await.is_err() {
                    break 'sending;
                }
                match outbox.try_recv() {
                    Ok(next) => frame = next,
                    Err(_) => break,
                }
            }
            if stdin.flush().await.is_err() {
                break;
            }
        }
    });
    let label = name.to_string();
    tokio::spawn(async move {
        use tokio::io::AsyncBufReadExt;
        let mut lines = tokio::io::BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            tracing::info!(target: "plugin", "{label}: {line}");
        }
    });
    let (waiting, gone, label) = (pending.clone(), alive.clone(), name.to_string());
    tokio::spawn(async move {
        let _child = child;
        loop {
            let mut len = [0u8; 4];
            if stdout.read_exact(&mut len).await.is_err() {
                break;
            }
            let len = u32::from_be_bytes(len) as usize;
            if len > FRAME {
                tracing::warn!("plugin {label} sent a frame of {len} bytes; stopped");
                break;
            }
            let mut body = vec![0u8; len];
            if stdout.read_exact(&mut body).await.is_err() {
                break;
            }
            let Ok(message) = ciborium::from_reader::<ciborium::Value, _>(&body[..]) else {
                tracing::warn!("plugin {label} sent a frame that is not CBOR");
                continue;
            };
            let field = |k: &str| match &message {
                ciborium::Value::Map(m) => m.iter().find(|(key, _)| key.as_text() == Some(k)).map(|(_, v)| v.clone()),
                _ => None,
            };
            let Some(id) = field("id").and_then(|v| v.as_integer()).and_then(|i| u64::try_from(i).ok()) else {
                if let Some(event) = field("event") {
                    tracing::debug!(target: "plugin", "{label} event {:?}", event.as_text());
                }
                continue;
            };
            let answer = if let Some(error) = field("error") {
                Err(error.as_text().map(str::to_string).unwrap_or_else(|| format!("{error:?}")))
            } else if let Some(arrow) = field("arrow") {
                arrow.as_bytes().ok_or_else(|| "arrow is not bytes".to_string()).and_then(|b| rows_of(b).map_err(|e| format!("{e:#}")))
            } else {
                Ok(field("result").map(|v| to_json(&v)).unwrap_or(Value::Null))
            };
            if let Some(reply) = waiting.lock().expect("pending").remove(&id) {
                let _ = reply.send(answer);
            }
        }
        gone.store(false, std::sync::atomic::Ordering::SeqCst);
        for (_, reply) in waiting.lock().expect("pending").drain() {
            let _ = reply.send(Err(format!("plugin {label} stopped")));
        }
    });
    Ok(Arc::new(Process { send, pending, next: 1.into(), alive }))
}

fn process(dir: &Path, name: &str, run: &Value) -> Result<Arc<Process>> {
    let mut running = RUNNING.lock().expect("running");
    if let Some(p) = running.get(dir)
        && p.alive.load(std::sync::atomic::Ordering::SeqCst)
    {
        return Ok(p.clone());
    }
    let p = start(dir, name, run)?;
    running.insert(dir.to_path_buf(), p.clone());
    Ok(p)
}

/// Call `method` of the program in `dir` (its `plugin.json` already read), in transaction `tx` if any.
pub async fn call(dir: &Path, manifest: &Value, method: &str, params: &Value, tx: Option<&Value>) -> Result<Value> {
    let name = manifest["name"].as_str().unwrap_or("plugin");
    if !allowed(name) {
        bail!("plugin {name} is a program, and this server does not run it: allow it with SLUURP_NATIVE_PLUGINS={name}");
    }
    let p = process(dir, name, &manifest["run"])?;
    let id = p.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut message = vec![
        (ciborium::Value::Text("id".into()), ciborium::Value::Integer(id.into())),
        (ciborium::Value::Text("method".into()), ciborium::Value::Text(method.into())),
        (ciborium::Value::Text("params".into()), from_json(params)),
    ];
    if let Some(tx) = tx {
        message.push((ciborium::Value::Text("tx".into()), from_json(tx)));
    }
    let mut frame = Vec::new();
    ciborium::into_writer(&ciborium::Value::Map(message), &mut frame)?;
    let (reply, answer) = oneshot::channel();
    p.pending.lock().expect("pending").insert(id, reply);
    p.send.send(frame).map_err(|_| anyhow!("plugin {name} stopped"))?;
    match tokio::time::timeout(PATIENCE, answer).await {
        Ok(Ok(Ok(v))) => Ok(v),
        Ok(Ok(Err(e))) => bail!("{name}.{method}: {e}"),
        Ok(Err(_)) => bail!("plugin {name} stopped"),
        Err(_) => {
            p.pending.lock().expect("pending").remove(&id);
            bail!("{name}.{method} took longer than {}s", PATIENCE.as_secs())
        }
    }
}

/// Call `method` of the plugin `spec` (`name` or `name@range`) installed in the app at `root`: a program,
/// or a plugin in JavaScript or TypeScript (its WebAssembly with it), whose exported function it is.
pub async fn call_plugin(root: &Path, spec: &str, method: &str, params: &Value, tx: Option<&Value>) -> Result<Value> {
    let (name, range) = spec.split_once('@').map(|(n, r)| (n, Some(r))).unwrap_or((spec, None));
    if name.is_empty() || name.contains(['/', '\\', '.']) {
        bail!("{spec:?} is not a plugin's name");
    }
    let dir = root.join("plugins").join(name);
    // Installed: in the store's record, or a plugin's folder of the app's own (its plugin.json says what it is).
    let entry = crate::plugin_registry::read_lock(root).get(name).cloned().or_else(|| crate::vfs::read(&dir.join("plugin.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok())).unwrap_or_default();
    let entry = &entry;
    if entry.is_null() {
        bail!("plugin {name} is not installed (sluurp plugin add {name})");
    }
    if let Some(range) = range {
        let wanted = semver::VersionReq::parse(range).map_err(|e| anyhow!("{spec}: {e}"))?;
        let have = semver::Version::parse(entry["version"].as_str().unwrap_or("0.0.0"))?;
        if !wanted.matches(&have) {
            bail!("{spec} is wanted, and {name} {have} is installed");
        }
    }
    let mut manifest: Value = crate::vfs::read(&dir.join("plugin.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| entry.clone());
    manifest["name"] = json!(name);
    if !manifest["run"].is_null() {
        // Started from the disk: a stored plugin written out once (see `vfs::on_disk`).
        let dir = crate::vfs::on_disk(&dir).with_context(|| format!("plugin {name}"))?;
        return call(&dir, &manifest, method, params, tx).await;
    }
    if method.starts_with('_') || ["begin", "commit", "rollback"].contains(&method) && tx.is_some() {
        bail!("plugin {name} has no {method}");
    }
    let main = manifest["main"].as_str().or(entry["main"].as_str()).ok_or_else(|| anyhow!("plugin {name} names no main file"))?;
    let file = dir.join(main);
    let source = crate::vfs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
    let (method, name) = (method.to_string(), name.to_string());
    let args = if params.is_array() { params.clone() } else { json!([params]) };
    tokio::task::spawn_blocking(move || crate::plugins::call_file(Some(&file), &source, &method, None, Some(args)).map_err(|e| anyhow!("{name}.{method}: {e}")))
        .await?
}

/// CBOR as the JSON the script side reads: values JSON has no word for go as `{ $bigint }`, `{ $decimal }`,
/// `{ $date }`, `{ $bytes }`, which it turns back into `BigInt`, a string, `Date` and `Uint8Array`.
pub fn to_json(v: &ciborium::Value) -> Value {
    use ciborium::Value as C;
    match v {
        C::Null => Value::Null,
        C::Bool(b) => json!(b),
        C::Integer(i) => {
            let n = i128::from(*i);
            if n.unsigned_abs() <= (1u128 << 53) { json!(n as i64) } else { json!({ "$bigint": n.to_string() }) }
        }
        C::Float(f) => json!(f),
        C::Text(t) => json!(t),
        C::Bytes(b) => json!({ "$bytes": data_encoding::BASE64.encode(b) }),
        C::Array(a) => Value::Array(a.iter().map(to_json).collect()),
        C::Map(m) => Value::Object(m.iter().map(|(k, v)| (k.as_text().map(str::to_string).unwrap_or_else(|| to_json(k).to_string()), to_json(v))).collect()),
        C::Tag(0, inner) => json!({ "$date": inner.as_text().unwrap_or("") }),
        C::Tag(1, inner) => {
            let secs = match &**inner {
                C::Integer(i) => i128::from(*i) as f64,
                C::Float(f) => *f,
                _ => 0.0,
            };
            json!({ "$date": secs * 1000.0 })
        }
        C::Tag(t @ (2 | 3), inner) => {
            let bytes = inner.as_bytes().cloned().unwrap_or_default();
            let mut n = num_bigint(&bytes);
            if *t == 3 {
                n = format!("-{}", add_one(&n));
            }
            json!({ "$bigint": n })
        }
        C::Tag(4, inner) => match &**inner {
            C::Array(parts) if parts.len() == 2 => {
                let exp = parts[0].as_integer().map(i128::from).unwrap_or(0);
                let mantissa = match to_json(&parts[1]) {
                    Value::Object(o) => o.get("$bigint").and_then(Value::as_str).unwrap_or("0").to_string(),
                    other => other.to_string(),
                };
                json!({ "$decimal": decimal(&mantissa, exp) })
            }
            _ => Value::Null,
        },
        C::Tag(_, inner) => to_json(inner),
        _ => Value::Null,
    }
}

/// A big-endian unsigned integer, in decimal.
fn num_bigint(bytes: &[u8]) -> String {
    let mut digits = vec![0u8];
    for b in bytes {
        let mut carry = *b as u32;
        for d in digits.iter_mut() {
            let v = *d as u32 * 256 + carry;
            *d = (v % 10) as u8;
            carry = v / 10;
        }
        while carry > 0 {
            digits.push((carry % 10) as u8);
            carry /= 10;
        }
    }
    digits.iter().rev().map(|d| (b'0' + d) as char).collect()
}

fn add_one(n: &str) -> String {
    let mut d: Vec<u8> = n.bytes().map(|b| b - b'0').collect();
    let mut i = d.len();
    loop {
        if i == 0 {
            d.insert(0, 1);
            break;
        }
        i -= 1;
        if d[i] == 9 {
            d[i] = 0;
        } else {
            d[i] += 1;
            break;
        }
    }
    d.iter().map(|x| (b'0' + x) as char).collect()
}

/// `mantissa × 10^exp`, written out.
fn decimal(mantissa: &str, exp: i128) -> String {
    let (sign, digits) = mantissa.strip_prefix('-').map(|d| ("-", d)).unwrap_or(("", mantissa));
    if exp >= 0 {
        return format!("{sign}{digits}{}", "0".repeat(exp as usize));
    }
    let places = (-exp) as usize;
    let padded = format!("{}{digits}", "0".repeat((places + 1).saturating_sub(digits.len())));
    let (whole, frac) = padded.split_at(padded.len() - places);
    format!("{sign}{whole}.{frac}")
}

/// What the script side sent, as CBOR: the `$`-marked values back to their tags.
pub fn from_json(v: &Value) -> ciborium::Value {
    use ciborium::Value as C;
    match v {
        Value::Null => C::Null,
        Value::Bool(b) => C::Bool(*b),
        Value::Number(n) => match n.as_i64() {
            Some(i) => C::Integer(i.into()),
            None => C::Float(n.as_f64().unwrap_or(0.0)),
        },
        Value::String(s) => C::Text(s.clone()),
        Value::Array(a) => C::Array(a.iter().map(from_json).collect()),
        Value::Object(o) => {
            if o.len() == 1 {
                if let Some(s) = o.get("$bigint").and_then(Value::as_str) {
                    if let Ok(i) = s.parse::<i128>()
                        && let Ok(i) = ciborium::value::Integer::try_from(i)
                    {
                        return C::Integer(i);
                    }
                    return C::Text(s.to_string());
                }
                if let Some(d) = o.get("$date") {
                    return C::Tag(0, Box::new(C::Text(d.as_str().unwrap_or("").to_string())));
                }
                if let Some(b) = o.get("$bytes").and_then(Value::as_str) {
                    return C::Bytes(data_encoding::BASE64.decode(b.as_bytes()).unwrap_or_default());
                }
            }
            C::Map(o.iter().map(|(k, v)| (C::Text(k.clone()), from_json(v))).collect())
        }
    }
}

/// An Arrow IPC stream as rows: each value by its column's type, exact where JSON is not.
pub fn rows_of(bytes: &[u8]) -> Result<Value> {
    use arrow_array::{Array, cast::AsArray, types::*};
    use arrow_schema::{DataType, TimeUnit};
    let reader = arrow_ipc::reader::StreamReader::try_new(std::io::Cursor::new(bytes), None)?;
    let schema = reader.schema();
    let mut rows = Vec::new();
    for batch in reader {
        let batch = batch?;
        let start = rows.len();
        rows.extend((0..batch.num_rows()).map(|_| serde_json::Map::new()));
        for (c, field) in schema.fields().iter().enumerate() {
            let col = batch.column(c);
            let formatter = arrow_cast::display::ArrayFormatter::try_new(col.as_ref(), &Default::default())?;
            for r in 0..batch.num_rows() {
                let v = if col.is_null(r) {
                    Value::Null
                } else {
                    match field.data_type() {
                        DataType::Boolean => json!(col.as_boolean().value(r)),
                        DataType::Int8 => json!(col.as_primitive::<Int8Type>().value(r)),
                        DataType::Int16 => json!(col.as_primitive::<Int16Type>().value(r)),
                        DataType::Int32 => json!(col.as_primitive::<Int32Type>().value(r)),
                        DataType::UInt8 => json!(col.as_primitive::<UInt8Type>().value(r)),
                        DataType::UInt16 => json!(col.as_primitive::<UInt16Type>().value(r)),
                        DataType::UInt32 => json!(col.as_primitive::<UInt32Type>().value(r)),
                        DataType::Int64 => {
                            let n = col.as_primitive::<Int64Type>().value(r);
                            if n.unsigned_abs() <= 1 << 53 { json!(n) } else { json!({ "$bigint": n.to_string() }) }
                        }
                        DataType::UInt64 => {
                            let n = col.as_primitive::<UInt64Type>().value(r);
                            if n <= 1 << 53 { json!(n) } else { json!({ "$bigint": n.to_string() }) }
                        }
                        DataType::Float32 => json!(col.as_primitive::<Float32Type>().value(r)),
                        DataType::Float64 => json!(col.as_primitive::<Float64Type>().value(r)),
                        DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View => json!(formatter.value(r).to_string()),
                        DataType::Binary | DataType::LargeBinary | DataType::BinaryView | DataType::FixedSizeBinary(_) => {
                            let bytes: Vec<u8> = match field.data_type() {
                                DataType::Binary => col.as_binary::<i32>().value(r).to_vec(),
                                DataType::LargeBinary => col.as_binary::<i64>().value(r).to_vec(),
                                DataType::BinaryView => col.as_binary_view().value(r).to_vec(),
                                _ => col.as_fixed_size_binary().value(r).to_vec(),
                            };
                            json!({ "$bytes": data_encoding::BASE64.encode(&bytes) })
                        }
                        DataType::Decimal32(..) | DataType::Decimal64(..) | DataType::Decimal128(..) | DataType::Decimal256(..) => json!({ "$decimal": formatter.value(r).to_string() }),
                        DataType::Date32 | DataType::Date64 => json!({ "$date": formatter.value(r).to_string() }),
                        DataType::Timestamp(unit, _) => {
                            let ms = match unit {
                                TimeUnit::Second => col.as_primitive::<TimestampSecondType>().value(r) as f64 * 1000.0,
                                TimeUnit::Millisecond => col.as_primitive::<TimestampMillisecondType>().value(r) as f64,
                                TimeUnit::Microsecond => col.as_primitive::<TimestampMicrosecondType>().value(r) as f64 / 1000.0,
                                TimeUnit::Nanosecond => col.as_primitive::<TimestampNanosecondType>().value(r) as f64 / 1e6,
                            };
                            json!({ "$date": ms })
                        }
                        _ => json!(formatter.value(r).to_string()),
                    }
                };
                rows[start + r].insert(field.name().clone(), v);
            }
        }
    }
    Ok(Value::Array(rows.into_iter().map(Value::Object).collect()))
}
