//! Embeddings made here, in Rust, from a GGUF model on disk: search by
//! meaning with nothing else installed — no LM Studio, no Ollama, no C++.
//!
//! An embeddings model is small and simple next to a chat model: an encoder
//! (BERT and its kin) read once over the text, its outputs averaged. What is
//! here is exactly that and no more:
//!
//! - GGUF, the file format llama.cpp and LM Studio use, read in one go;
//! - its weights as stored — F32, F16, Q8_0 and the K-quants Q4_K, Q5_K and
//!   Q6_K — turned back into numbers a row at a time, as each is multiplied,
//!   so memory is the file's size rather than four times it;
//! - BERT's WordPiece tokenizer, as llama.cpp stores it (a word starts with
//!   `▁`, the longest piece that fits is taken);
//! - `nomic-bert` (Nomic's embed-text: rotary positions, a gated feed-
//!   forward) and `bert` (MiniLM, BGE, E5: learnt positions, GELU);
//! - the mean of the token vectors, made unit length.
//!
//! Ported from llama.cpp's reference code (`ggml-quants.c`, `bert.cpp`,
//! `llama-vocab.cpp`, MIT), which the numbers have to agree with.

use std::collections::HashMap;
use std::path::Path;

#[cfg(feature = "parallel")]
use rayon::prelude::*;

/// Without threads (WebAssembly): the same calls, one after another.
#[cfg(not(feature = "parallel"))]
trait Serial: Iterator + Sized {
    fn into_par_iter(self) -> Self {
        self
    }
    fn map_init<T, R>(self, init: impl FnOnce() -> T, mut f: impl FnMut(&mut T, Self::Item) -> R) -> impl Iterator<Item = R> {
        let mut state = init();
        self.map(move |x| f(&mut state, x))
    }
}
#[cfg(not(feature = "parallel"))]
impl Serial for std::ops::Range<usize> {}

pub type Result<T> = std::result::Result<T, String>;

/* ------------------------------------------------------------------ GGUF */

#[derive(Clone, Debug)]
enum Meta {
    Int(i64),
    Float(f64),
    Bool(bool),
    Text(String),
    Texts(Vec<String>),
    Other,
}

struct Tensor {
    kind: u32,
    dims: Vec<usize>,
    offset: usize,
}

struct Gguf {
    data: Vec<u8>,
    meta: HashMap<String, Meta>,
    tensors: HashMap<String, Tensor>,
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.data.len()).ok_or("the file ends too soon")?;
        let out = &self.data[self.at..end];
        self.at = end;
        Ok(out)
    }
    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn text(&mut self) -> Result<String> {
        let n = self.u64()? as usize;
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    fn scalar(&mut self, kind: u32) -> Result<Meta> {
        Ok(match kind {
            0 => Meta::Int(self.take(1)?[0] as i64),
            1 => Meta::Int(self.take(1)?[0] as i8 as i64),
            2 => Meta::Int(u16::from_le_bytes(self.take(2)?.try_into().unwrap()) as i64),
            3 => Meta::Int(i16::from_le_bytes(self.take(2)?.try_into().unwrap()) as i64),
            4 => Meta::Int(self.u32()? as i64),
            5 => Meta::Int(self.u32()? as i32 as i64),
            6 => Meta::Float(f32::from_le_bytes(self.take(4)?.try_into().unwrap()) as f64),
            7 => Meta::Bool(self.take(1)?[0] != 0),
            8 => Meta::Text(self.text()?),
            10 => Meta::Int(self.u64()? as i64),
            11 => Meta::Int(self.u64()? as i64),
            12 => Meta::Float(f64::from_le_bytes(self.take(8)?.try_into().unwrap())),
            _ => return Err(format!("unknown value type {kind}")),
        })
    }
    fn value(&mut self, kind: u32) -> Result<Meta> {
        if kind != 9 {
            return self.scalar(kind);
        }
        let inner = self.u32()?;
        let n = self.u64()? as usize;
        if inner == 8 {
            return (0..n).map(|_| self.text()).collect::<Result<Vec<_>>>().map(Meta::Texts);
        }
        for _ in 0..n {
            self.scalar(inner)?;
        }
        Ok(Meta::Other)
    }
}

impl Gguf {
    fn parse(data: Vec<u8>) -> Result<Gguf> {
        let mut r = Reader { data: &data, at: 0 };
        if r.take(4)? != b"GGUF" {
            return Err("not a GGUF file".into());
        }
        let version = r.u32()?;
        if version < 2 {
            return Err(format!("GGUF version {version} is too old"));
        }
        let (n_tensors, n_meta) = (r.u64()? as usize, r.u64()? as usize);
        let mut meta = HashMap::new();
        for _ in 0..n_meta {
            let key = r.text()?;
            let kind = r.u32()?;
            meta.insert(key, r.value(kind)?);
        }
        let mut infos = Vec::new();
        for _ in 0..n_tensors {
            let name = r.text()?;
            let n_dims = r.u32()? as usize;
            let dims = (0..n_dims).map(|_| r.u64().map(|d| d as usize)).collect::<Result<Vec<_>>>()?;
            let kind = r.u32()?;
            let offset = r.u64()? as usize;
            infos.push((name, Tensor { kind, dims, offset }));
        }
        let align = match meta.get("general.alignment") {
            Some(Meta::Int(a)) if *a > 0 => *a as usize,
            _ => 32,
        };
        let base = r.at.div_ceil(align) * align;
        let tensors = infos
            .into_iter()
            .map(|(name, mut t)| {
                t.offset += base;
                (name, t)
            })
            .collect();
        Ok(Gguf { data, meta, tensors })
    }

    fn int(&self, key: &str) -> Option<i64> {
        match self.meta.get(key)? {
            Meta::Int(i) => Some(*i),
            _ => None,
        }
    }
    fn float(&self, key: &str) -> Option<f64> {
        match self.meta.get(key)? {
            Meta::Float(f) => Some(*f),
            Meta::Int(i) => Some(*i as f64),
            _ => None,
        }
    }
    fn text(&self, key: &str) -> Option<&str> {
        match self.meta.get(key)? {
            Meta::Text(s) => Some(s),
            _ => None,
        }
    }
    fn flag(&self, key: &str) -> Option<bool> {
        match self.meta.get(key)? {
            Meta::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

/* ------------------------------------------------------ numbers from bytes */

fn f16(bits: u16) -> f32 {
    let sign = ((bits >> 15) as u32) << 31;
    let exp = ((bits >> 10) & 0x1f) as u32;
    let mant = (bits & 0x3ff) as u32;
    let out = if exp == 0 {
        if mant == 0 {
            sign
        } else {
            // Subnormal: normalise it.
            let mut e = 127 - 15 + 1;
            let mut m = mant;
            while m & 0x400 == 0 {
                m <<= 1;
                e -= 1;
            }
            sign | ((e as u32) << 23) | ((m & 0x3ff) << 13)
        }
    } else if exp == 31 {
        sign | 0x7f80_0000 | (mant << 13)
    } else {
        sign | ((exp + 127 - 15) << 23) | (mant << 13)
    };
    f32::from_bits(out)
}

fn half(b: &[u8]) -> f32 {
    f16(u16::from_le_bytes([b[0], b[1]]))
}

const QK_K: usize = 256;

/// Bytes a row of `n` values takes, stored as `kind`.
fn row_bytes(kind: u32, n: usize) -> Result<usize> {
    Ok(match kind {
        0 => n * 4,
        1 => n * 2,
        8 => n / 32 * 34,
        12 => n / QK_K * 144,
        13 => n / QK_K * 176,
        14 => n / QK_K * 210,
        other => return Err(format!("weights stored as type {other}, which is not read here yet")),
    })
}

fn scale_min_k4(j: usize, q: &[u8]) -> (u8, u8) {
    if j < 4 {
        (q[j] & 63, q[j + 4] & 63)
    } else {
        ((q[j + 4] & 0xF) | ((q[j - 4] >> 6) << 4), (q[j + 4] >> 4) | ((q[j] >> 6) << 4))
    }
}

/// One row's values, from its bytes.
fn dequantize(kind: u32, src: &[u8], out: &mut [f32]) {
    match kind {
        0 => {
            for (o, b) in out.iter_mut().zip(src.chunks_exact(4)) {
                *o = f32::from_le_bytes(b.try_into().unwrap());
            }
        }
        1 => {
            for (o, b) in out.iter_mut().zip(src.chunks_exact(2)) {
                *o = half(b);
            }
        }
        8 => {
            for (block, y) in src.chunks_exact(34).zip(out.chunks_exact_mut(32)) {
                let d = half(&block[0..2]);
                for (o, q) in y.iter_mut().zip(&block[2..34]) {
                    *o = d * (*q as i8) as f32;
                }
            }
        }
        12 => {
            for (b, y) in src.chunks_exact(144).zip(out.chunks_exact_mut(QK_K)) {
                let (d, min) = (half(&b[0..2]), half(&b[2..4]));
                let scales = &b[4..16];
                let mut q = &b[16..144];
                let mut y = &mut y[..];
                for is in (0..8).step_by(2) {
                    let (sc1, m1) = scale_min_k4(is, scales);
                    let (sc2, m2) = scale_min_k4(is + 1, scales);
                    let (d1, m1, d2, m2) = (d * sc1 as f32, min * m1 as f32, d * sc2 as f32, min * m2 as f32);
                    for l in 0..32 {
                        y[l] = d1 * (q[l] & 0xF) as f32 - m1;
                        y[l + 32] = d2 * (q[l] >> 4) as f32 - m2;
                    }
                    q = &q[32..];
                    y = &mut y[64..];
                }
            }
        }
        13 => {
            for (b, y) in src.chunks_exact(176).zip(out.chunks_exact_mut(QK_K)) {
                let (d, min) = (half(&b[0..2]), half(&b[2..4]));
                let scales = &b[4..16];
                let qh = &b[16..48];
                let mut ql = &b[48..176];
                let mut y = &mut y[..];
                let (mut u1, mut u2) = (1u8, 2u8);
                for is in (0..8).step_by(2) {
                    let (sc1, m1) = scale_min_k4(is, scales);
                    let (sc2, m2) = scale_min_k4(is + 1, scales);
                    let (d1, m1, d2, m2) = (d * sc1 as f32, min * m1 as f32, d * sc2 as f32, min * m2 as f32);
                    for l in 0..32 {
                        y[l] = d1 * ((ql[l] & 0xF) as f32 + if qh[l] & u1 != 0 { 16.0 } else { 0.0 }) - m1;
                        y[l + 32] = d2 * ((ql[l] >> 4) as f32 + if qh[l] & u2 != 0 { 16.0 } else { 0.0 }) - m2;
                    }
                    ql = &ql[32..];
                    y = &mut y[64..];
                    u1 <<= 2;
                    u2 <<= 2;
                }
            }
        }
        14 => {
            for (b, y) in src.chunks_exact(210).zip(out.chunks_exact_mut(QK_K)) {
                let d = half(&b[208..210]);
                let (mut ql, mut qh, mut sc) = (&b[0..128], &b[128..192], &b[192..208]);
                let mut y = &mut y[..];
                for _ in 0..2 {
                    for l in 0..32 {
                        let is = l / 16;
                        let q1 = ((ql[l] & 0xF) | ((qh[l] & 3) << 4)) as i32 - 32;
                        let q2 = ((ql[l + 32] & 0xF) | (((qh[l] >> 2) & 3) << 4)) as i32 - 32;
                        let q3 = ((ql[l] >> 4) | (((qh[l] >> 4) & 3) << 4)) as i32 - 32;
                        let q4 = ((ql[l + 32] >> 4) | (((qh[l] >> 6) & 3) << 4)) as i32 - 32;
                        y[l] = d * (sc[is] as i8) as f32 * q1 as f32;
                        y[l + 32] = d * (sc[is + 2] as i8) as f32 * q2 as f32;
                        y[l + 64] = d * (sc[is + 4] as i8) as f32 * q3 as f32;
                        y[l + 96] = d * (sc[is + 6] as i8) as f32 * q4 as f32;
                    }
                    y = &mut y[128..];
                    ql = &ql[64..];
                    qh = &qh[32..];
                    sc = &sc[8..];
                }
            }
        }
        _ => unreachable!("checked by row_bytes"),
    }
}

/// A weight matrix as stored: `rows` rows of `cols` values each (GGUF's
/// `[cols, rows]`), read a row at a time.
struct Matrix<'a> {
    kind: u32,
    rows: usize,
    cols: usize,
    stride: usize,
    bytes: &'a [u8],
}

impl<'a> Matrix<'a> {
    fn of(g: &'a Gguf, name: &str) -> Result<Matrix<'a>> {
        let t = g.tensors.get(name).ok_or_else(|| format!("the model has no {name}"))?;
        let cols = t.dims[0];
        let rows = t.dims.get(1).copied().unwrap_or(1);
        let stride = row_bytes(t.kind, cols)?;
        let bytes = g.data.get(t.offset..t.offset + stride * rows).ok_or_else(|| format!("{name} runs past the end of the file"))?;
        Ok(Matrix { kind: t.kind, rows, cols, stride, bytes })
    }
    fn row(&self, i: usize, out: &mut [f32]) {
        dequantize(self.kind, &self.bytes[i * self.stride..(i + 1) * self.stride], out);
    }
    fn vector(&self) -> Vec<f32> {
        let mut out = vec![0.0; self.cols * self.rows];
        for r in 0..self.rows {
            self.row(r, &mut out[r * self.cols..(r + 1) * self.cols]);
        }
        out
    }
    /// `x` (`n` rows of `cols`) times this matrix's transpose: `n` rows of
    /// `rows`. Each weight row is read once and met with every token.
    fn apply(&self, x: &[f32], n: usize) -> Vec<f32> {
        let cols = self.cols;
        let out_cols: Vec<Vec<f32>> = (0..self.rows)
            .into_par_iter()
            .map_init(
                || vec![0f32; cols],
                |w, r| {
                    self.row(r, w);
                    (0..n).map(|t| dot(w, &x[t * cols..(t + 1) * cols])).collect()
                },
            )
            .collect();
        let mut y = vec![0f32; n * self.rows];
        for (r, column) in out_cols.iter().enumerate() {
            for t in 0..n {
                y[t * self.rows + r] = column[t];
            }
        }
        y
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    // Eight running sums, which the compiler turns into vector instructions.
    let mut acc = [0f32; 8];
    let chunks = a.len() / 8;
    for i in 0..chunks {
        for j in 0..8 {
            acc[j] += a[i * 8 + j] * b[i * 8 + j];
        }
    }
    let mut sum: f32 = acc.iter().sum();
    for i in chunks * 8..a.len() {
        sum += a[i] * b[i];
    }
    sum
}

/* ------------------------------------------------------------- tokenizer */

struct Vocab {
    ids: HashMap<String, u32>,
    longest: usize,
    unknown: u32,
    cls: u32,
    sep: u32,
}

impl Vocab {
    fn of(g: &Gguf) -> Result<Vocab> {
        let Some(Meta::Texts(tokens)) = g.meta.get("tokenizer.ggml.tokens") else {
            return Err("the model has no vocabulary".into());
        };
        if g.text("tokenizer.ggml.model") != Some("bert") {
            return Err(format!("a {} tokenizer, where WordPiece (bert) is read", g.text("tokenizer.ggml.model").unwrap_or("missing")));
        }
        let longest = tokens.iter().map(|t| t.len()).max().unwrap_or(1);
        let ids = tokens.iter().enumerate().map(|(i, t)| (t.clone(), i as u32)).collect();
        let id = |key: &str, default: u32| g.int(key).map(|i| i as u32).unwrap_or(default);
        Ok(Vocab {
            ids,
            longest,
            unknown: id("tokenizer.ggml.unknown_token_id", 100),
            cls: id("tokenizer.ggml.bos_token_id", 101),
            sep: id("tokenizer.ggml.seperator_token_id", id("tokenizer.ggml.eos_token_id", 102)),
        })
    }

    /// Lower case, accents off, split on white space; each punctuation mark
    /// a word of its own — as BERT's tokenizer, and llama.cpp's, have it.
    fn words(text: &str) -> Vec<String> {
        use unicode_normalization::UnicodeNormalization;
        use unicode_normalization::char::is_combining_mark;
        let mut words = vec![String::new()];
        for c in text.nfd() {
            if c.is_whitespace() {
                if !words.last().unwrap().is_empty() {
                    words.push(String::new());
                }
                continue;
            }
            if c == '\0' || c == '\u{FFFD}' || c.is_control() || is_combining_mark(c) {
                continue;
            }
            let chinese = matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x20000..=0x2A6DF | 0x2A700..=0x2B73F | 0x2B740..=0x2B81F | 0x2B920..=0x2CEAF | 0xF900..=0xFAFF | 0x2F800..=0x2FA1F);
            if c.is_ascii_punctuation() || (!c.is_ascii() && is_punctuation(c)) || chinese {
                if !words.last().unwrap().is_empty() {
                    words.push(String::new());
                }
                words.last_mut().unwrap().extend(c.to_lowercase());
                words.push(String::new());
            } else {
                words.last_mut().unwrap().extend(c.to_lowercase());
            }
        }
        if words.last().is_some_and(|w| w.is_empty()) {
            words.pop();
        }
        words
    }

    /// The tokens, `[CLS]` first and `[SEP]` last, at most `limit`.
    fn tokenize(&self, text: &str, limit: usize) -> Vec<u32> {
        let mut out = vec![self.cls];
        for word in Self::words(text) {
            let word = format!("\u{2581}{word}");
            let chars: Vec<(usize, char)> = word.char_indices().collect();
            let start = out.len();
            let mut i = 0;
            let mut found_all = true;
            while i < chars.len() {
                let mut matched = None;
                let mut j = chars.len();
                while j > i {
                    let from = chars[i].0;
                    let to = if j == chars.len() { word.len() } else { chars[j].0 };
                    if to - from <= self.longest
                        && let Some(&id) = self.ids.get(&word[from..to])
                    {
                        matched = Some((id, j));
                        break;
                    }
                    j -= 1;
                }
                match matched {
                    Some((id, next)) => {
                        out.push(id);
                        i = next;
                    }
                    None => {
                        found_all = false;
                        break;
                    }
                }
            }
            if !found_all {
                out.truncate(start);
            }
            if out.len() == start {
                out.push(self.unknown);
            }
            if out.len() >= limit - 1 {
                out.truncate(limit - 1);
                break;
            }
        }
        out.push(self.sep);
        out
    }
}

/// Punctuation outside ASCII, as Unicode classes it (general category P*).
fn is_punctuation(c: char) -> bool {
    matches!(c, '\u{2010}'..='\u{2027}' | '\u{2030}'..='\u{205E}' | '\u{3001}'..='\u{3003}' | '\u{3008}'..='\u{3011}' | '\u{00A1}' | '\u{00A7}' | '\u{00AB}' | '\u{00B6}' | '\u{00B7}' | '\u{00BB}' | '\u{00BF}')
}

/* ----------------------------------------------------------------- model */

struct Layer<'a> {
    qkv: Option<Matrix<'a>>,
    q: Option<(Matrix<'a>, Vec<f32>)>,
    k: Option<(Matrix<'a>, Vec<f32>)>,
    v: Option<(Matrix<'a>, Vec<f32>)>,
    out: Matrix<'a>,
    out_bias: Option<Vec<f32>>,
    attn_norm: (Vec<f32>, Vec<f32>),
    up: Matrix<'a>,
    up_bias: Option<Vec<f32>>,
    gate: Option<Matrix<'a>>,
    down: Matrix<'a>,
    down_bias: Option<Vec<f32>>,
    out_norm: (Vec<f32>, Vec<f32>),
}

/// An embeddings model, read and ready.
pub struct Embedder {
    gguf: Gguf,
    vocab: Vocab,
    arch: String,
    dim: usize,
    heads: usize,
    layers: usize,
    context: usize,
    eps: f32,
    rope_base: f32,
    name: String,
}

impl Embedder {
    /// The model in a GGUF file: `nomic-bert` or `bert`, as an embeddings
    /// model is in that format.
    pub fn open(path: &Path) -> Result<Embedder> {
        Embedder::from_bytes(std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?)
    }

    /// The model in a GGUF file's bytes, already read.
    pub fn from_bytes(data: Vec<u8>) -> Result<Embedder> {
        let gguf = Gguf::parse(data)?;
        let arch = gguf.text("general.architecture").unwrap_or("").to_string();
        if !matches!(arch.as_str(), "nomic-bert" | "bert") {
            return Err(format!("a {arch} model, where an embeddings model (nomic-bert or bert) is read"));
        }
        if gguf.flag(&format!("{arch}.attention.causal")) == Some(true) {
            return Err("a model that reads one way, which does not make embeddings".into());
        }
        let key = |k: &str| format!("{arch}.{k}");
        let dim = gguf.int(&key("embedding_length")).ok_or("no embedding length")? as usize;
        let heads = gguf.int(&key("attention.head_count")).ok_or("no head count")? as usize;
        let layers = gguf.int(&key("block_count")).ok_or("no layer count")? as usize;
        let context = gguf.int(&key("context_length")).unwrap_or(512).min(2048) as usize;
        let eps = gguf.float(&key("attention.layer_norm_epsilon")).unwrap_or(1e-12) as f32;
        let rope_base = gguf.float(&key("rope.freq_base")).unwrap_or(10000.0) as f32;
        let vocab = Vocab::of(&gguf)?;
        let name = gguf.text("general.name").unwrap_or("").to_string();
        let model = Embedder { gguf, vocab, arch, dim, heads, layers, context, eps, rope_base, name };
        // Every tensor there and readable, now rather than at the first text.
        for i in 0..model.layers {
            model.layer(i)?;
        }
        Ok(model)
    }

    pub fn dim(&self) -> usize {
        self.dim
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    fn vector(&self, name: &str) -> Result<Vec<f32>> {
        Ok(Matrix::of(&self.gguf, name)?.vector())
    }
    fn maybe(&self, name: &str) -> Option<Vec<f32>> {
        self.gguf.tensors.contains_key(name).then(|| self.vector(name).ok()).flatten()
    }
    fn norm(&self, name: &str) -> Result<(Vec<f32>, Vec<f32>)> {
        Ok((self.vector(&format!("{name}.weight"))?, self.vector(&format!("{name}.bias"))?))
    }

    fn layer(&self, i: usize) -> Result<Layer<'_>> {
        let g = &self.gguf;
        let n = |part: &str| format!("blk.{i}.{part}");
        let projection = |part: &str| -> Result<Option<(Matrix<'_>, Vec<f32>)>> {
            if !g.tensors.contains_key(&n(&format!("{part}.weight"))) {
                return Ok(None);
            }
            let m = Matrix::of(g, &n(&format!("{part}.weight")))?;
            let bias = self.maybe(&n(&format!("{part}.bias"))).unwrap_or_else(|| vec![0.0; m.rows]);
            Ok(Some((m, bias)))
        };
        let qkv = if g.tensors.contains_key(&n("attn_qkv.weight")) { Some(Matrix::of(g, &n("attn_qkv.weight"))?) } else { None };
        let (q, k, v) = (projection("attn_q")?, projection("attn_k")?, projection("attn_v")?);
        if qkv.is_none() && (q.is_none() || k.is_none() || v.is_none()) {
            return Err(format!("layer {i} has no attention weights"));
        }
        Ok(Layer {
            qkv,
            q,
            k,
            v,
            out: Matrix::of(g, &n("attn_output.weight"))?,
            out_bias: self.maybe(&n("attn_output.bias")),
            attn_norm: self.norm(&n("attn_output_norm"))?,
            up: Matrix::of(g, &n("ffn_up.weight"))?,
            up_bias: self.maybe(&n("ffn_up.bias")),
            gate: g.tensors.contains_key(&n("ffn_gate.weight")).then(|| Matrix::of(g, &n("ffn_gate.weight"))).transpose()?,
            down: Matrix::of(g, &n("ffn_down.weight"))?,
            down_bias: self.maybe(&n("ffn_down.bias")),
            out_norm: self.norm(&n("layer_output_norm"))?,
        })
    }

    /// The text's vector: unit length, `dim()` long.
    pub fn embed(&self, text: &str) -> Result<Vec<f32>> {
        let tokens = self.vocab.tokenize(text, self.context);
        let n = tokens.len();
        let d = self.dim;

        // Each token's own vector, the first token type's added, positions
        // too for a BERT (Nomic's are rotated in, in each layer), normed.
        let embd = Matrix::of(&self.gguf, "token_embd.weight")?;
        let types = self.maybe("token_types.weight");
        let positions = if self.arch == "bert" { Some(Matrix::of(&self.gguf, "position_embd.weight")?) } else { None };
        let mut x = vec![0f32; n * d];
        let mut row = vec![0f32; d];
        for (t, &id) in tokens.iter().enumerate() {
            let at = &mut x[t * d..(t + 1) * d];
            embd.row(id as usize, at);
            if let Some(types) = &types {
                for (a, b) in at.iter_mut().zip(&types[..d]) {
                    *a += b;
                }
            }
            if let Some(p) = &positions {
                p.row(t, &mut row);
                for (a, b) in at.iter_mut().zip(&row) {
                    *a += b;
                }
            }
        }
        let (w, b) = self.norm("token_embd_norm")?;
        layer_norm(&mut x, d, &w, &b, self.eps);

        for i in 0..self.layers {
            x = self.layer_forward(&self.layer(i)?, x, n)?;
        }

        // Mean of the tokens, unit length.
        let mut out = vec![0f32; d];
        for t in 0..n {
            for (o, v) in out.iter_mut().zip(&x[t * d..(t + 1) * d]) {
                *o += v;
            }
        }
        let norm = out.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-12);
        out.iter_mut().for_each(|v| *v /= norm);
        Ok(out)
    }

    fn layer_forward(&self, l: &Layer<'_>, x: Vec<f32>, n: usize) -> Result<Vec<f32>> {
        let d = self.dim;
        let head = d / self.heads;
        let (mut q, mut k, v) = match &l.qkv {
            Some(qkv) => {
                let all = qkv.apply(&x, n);
                let (mut q, mut k, mut v) = (vec![0f32; n * d], vec![0f32; n * d], vec![0f32; n * d]);
                for t in 0..n {
                    let r = &all[t * 3 * d..(t + 1) * 3 * d];
                    q[t * d..(t + 1) * d].copy_from_slice(&r[..d]);
                    k[t * d..(t + 1) * d].copy_from_slice(&r[d..2 * d]);
                    v[t * d..(t + 1) * d].copy_from_slice(&r[2 * d..]);
                }
                (q, k, v)
            }
            None => {
                let with_bias = |(m, bias): &(Matrix<'_>, Vec<f32>)| {
                    let mut y = m.apply(&x, n);
                    add_bias(&mut y, bias);
                    y
                };
                (with_bias(l.q.as_ref().unwrap()), with_bias(l.k.as_ref().unwrap()), with_bias(l.v.as_ref().unwrap()))
            }
        };
        if self.arch == "nomic-bert" {
            rope(&mut q, n, self.heads, head, self.rope_base);
            rope(&mut k, n, self.heads, head, self.rope_base);
        }

        // Every token attends to every other, a head at a time.
        let scale = 1.0 / (head as f32).sqrt();
        let mut attended = vec![0f32; n * d];
        let per_head: Vec<Vec<f32>> = (0..self.heads)
            .into_par_iter()
            .map(|h| {
                let mut out = vec![0f32; n * head];
                let mut weights = vec![0f32; n];
                for i in 0..n {
                    let qi = &q[i * d + h * head..i * d + (h + 1) * head];
                    let mut most = f32::MIN;
                    for j in 0..n {
                        let s = dot(qi, &k[j * d + h * head..j * d + (h + 1) * head]) * scale;
                        weights[j] = s;
                        most = most.max(s);
                    }
                    let mut total = 0.0;
                    for w in weights.iter_mut() {
                        *w = (*w - most).exp();
                        total += *w;
                    }
                    let o = &mut out[i * head..(i + 1) * head];
                    for j in 0..n {
                        let w = weights[j] / total;
                        for (a, b) in o.iter_mut().zip(&v[j * d + h * head..j * d + (h + 1) * head]) {
                            *a += w * b;
                        }
                    }
                }
                out
            })
            .collect();
        for (h, out) in per_head.iter().enumerate() {
            for i in 0..n {
                attended[i * d + h * head..i * d + (h + 1) * head].copy_from_slice(&out[i * head..(i + 1) * head]);
            }
        }
        let mut y = l.out.apply(&attended, n);
        if let Some(bias) = &l.out_bias {
            add_bias(&mut y, bias);
        }
        for (a, b) in y.iter_mut().zip(&x) {
            *a += b;
        }
        layer_norm(&mut y, d, &l.attn_norm.0, &l.attn_norm.1, self.eps);

        // The feed-forward: gated with SiLU (Nomic), or GELU (BERT).
        let mut up = l.up.apply(&y, n);
        if let Some(bias) = &l.up_bias {
            add_bias(&mut up, bias);
        }
        match &l.gate {
            Some(gate) => {
                let g = gate.apply(&y, n);
                for (u, g) in up.iter_mut().zip(&g) {
                    *u *= g / (1.0 + (-g).exp());
                }
            }
            None => {
                for u in up.iter_mut() {
                    *u = 0.5 * *u * (1.0 + (0.797_884_6 * (*u + 0.044_715 * *u * *u * *u)).tanh());
                }
            }
        }
        let mut z = l.down.apply(&up, n);
        if let Some(bias) = &l.down_bias {
            add_bias(&mut z, bias);
        }
        for (a, b) in z.iter_mut().zip(&y) {
            *a += b;
        }
        layer_norm(&mut z, d, &l.out_norm.0, &l.out_norm.1, self.eps);
        Ok(z)
    }
}

fn add_bias(y: &mut [f32], bias: &[f32]) {
    for row in y.chunks_exact_mut(bias.len()) {
        for (a, b) in row.iter_mut().zip(bias) {
            *a += b;
        }
    }
}

fn layer_norm(x: &mut [f32], d: usize, w: &[f32], b: &[f32], eps: f32) {
    for row in x.chunks_exact_mut(d) {
        let mean = row.iter().sum::<f32>() / d as f32;
        let var = row.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / d as f32;
        let inv = 1.0 / (var + eps).sqrt();
        for (i, v) in row.iter_mut().enumerate() {
            *v = (*v - mean) * inv * w[i] + b[i];
        }
    }
}

/// Rotary positions, NeoX style: a value paired with the one half a head on.
fn rope(x: &mut [f32], n: usize, heads: usize, head: usize, base: f32) {
    let half = head / 2;
    for t in 0..n {
        for h in 0..heads {
            let at = &mut x[(t * heads + h) * head..(t * heads + h + 1) * head];
            for i in 0..half {
                let theta = t as f32 * base.powf(-2.0 * i as f32 / head as f32);
                let (sin, cos) = theta.sin_cos();
                let (a, b) = (at[i], at[i + half]);
                at[i] = a * cos - b * sin;
                at[i + half] = a * sin + b * cos;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_precision_reads_as_it_should() {
        assert_eq!(f16(0x3C00), 1.0);
        assert_eq!(f16(0xC000), -2.0);
        assert_eq!(f16(0x0000), 0.0);
        assert!((f16(0x0001) - 5.960_464_5e-8).abs() < 1e-12, "the smallest subnormal");
    }

    #[test]
    fn words_are_split_as_bert_splits_them() {
        assert_eq!(Vocab::words("Café, déjà-vu!  Hello"), vec!["cafe", ",", "deja", "-", "vu", "!", "hello"]);
    }

    /// The Nomic model LM Studio ships, when this machine has it: what is
    /// near in meaning comes out nearer than what is not.
    #[test]
    fn a_real_model_puts_near_things_near() {
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(std::path::PathBuf::from);
        let Some(path) = home
            .map(|h| h.join(".lmstudio/.internal/bundled-models/nomic-ai/nomic-embed-text-v1.5-GGUF/nomic-embed-text-v1.5.Q4_K_M.gguf"))
            .filter(|p| p.exists())
        else {
            return;
        };
        let model = Embedder::open(&path).unwrap();
        assert_eq!(model.dim(), 768);
        let e = |t: &str| model.embed(&format!("search_document: {t}")).unwrap();
        let q = model.embed("search_query: a school trip to see dinosaur bones").unwrap();
        let cos = |a: &[f32], b: &[f32]| dot(a, b);
        let trip = cos(&q, &e("Museum trip for class 4B to the natural history museum on Friday."));
        let tax = cos(&q, &e("The quarterly VAT return is due at the end of the month."));
        assert!(trip > tax + 0.1, "near {trip}, far {tax}");
    }
}
