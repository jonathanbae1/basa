//! Callbacks from the core back into the embedding JavaScript (`basa_host` import module).
//!
//! The editor's callbacks that the core cannot answer from the index mirror cross here: new ids
//! (`newId`) and the optional `resolvePage`, `resolveLink`, `resolveFile`, `titleOf`, `linkTarget`
//! and `filePath` that a caller passes in its options. A call is `call(kind, ptr, len) -> i32`
//! (the reply's byte length, or -1 for `null`) followed by `take(dst)` that copies the reply into
//! a buffer the core allocated. Text only: UTF-8 in, UTF-8 out.

/// What the JavaScript side is asked for; the numbers are part of the ABI (`core.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Kind {
    NewId = 0,
    ResolvePage = 1,
    ResolveLink = 2,
    ResolveFile = 3,
    TitleOf = 4,
    LinkTarget = 5,
    FilePath = 6,
    UtcOffset = 7,
}

/// Asks the host; `None` is a `null` answer.
pub fn ask(kind: Kind, input: &str) -> Option<String> {
    imp::ask(kind, input)
}

/// A fresh id from the caller's `newId`.
pub fn new_id() -> String {
    ask(Kind::NewId, "").unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
mod imp {
    use super::Kind;

    #[link(wasm_import_module = "basa_host")]
    unsafe extern "C" {
        fn call(kind: u32, ptr: *const u8, len: usize) -> i32;
        fn take(dst: *mut u8);
    }

    pub fn ask(kind: Kind, input: &str) -> Option<String> {
        // SAFETY: the host reads `len` bytes at `ptr` during the call and, after a non-negative
        // reply, writes exactly that many bytes at `dst`, which is allocated for them.
        unsafe {
            let len = call(kind as u32, input.as_ptr(), input.len());
            let len = usize::try_from(len).ok()?;
            let mut reply = vec![0u8; len];
            take(reply.as_mut_ptr());
            String::from_utf8(reply).ok()
        }
    }
}

/// Off the web there is no embedding JavaScript: tests install a stand-in, and without one ids
/// count up and every other question is answered `null`.
#[cfg(not(target_arch = "wasm32"))]
mod imp {
    use super::Kind;
    use std::cell::{Cell, RefCell};

    type Handler = Box<dyn Fn(Kind, &str) -> Option<String>>;

    thread_local! {
        static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
        static COUNTER: Cell<u64> = const { Cell::new(0) };
    }

    #[cfg(test)]
    pub fn set_handler(handler: Option<Handler>) {
        HANDLER.with(|h| *h.borrow_mut() = handler);
    }

    pub fn ask(kind: Kind, input: &str) -> Option<String> {
        if let Some(answer) = HANDLER.with(|h| h.borrow().as_ref().map(|f| f(kind, input))) {
            return answer;
        }
        match kind {
            Kind::NewId => {
                let next = COUNTER.with(|c| {
                    c.set(c.get() + 1);
                    c.get()
                });
                Some(format!("id-{next}"))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
pub use imp::set_handler;
