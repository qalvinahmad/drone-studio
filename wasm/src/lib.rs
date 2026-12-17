//! The viewer's evaluator: the same `show-core` code the engine uses,
//! compiled to WebAssembly. Plain C ABI, no bindings generator.
//!
//! JS: `alloc(len)` -> write show bytes -> `load(ptr, len)` returns drone
//! count (or -1, then `error()`); each frame `fill(t)` then read `positions()`
//! (n*3 f32) and `colors()` (n*3 u8).

use show_core::{Source, codec};
use std::cell::RefCell;

struct State {
    src: Option<Source>,
    pos: Vec<f32>,
    col: Vec<u8>,
    err: Vec<u8>,
}

thread_local! {
    static S: RefCell<State> = const { RefCell::new(State { src: None, pos: Vec::new(), col: Vec::new(), err: Vec::new() }) };
}

#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// Takes ownership of the buffer from `alloc`.
#[unsafe(no_mangle)]
pub extern "C" fn load(ptr: *mut u8, len: usize) -> i32 {
    let bytes = unsafe { Vec::from_raw_parts(ptr, len, len) };
    S.with_borrow_mut(|s| match codec::decode(&bytes) {
        Ok(src) => {
            let n = src.n();
            s.pos = vec![0.0; n * 3];
            s.col = vec![0; n * 3];
            s.src = Some(src);
            n as i32
        }
        Err(e) => {
            s.err = e.into_bytes();
            s.src = None;
            -1
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn duration() -> f64 {
    S.with_borrow(|s| s.src.as_ref().map_or(0.0, |x| x.duration()))
}

#[unsafe(no_mangle)]
pub extern "C" fn fill(t: f64) {
    S.with_borrow_mut(|s| {
        let State { src, pos, col, .. } = s;
        if let Some(src) = src {
            src.fill(t, pos, col);
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn positions() -> *const f32 {
    S.with_borrow(|s| s.pos.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn colors() -> *const u8 {
    S.with_borrow(|s| s.col.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn error_ptr() -> *const u8 {
    S.with_borrow(|s| s.err.as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn error_len() -> usize {
    S.with_borrow(|s| s.err.len())
}

/// Colour of one drone at `t` as 0xRRGGBB, or 0 outside the show.
#[unsafe(no_mangle)]
pub extern "C" fn color_of(t: f64, d: usize) -> u32 {
    S.with_borrow(|s| match &s.src {
        Some(src) if d < src.n() => {
            let c = src.color(t, d);
            (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32
        }
        _ => 0,
    })
}
