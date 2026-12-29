//! WebAssembly for server code: `Sluurp.wasm`, on Wasmtime.
//!
//! For the work QuickJS is slow at. A module compiled from Rust, Go, C,
//! Zig or AssemblyScript runs as machine code Cranelift made, at close to
//! native speed, inside WebAssembly's own sandbox: it reaches only its own
//! memory and what it is handed.
//!
//! - `compile(bytes)` compiles a module once and answers its id, the hash
//!   of its bytes; compiling the same bytes again costs nothing.
//! - `call(id, name, ...numbers)` calls an export with numbers, in a new
//!   instance, and answers what it returns.
//! - `run(id, { args, stdin, env })` runs a WASI program (`wasm32-wasip1`)
//!   to its end, with stdin given and stdout and stderr kept: the way to
//!   hand a module bytes and get bytes back. No files, no network, no clock
//!   beyond the time.
//!
//! - `keep(id, { file })` keeps an instance, for a module whose state is
//!   costly to make — a model read once: its `sluurp_init(ptr, len)` is
//!   handed the file's bytes (a model's weights only: `.gguf`, `.onnx`,
//!   `.safetensors`, `.bin`), and the instance stays for the calls after.
//!   The file may be an `https://` address (Hugging Face, a GitHub release):
//!   fetched once by each node into `<data>/models` and kept there.
//!   `ask(key, bytes)` hands its `sluurp_call(ptr, len)` bytes and answers
//!   the bytes it returns (both return `ptr << 32 | len`; memory from its
//!   `sluurp_alloc(len)`). Kept on each server by itself: a swarm's nodes
//!   each keep their own, made again when asked on a node without one.
//!
//! A module runs as long as it needs and has the memory WebAssembly gives
//! it (4 GB for wasm32): the sandbox is what keeps it to itself.

use crate::error::{Error, Result};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use wasmtime::{Engine, Linker, Module, Store, StoreLimits, StoreLimitsBuilder, Val, ValType};

const OUTPUT: usize = 16 * 1024 * 1024;

static ENGINE: LazyLock<Engine> = LazyLock::new(Engine::default);

static MODULES: LazyLock<Mutex<HashMap<String, Module>>> = LazyLock::new(Default::default);

/// An instance kept (`keep`).
struct Kept {
    store: Store<State>,
    instance: wasmtime::Instance,
}
/// The instances kept for a module and the file they were made with: one at first, more as calls come at once
/// (`askAll`), up to one per core, each made from the same file.
struct Pool {
    module: Module,
    file: std::sync::Arc<Vec<u8>>,
    instances: Mutex<Vec<std::sync::Arc<Mutex<Kept>>>>,
}
static KEPT: LazyLock<Mutex<HashMap<String, std::sync::Arc<Pool>>>> = LazyLock::new(Default::default);
/// The most instances a pool grows to: the cores, at most 8.
fn most() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(8)
}

/// A kept instance made: the module instantiated, its `sluurp_init` handed the file. What init said back.
fn made(m: &Module, file: &[u8]) -> Result<(Kept, String)> {
    let mut store = Store::new(&ENGINE, State { limits: StoreLimitsBuilder::new().instances(1).build(), wasi: Some(wasmtime_wasi::WasiCtxBuilder::new().build_p1()) });
    store.limiter(|s| &mut s.limits);
    let mut linker: Linker<State> = Linker::new(&ENGINE);
    wasmtime_wasi::p1::add_to_linker_sync(&mut linker, |s: &mut State| s.wasi.as_mut().expect("a WASI context")).map_err(|e| failed(format!("{e:#}")))?;
    let instance = linker.instantiate(&mut store, m).map_err(stopped)?;
    let mut kept = Kept { store, instance };
    let said = exchange(&mut kept, "sluurp_init", file)?;
    if said.first() == Some(&b'!') {
        return Err(failed(String::from_utf8_lossy(&said[1..])));
    }
    Ok((kept, String::from_utf8_lossy(&said).into_owned()))
}

impl Pool {
    /// The pool's instances, grown to `n` (at most `most()`), made side by side.
    fn grown(&self, n: usize) -> Result<Vec<std::sync::Arc<Mutex<Kept>>>> {
        let have = self.instances.lock().expect("instances").len();
        let want = n.clamp(1, most());
        if have < want {
            let more: Vec<Result<(Kept, String)>> =
                std::thread::scope(|s| (have..want).map(|_| s.spawn(|| made(&self.module, &self.file))).collect::<Vec<_>>().into_iter().map(|h| h.join().unwrap_or_else(|_| Err(failed("the module stopped")))).collect());
            let mut all = self.instances.lock().expect("instances");
            for m in more {
                all.push(std::sync::Arc::new(Mutex::new(m?.0)));
            }
        }
        Ok(self.instances.lock().expect("instances").clone())
    }

    /// One call on instance `i` of the pool (round it).
    fn ask(instances: &[std::sync::Arc<Mutex<Kept>>], i: usize, input: &[u8]) -> Result<Vec<u8>> {
        let mut kept = instances[i % instances.len()].lock().expect("a kept instance");
        let out = exchange(&mut kept, "sluurp_call", input)?;
        if out.first() == Some(&b'!') {
            return Err(failed(String::from_utf8_lossy(&out[1..])));
        }
        Ok(out)
    }
}
const KEPT_FILE: u64 = 2 * 1024 * 1024 * 1024;

/// Bytes into a kept instance's memory, by its `sluurp_alloc`.
fn put(k: &mut Kept, bytes: &[u8]) -> Result<(i32, i32)> {
    let alloc = k.instance.get_typed_func::<u32, u32>(&mut k.store, "sluurp_alloc").map_err(|_| failed("the module has no sluurp_alloc(len)"))?;
    let at = alloc.call(&mut k.store, bytes.len() as u32).map_err(stopped)?;
    let memory = k.instance.get_memory(&mut k.store, "memory").ok_or_else(|| failed("the module exports no memory"))?;
    memory.write(&mut k.store, at as usize, bytes).map_err(|e| failed(format!("{e}")))?;
    Ok((at as i32, bytes.len() as i32))
}

/// Call `name(ptr, len) -> ptr << 32 | len` with these bytes, and read what it answers.
fn exchange(k: &mut Kept, name: &str, bytes: &[u8]) -> Result<Vec<u8>> {
    let (at, len) = put(k, bytes)?;
    let f = k.instance.get_typed_func::<(i32, i32), u64>(&mut k.store, name).map_err(|_| failed(format!("the module has no {name}(ptr, len)")))?;
    let packed = f.call(&mut k.store, (at, len)).map_err(stopped)?;
    let (ptr, n) = ((packed >> 32) as usize, (packed & 0xffff_ffff) as usize);
    let memory = k.instance.get_memory(&mut k.store, "memory").ok_or_else(|| failed("the module exports no memory"))?;
    let mut out = vec![0u8; n];
    memory.read(&k.store, ptr, &mut out).map_err(|e| failed(format!("{e}")))?;
    Ok(out)
}

fn failed(e: impl std::fmt::Display) -> Error {
    Error::bad(format!("Sluurp.wasm: {e}"))
}

struct State {
    limits: StoreLimits,
    wasi: Option<wasmtime_wasi::p1::WasiP1Ctx>,
}

fn store(wasi: Option<wasmtime_wasi::p1::WasiP1Ctx>) -> Store<State> {
    let mut store = Store::new(&ENGINE, State { limits: StoreLimitsBuilder::new().instances(1).build(), wasi });
    store.limiter(|s| &mut s.limits);
    store
}

fn module(id: &str) -> Result<Module> {
    MODULES
        .lock()
        .expect("modules")
        .get(id)
        .cloned()
        .ok_or_else(|| failed(format!("no module {id:?}; compile it first")))
}

/// Why a module stopped: its own trap.
fn stopped(e: wasmtime::Error) -> Error {
    failed(format!("{e:#}"))
}

/// One `Sluurp.wasm` operation.
pub fn handle(op: &str, call: &Value, data: impl Fn(&str) -> Vec<u8>) -> Result<Value> {
    run(op, call, &data)
}

fn run(op: &str, call: &Value, data: &dyn Fn(&str) -> Vec<u8>) -> Result<Value> {
    match op {
        "wasm.compile" => {
            let bytes = data("data");
            let id = {
                use sha2::Digest;
                let hash = sha2::Sha256::digest(&bytes);
                hash.iter().take(12).map(|b| format!("{b:02x}")).collect::<String>()
            };
            if !MODULES.lock().expect("modules").contains_key(&id) {
                let made = Module::new(&ENGINE, &bytes).map_err(|e| failed(format!("{e:#}")))?;
                MODULES.lock().expect("modules").insert(id.clone(), made);
            }
            let m = module(&id)?;
            let exports: Vec<Value> = m.exports().map(|e| json!(e.name())).collect();
            Ok(json!({ "id": id, "exports": exports, "wasi": m.imports().any(|i| i.module().starts_with("wasi")) }))
        }
        "wasm.call" => {
            let m = module(call["id"].as_str().unwrap_or(""))?;
            let name = call["name"].as_str().unwrap_or("");
            let mut store = store(None);
            let instance = Linker::new(&ENGINE).instantiate(&mut store, &m).map_err(stopped)?;
            let f = instance.get_func(&mut store, name).ok_or_else(|| failed(format!("the module exports no function {name:?}")))?;
            let ty = f.ty(&store);
            let given = call["args"].as_array().cloned().unwrap_or_default();
            if given.len() != ty.params().len() {
                return Err(failed(format!("{name} takes {} arguments, not {}", ty.params().len(), given.len())));
            }
            let args: Vec<Val> = ty
                .params()
                .zip(&given)
                .map(|(t, v)| match t {
                    ValType::I32 => Ok(Val::I32(v.as_f64().unwrap_or(0.0) as i64 as i32)),
                    ValType::I64 => Ok(Val::I64(v.as_f64().unwrap_or(0.0) as i64)),
                    ValType::F32 => Ok(Val::F32((v.as_f64().unwrap_or(0.0) as f32).to_bits())),
                    ValType::F64 => Ok(Val::F64(v.as_f64().unwrap_or(0.0).to_bits())),
                    other => Err(failed(format!("{name} takes a {other}, which can't come from JavaScript here"))),
                })
                .collect::<Result<_>>()?;
            let mut results = vec![Val::I32(0); ty.results().len()];
            f.call(&mut store, &args, &mut results).map_err(stopped)?;
            let out: Vec<Value> = results
                .iter()
                .map(|r| match r {
                    Val::I32(v) => json!(v),
                    Val::I64(v) => json!(v),
                    Val::F32(v) => json!(f32::from_bits(*v)),
                    Val::F64(v) => json!(f64::from_bits(*v)),
                    _ => Value::Null,
                })
                .collect();
            Ok(match out.len() {
                0 => Value::Null,
                1 => out[0].clone(),
                _ => Value::Array(out),
            })
        }
        // WASI blocks on a runtime of its own, which can't start inside Tokio's: a thread of its own.
        "wasm.keep" | "wasm.ask" | "wasm.askAll" if tokio::runtime::Handle::try_current().is_ok() => {
            let call = call.clone();
            let data = data("data");
            std::thread::scope(|s| s.spawn(|| run(op, &call, &|_: &str| data.clone())).join()).map_err(|_| failed("the module stopped"))?
        }
        "wasm.keep" => {
            let id = call["id"].as_str().unwrap_or("").to_string();
            let file = call["file"].as_str().unwrap_or("").to_string();
            let key = format!("{id}:{file}");
            if KEPT.lock().expect("kept").contains_key(&key) {
                return Ok(json!({ "key": key }));
            }
            // By its address: fetched once into this node's models folder, named for the address.
            let fetched;
            let path = if file.starts_with("https://") {
                let name = file.rsplit('/').next().unwrap_or("model").split('?').next().unwrap_or("model").to_string();
                let tag = {
                    use sha2::Digest;
                    sha2::Sha256::digest(file.as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect::<String>()
                };
                fetched = crate::webapi::models_dir().join(format!("{tag}-{name}"));
                if !fetched.is_file() {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(|e| failed(e))?
                        .block_on(crate::webapi::download_public(&file, &fetched, KEPT_FILE))?;
                }
                fetched.as_path()
            } else {
                std::path::Path::new(&file)
            };
            let weights = path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["gguf", "onnx", "safetensors", "bin"].contains(&e.to_ascii_lowercase().as_str()));
            if !file.is_empty() && !weights {
                return Err(failed("keep reads a model's weights only: a .gguf, .onnx, .safetensors or .bin file"));
            }
            let bytes = if file.is_empty() {
                Vec::new()
            } else {
                let size = std::fs::metadata(path).map_err(|e| failed(format!("{file}: {e}")))?.len();
                if size > KEPT_FILE {
                    return Err(failed(format!("{file}: more than 2 GB")));
                }
                std::fs::read(path).map_err(|e| failed(format!("{file}: {e}")))?
            };
            let module = module(&id)?;
            let (kept, said) = made(&module, &bytes)?;
            let pool = Pool { module, file: std::sync::Arc::new(bytes), instances: Mutex::new(vec![std::sync::Arc::new(Mutex::new(kept))]) };
            KEPT.lock().expect("kept").insert(key.clone(), std::sync::Arc::new(pool));
            Ok(json!({ "key": key, "said": said }))
        }
        "wasm.ask" => {
            let key = call["key"].as_str().unwrap_or("");
            let pool = KEPT.lock().expect("kept").get(key).cloned().ok_or_else(|| failed(format!("nothing kept as {key:?}: keep it first")))?;
            let instances = pool.grown(1)?;
            let out = Pool::ask(&instances, 0, &data("data"))?;
            Ok(json!({ "data": data_encoding::BASE64.encode(&out) }))
        }
        // Several inputs at once, side by side on the pool's instances (one per core at most): their answers, in order.
        "wasm.askAll" => {
            let key = call["key"].as_str().unwrap_or("");
            let pool = KEPT.lock().expect("kept").get(key).cloned().ok_or_else(|| failed(format!("nothing kept as {key:?}: keep it first")))?;
            let inputs: Vec<Vec<u8>> = call["inputs"].as_array().into_iter().flatten().map(|v| data_encoding::BASE64.decode(v.as_str().unwrap_or("").as_bytes()).unwrap_or_default()).collect();
            let instances = pool.grown(inputs.len())?;
            let outs: Vec<Result<Vec<u8>>> = std::thread::scope(|s| {
                let lanes = instances.len();
                let handles: Vec<_> = (0..lanes)
                    .map(|lane| {
                        let (instances, inputs) = (&instances, &inputs);
                        s.spawn(move || (lane..inputs.len()).step_by(lanes).map(|i| (i, Pool::ask(instances, lane, &inputs[i]))).collect::<Vec<_>>())
                    })
                    .collect();
                let mut all: Vec<(usize, Result<Vec<u8>>)> = handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect();
                all.sort_by_key(|(i, _)| *i);
                all.into_iter().map(|(_, r)| r).collect()
            });
            let outs = outs.into_iter().collect::<Result<Vec<_>>>()?;
            Ok(json!({ "outputs": outs.iter().map(|o| data_encoding::BASE64.encode(o)).collect::<Vec<_>>() }))
        }
        // WASI's pipes block on a runtime of their own, which can't start inside Tokio's: a thread of its own.
        "wasm.run" if tokio::runtime::Handle::try_current().is_ok() => {
            let (call, stdin) = (call.clone(), data("stdin"));
            std::thread::scope(|s| s.spawn(|| run(op, &call, &|_: &str| stdin.clone())).join()).map_err(|_| failed("the module stopped"))?
        }
        "wasm.run" => {
            use wasmtime_wasi::p2::pipe::{MemoryInputPipe, MemoryOutputPipe};
            let m = module(call["id"].as_str().unwrap_or(""))?;
            let stdout = MemoryOutputPipe::new(OUTPUT);
            let stderr = MemoryOutputPipe::new(OUTPUT);
            let mut builder = wasmtime_wasi::WasiCtxBuilder::new();
            let mut args = vec!["main".to_string()];
            args.extend(call["args"].as_array().into_iter().flatten().map(|a| a.as_str().map(str::to_string).unwrap_or_else(|| a.to_string())));
            builder.args(&args).stdin(MemoryInputPipe::new(data("stdin"))).stdout(stdout.clone()).stderr(stderr.clone());
            if let Some(env) = call["env"].as_object() {
                for (k, v) in env {
                    builder.env(k, v.as_str().unwrap_or(""));
                }
            }
            let mut store = store(Some(builder.build_p1()));
            let mut linker: Linker<State> = Linker::new(&ENGINE);
            wasmtime_wasi::p1::add_to_linker_sync(&mut linker, |s: &mut State| s.wasi.as_mut().expect("a WASI context"))
                .map_err(|e| failed(format!("{e:#}")))?;
            let instance = linker.instantiate(&mut store, &m).map_err(stopped)?;
            let start = instance
                .get_typed_func::<(), ()>(&mut store, "_start")
                .map_err(|_| failed("the module is not a WASI program: it has no _start"))?;
            let code = match start.call(&mut store, ()) {
                Ok(()) => 0,
                Err(e) => match e.downcast_ref::<wasmtime_wasi::I32Exit>() {
                    Some(exit) => exit.0,
                    None => return Err(stopped(e)),
                },
            };
            drop(store);
            Ok(json!({
                "code": code,
                "stdout": data_encoding::BASE64.encode(&stdout.contents()),
                "stderr": data_encoding::BASE64.encode(&stderr.contents()),
            }))
        }
        _ => Err(Error::bad(format!("unknown operation {op}"))),
    }
}
