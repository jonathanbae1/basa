//! Core mapping and lookups compiled to WebAssembly for the editor bundle.
//!
//! A plain C ABI with JSON text across it: `wasm-bindgen` is in the offline registry, but its
//! command-line tool, which turns the module into a loadable package, is not installed, and the
//! module would not load without it. `js/core.ts` is the loader and the typed surface.
//!
//! Exports:
//! - `basa_alloc(len) -> ptr`, `basa_free(ptr, len)`: buffers the host fills or frees.
//! - `basa_call(name_ptr, name_len, args_ptr, args_len) -> ptr` and `basa_result_len()`:
//!   one call by function name with a JSON array of arguments; the result text is `{"ok": …}` or
//!   `{"error": …}` and stays valid until the next call (see [`api`]).
//!
//! Import module `basa_host`: `call(kind, ptr, len) -> i32` and `take(dst)` (see [`host`]).
//! The core never reads a file, so the module needs nothing else.
#![deny(unsafe_op_in_unsafe_fn)]

mod api;
mod host;
mod mirror;

use std::cell::RefCell;

thread_local! {
    /// The text of the last result; the host copies it out before its next call.
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// A buffer of `len` bytes for the host to fill. Free it with [`basa_free`] and the same
/// `len`.
#[unsafe(no_mangle)]
pub extern "C" fn basa_alloc(len: usize) -> *mut u8 {
    let mut buffer = Vec::<u8>::with_capacity(len);
    let ptr = buffer.as_mut_ptr();
    std::mem::forget(buffer);
    ptr
}

/// # Safety
/// `ptr` and `len` are what one call of [`basa_alloc`] returned and was given, not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn basa_free(ptr: *mut u8, len: usize) {
    // SAFETY: by the contract above the buffer was allocated as a `Vec<u8>` of capacity `len`.
    drop(unsafe { Vec::from_raw_parts(ptr, 0, len) });
}

/// Calls the function `name` with the JSON array `args`; returns the result text, whose length is
/// [`basa_result_len`].
///
/// # Safety
/// Both ranges are valid for reads, `name` is UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn basa_call(
    name_ptr: *const u8,
    name_len: usize,
    args_ptr: *const u8,
    args_len: usize,
) -> *const u8 {
    // SAFETY: the caller guarantees both ranges are readable for their lengths.
    let (name, args) = unsafe {
        (
            std::slice::from_raw_parts(name_ptr, name_len),
            std::slice::from_raw_parts(args_ptr, args_len),
        )
    };
    let result = match (std::str::from_utf8(name), std::str::from_utf8(args)) {
        (Ok(name), Ok(args)) => api::run(name, args),
        _ => r#"{"error":{"message":"name and arguments must be UTF-8"}}"#.to_string(),
    };
    // set only after the call: a callback may call back in, and its result is already read
    RESULT.with(|slot| {
        let mut slot = slot.borrow_mut();
        *slot = result.into_bytes();
        slot.as_ptr()
    })
}

/// The byte length of the last result.
#[unsafe(no_mangle)]
pub extern "C" fn basa_result_len() -> usize {
    RESULT.with(|slot| slot.borrow().len())
}

/// Runs a call and returns its text, for the tests; the ABI above is the same path.
#[cfg(test)]
pub(crate) fn call_text(name: &str, args: &str) -> String {
    api::run(name, args)
}
