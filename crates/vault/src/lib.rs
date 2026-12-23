//! Filesystem side of a vault: scan, read, atomic write, watch, lock, base store, history.
#![deny(unsafe_op_in_unsafe_fn)]

pub mod assistant;
pub mod attach;
pub mod base_store;
pub mod batch;
pub mod duplicate;
pub mod export;
pub mod files;
pub mod history;
pub mod idempotency;
pub mod import_apply;
pub mod journal;
pub mod lock;
pub mod move_page;
pub mod ops;
pub mod os_random;
pub mod own_folder;
pub mod paths;
pub mod personal;
pub mod read;
pub(crate) mod relation_links;
pub mod rename;
pub mod reorder;
pub mod retrieval;
pub mod scan;
pub mod session;
pub mod starter;
pub mod sync_ops;
pub mod sync_walk;
pub mod trash;
pub mod versions;
pub mod watch;
pub mod workspace;
pub mod write;
