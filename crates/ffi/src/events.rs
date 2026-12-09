//! The subscriber registry and the thread that calls the subscribers.
//!
//! `VaultSubscriber::on_event` runs on this thread: never on the caller's thread inside another
//! `VaultHandle` call, and with no lock of the handle held (`spec/FFI.md` 4.7).

use std::io;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use crate::{FfiChangeEvent, VaultSubscriber, lock};

#[derive(Default)]
struct Inner {
    last_token: u64,
    subscribers: Vec<(u64, Arc<dyn VaultSubscriber>)>,
}

/// The registered subscribers. Tokens start at 1 and are never reused.
#[derive(Default)]
pub(crate) struct Registry {
    inner: Mutex<Inner>,
}

impl Registry {
    pub(crate) fn add(&self, subscriber: Arc<dyn VaultSubscriber>) -> u64 {
        let mut inner = lock(&self.inner);
        inner.last_token += 1;
        let token = inner.last_token;
        inner.subscribers.push((token, subscriber));
        token
    }

    /// An unknown or repeated token does nothing.
    pub(crate) fn remove(&self, token: u64) {
        lock(&self.inner)
            .subscribers
            .retain(|(registered, _)| *registered != token);
    }

    pub(crate) fn clear(&self) {
        lock(&self.inner).subscribers.clear();
    }

    /// The current subscribers, so that no lock is held while they run.
    fn snapshot(&self) -> Vec<Arc<dyn VaultSubscriber>> {
        lock(&self.inner)
            .subscribers
            .iter()
            .map(|(_, subscriber)| Arc::clone(subscriber))
            .collect()
    }
}

/// Starts the delivery thread. It ends when every returned `Sender` (and its clones) is dropped.
pub(crate) fn spawn_dispatcher(registry: Arc<Registry>) -> io::Result<Sender<FfiChangeEvent>> {
    let (send, receive) = mpsc::channel::<FfiChangeEvent>();
    thread::Builder::new()
        .name("basa-events".into())
        .spawn(move || {
            while let Ok(event) = receive.recv() {
                for subscriber in registry.snapshot() {
                    subscriber.on_event(event.clone());
                }
            }
        })?;
    Ok(send)
}
