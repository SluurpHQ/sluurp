//! sluurp-embed for `Sluurp.wasm.keep`: the model read once (`sluurp_init` with the GGUF file's bytes), then each
//! `sluurp_call` with texts, one a line, answered with their vectors as little-endian f32s, one after another.
//! An error is answered as `!` and its words.

use std::cell::RefCell;

thread_local! {
    static MODEL: RefCell<Option<sluurp_embed::Embedder>> = const { RefCell::new(None) };
    static OUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Room for `len` bytes, for the host to write into.
#[unsafe(no_mangle)]
pub extern "C" fn sluurp_alloc(len: u32) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len as usize);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

fn answer(bytes: Vec<u8>) -> u64 {
    OUT.with(|o| {
        *o.borrow_mut() = bytes;
        let o = o.borrow();
        ((o.as_ptr() as u64) << 32) | o.len() as u64
    })
}

/// The model's file, its bytes handed over (taken: they are the model's now).
#[unsafe(no_mangle)]
pub extern "C" fn sluurp_init(ptr: *mut u8, len: u32) -> u64 {
    let data = unsafe { Vec::from_raw_parts(ptr, len as usize, len as usize) };
    match sluurp_embed::Embedder::from_bytes(data) {
        Ok(m) => {
            let said = format!("{}\n{}", m.name(), m.dim());
            MODEL.with(|cell| *cell.borrow_mut() = Some(m));
            answer(said.into_bytes())
        }
        Err(e) => answer(format!("!{e}").into_bytes()),
    }
}

/// Texts, one a line, as vectors.
#[unsafe(no_mangle)]
pub extern "C" fn sluurp_call(ptr: *mut u8, len: u32) -> u64 {
    let input = unsafe { Vec::from_raw_parts(ptr, len as usize, len as usize) };
    let text = String::from_utf8_lossy(&input);
    MODEL.with(|cell| {
        let cell = cell.borrow();
        let Some(m) = cell.as_ref() else { return answer(b"!no model: init first".to_vec()) };
        let mut out = Vec::new();
        for line in text.split('\n') {
            match m.embed(line) {
                Ok(v) => v.iter().for_each(|x| out.extend_from_slice(&x.to_le_bytes())),
                Err(e) => return answer(format!("!{e}").into_bytes()),
            }
        }
        answer(out)
    })
}
