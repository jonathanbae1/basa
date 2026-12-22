//! The per-vault lock (`spec/FORMAT.md` ST-5): an exclusive advisory `flock` on the
//! canonical vault root directory itself, opened read-only. No lock file exists, so every
//! process that opens the vault contends on one object whatever path spelling or state
//! directory it uses, and the kernel releases the lock when the holder dies.
//!
//! Windows cannot lock a directory (`LockFileEx` refuses a directory handle), so there the object is a named mutex
//! (`Global\basa-vault-<hash of the canonical root, lowercased>`): the same properties, since every process that
//! names the same canonical root opens the same kernel object, and a holder that dies abandons the mutex, which
//! the next waiter then owns.

use std::cell::RefCell;
use std::fmt;
use std::io;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// How often a waiting acquisition retries.
pub const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// How long a write waits for the lock before it is rejected with `lock_timeout`.
pub const ACQUIRE_TIMEOUT: Duration = Duration::from_secs(10);

thread_local! {
    /// a thread holds at most one guard per vault. Two descriptors in one process exclude each
    /// other, so a second acquisition of the same vault on the same thread could only wait out the
    /// timeout. A batch plans its calls in a scratch copy of the vault (`batch`), which is another
    /// root, while it holds the real vault's lock.
    static HELD: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
}

#[derive(Debug)]
pub enum LockError {
    /// The lock stayed held by someone else for the whole wait (`lock_timeout`).
    Timeout { root: PathBuf, waited: Duration },
    /// This thread already holds a guard.
    AlreadyHeld,
    /// The root could not be resolved, opened or locked (`io`).
    Io { root: PathBuf, source: io::Error },
}

impl LockError {
    pub fn is_timeout(&self) -> bool {
        matches!(self, LockError::Timeout { .. })
    }
}

impl fmt::Display for LockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LockError::Timeout { root, waited } => write!(
                f,
                "workspace lock on {} still held after {} ms",
                root.display(),
                waited.as_millis()
            ),
            LockError::AlreadyHeld => write!(f, "this thread already holds a workspace lock"),
            LockError::Io { root, source } => {
                write!(f, "workspace lock on {}: {source}", root.display())
            }
        }
    }
}

impl std::error::Error for LockError {}

/// Proof that the holder has the exclusive lock on the vault root. Every function that changes
/// a vault file takes `&LockGuard`. Dropping it releases the lock. The guard stays on
/// the thread that took it.
#[derive(Debug)]
pub struct LockGuard {
    held: sys::Held,
    root: PathBuf,
    _not_send: PhantomData<*const ()>,
}

impl LockGuard {
    /// Wait up to `ACQUIRE_TIMEOUT`, polling every `POLL_INTERVAL`.
    pub fn acquire(vault_root: &Path) -> Result<LockGuard, LockError> {
        Self::acquire_within(vault_root, ACQUIRE_TIMEOUT)
    }

    /// Like `acquire` with a caller-chosen wait; at least one attempt is always made.
    pub fn acquire_within(vault_root: &Path, timeout: Duration) -> Result<LockGuard, LockError> {
        let io_err = |source| LockError::Io {
            root: vault_root.to_path_buf(),
            source,
        };
        let root = std::fs::canonicalize(vault_root).map_err(io_err)?;
        if HELD.with(|held| held.borrow().contains(&root)) {
            return Err(LockError::AlreadyHeld);
        }
        // A fresh handle for each acquisition: the lock belongs to the open handle, so this is what
        // makes threads of one process exclude each other.
        let mut held = sys::Held::open(&root).map_err(io_err)?;
        let start = Instant::now();
        loop {
            if held.try_lock().map_err(io_err)? {
                break;
            }
            let waited = start.elapsed();
            if waited >= timeout {
                return Err(LockError::Timeout { root, waited });
            }
            thread::sleep(POLL_INTERVAL.min(timeout.checked_sub(waited).unwrap()));
        }
        HELD.with(|held| held.borrow_mut().push(root.clone()));
        Ok(LockGuard {
            held,
            root,
            _not_send: PhantomData,
        })
    }

    /// The canonical vault root this guard locks.
    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl Drop for LockGuard {
    fn drop(&mut self) {
        HELD.with(|held| held.borrow_mut().retain(|root| *root != self.root));
        self.held.release();
    }
}

#[cfg(unix)]
mod sys {
    use std::fs::{File, TryLockError};
    use std::io;
    use std::path::Path;

    /// The vault root opened read-only, with an exclusive `flock` taken on it by `try_lock`.
    #[derive(Debug)]
    pub struct Held(File);

    impl Held {
        pub fn open(root: &Path) -> io::Result<Held> {
            File::open(root).map(Held)
        }

        /// `true` when the lock is now held, `false` when someone else holds it.
        pub fn try_lock(&mut self) -> io::Result<bool> {
            match self.0.try_lock() {
                Ok(()) => Ok(true),
                Err(TryLockError::WouldBlock) => Ok(false),
                Err(TryLockError::Error(source)) => Err(source),
            }
        }

        /// Closing the descriptor releases the lock whether or not the explicit unlock works.
        pub fn release(&mut self) {
            let _ = self.0.unlock();
        }
    }
}

#[cfg(windows)]
mod sys {
    use sha2::{Digest, Sha256};
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        fn CreateMutexW(
            attributes: *mut c_void,
            initial_owner: i32,
            name: *const u16,
        ) -> *mut c_void;
        fn WaitForSingleObject(handle: *mut c_void, milliseconds: u32) -> u32;
        fn ReleaseMutex(handle: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    const WAIT_OBJECT_0: u32 = 0;
    const WAIT_ABANDONED: u32 = 0x80;
    const WAIT_TIMEOUT: u32 = 0x102;

    /// The vault's named mutex, owned by this thread once `try_lock` returned `true`.
    #[derive(Debug)]
    pub struct Held {
        mutex: *mut c_void,
        owned: bool,
    }

    impl Held {
        pub fn open(root: &Path) -> io::Result<Held> {
            // NTFS compares names without regard to case, so the same folder must hash alike in any case.
            let key = Sha256::digest(root.to_string_lossy().to_lowercase().as_bytes());
            let hex: String = key[..16].iter().map(|byte| format!("{byte:02x}")).collect();
            let name: Vec<u16> = std::ffi::OsStr::new(&format!("Global\\basa-vault-{hex}"))
                .encode_wide()
                .chain([0])
                .collect();
            // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call; no security attributes.
            let mutex = unsafe { CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr()) };
            if mutex.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Held {
                mutex,
                owned: false,
            })
        }

        /// `true` when the lock is now held, `false` when someone else holds it.
        pub fn try_lock(&mut self) -> io::Result<bool> {
            // SAFETY: `self.mutex` is a live mutex handle.
            match unsafe { WaitForSingleObject(self.mutex, 0) } {
                // a holder that died left the mutex abandoned; this thread owns it now
                WAIT_OBJECT_0 | WAIT_ABANDONED => {
                    self.owned = true;
                    Ok(true)
                }
                WAIT_TIMEOUT => Ok(false),
                _ => Err(io::Error::last_os_error()),
            }
        }

        pub fn release(&mut self) {
            if self.owned {
                // SAFETY: this thread owns the mutex (`LockGuard` is `!Send`).
                unsafe { ReleaseMutex(self.mutex) };
                self.owned = false;
            }
        }
    }

    impl Drop for Held {
        fn drop(&mut self) {
            // SAFETY: `self.mutex` is a live handle that nothing else closes. A mutex still owned by the thread is
            // abandoned by closing, and the next waiter owns it.
            unsafe { CloseHandle(self.mutex) };
        }
    }
}

/// Test helpers for code that must wait on, or time out against, another holder of the vault lock.
#[cfg(test)]
pub(crate) mod test_support {
    use super::LockGuard;
    use std::path::Path;
    use std::sync::mpsc;
    use std::thread::{self, JoinHandle};

    /// The vault lock held by another thread, as another writer holds it, on every platform; released on drop.
    pub struct HeldElsewhere {
        release: Option<mpsc::Sender<()>>,
        thread: Option<JoinHandle<()>>,
    }

    impl HeldElsewhere {
        pub fn take(root: &Path) -> HeldElsewhere {
            let root = root.to_path_buf();
            let (held, taken) = mpsc::channel();
            let (release, released) = mpsc::channel::<()>();
            let thread = thread::spawn(move || {
                let _guard = LockGuard::acquire(&root).expect("take the vault lock");
                held.send(()).unwrap();
                let _ = released.recv();
            });
            taken.recv().expect("the holder took the lock");
            HeldElsewhere {
                release: Some(release),
                thread: Some(thread),
            }
        }
    }

    impl Drop for HeldElsewhere {
        fn drop(&mut self) {
            drop(self.release.take());
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base_store::{state_dir_for, test_dir::TempDir};
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    const ROOT_ENV: &str = "BASA_TEST_LOCK_ROOT";
    const STATE_ENV: &str = "BASA_TEST_LOCK_STATE";
    const MODE_ENV: &str = "BASA_TEST_LOCK_MODE";
    const CHILD_TEST: &str = "lock::tests::child_process";

    fn spawn_child(root: &Path, state: &Path, mode: &str, piped: bool) -> std::process::Child {
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args(["--exact", CHILD_TEST, "--nocapture", "--test-threads=1"])
            .env(ROOT_ENV, root)
            .env(STATE_ENV, state)
            .env(MODE_ENV, mode);
        if piped {
            cmd.stdout(Stdio::piped());
        } else {
            cmd.stdout(Stdio::null());
        }
        cmd.stderr(Stdio::inherit()).spawn().unwrap()
    }

    /// Run a child to completion and require its marker: a child that matched no test would
    /// also exit successfully.
    fn run_child(root: &Path, state: &Path, mode: &str) {
        let out = spawn_child(root, state, mode, true)
            .wait_with_output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "child {mode}: {} {stdout}",
            out.status
        );
        assert!(
            stdout.contains(&format!("CHILD-DONE {mode}")),
            "child {mode} did not run: {stdout}"
        );
    }

    /// Runs only when a parent test spawned this binary with the environment set; a plain
    /// `cargo test` passes it without doing anything.
    #[test]
    fn child_process() {
        let Ok(root) = std::env::var(ROOT_ENV) else {
            return;
        };
        let root = PathBuf::from(root);
        // The child's state directory differs from the parent's; the lock must not care.
        let state = PathBuf::from(std::env::var(STATE_ENV).unwrap());
        state_dir_for(&root, Some(&state)).unwrap();
        match std::env::var(MODE_ENV).unwrap().as_str() {
            // Expect the parent to hold the lock for the whole wait.
            "blocked" => {
                let err = LockGuard::acquire_within(&root, Duration::from_millis(400))
                    .expect_err("lock held by the parent must block the child");
                assert!(err.is_timeout(), "{err}");
                println!("CHILD-DONE blocked: {err}");
            }
            // Expect the parent to have released it.
            "free" => {
                LockGuard::acquire_within(&root, Duration::from_secs(5))
                    .expect("released lock must be acquirable");
                println!("CHILD-DONE free");
            }
            // Take the lock, announce it, then hold it until killed.
            "hold" => {
                let _guard = LockGuard::acquire_within(&root, Duration::from_secs(5)).unwrap();
                println!("CHILD-LOCKED");
                thread::sleep(Duration::from_secs(60));
            }
            other => panic!("unknown mode {other}"),
        }
    }

    #[test]
    fn second_process_with_another_state_root_is_blocked_until_release() {
        let vault = TempDir::new("lock-vault");
        let other_state = TempDir::new("lock-state");
        let guard = LockGuard::acquire(vault.path()).unwrap();
        assert_eq!(guard.root(), vault.path());
        run_child(vault.path(), other_state.path(), "blocked");
        drop(guard);
        run_child(vault.path(), other_state.path(), "free");
    }

    #[test]
    fn lock_held_by_another_process_times_out_and_dies_with_it() {
        let vault = TempDir::new("lock-held");
        let state = TempDir::new("lock-held-state");
        let mut child = spawn_child(vault.path(), state.path(), "hold", true);
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        loop {
            let line = lines.next().expect("child exited early").unwrap();
            if line.contains("CHILD-LOCKED") {
                break;
            }
        }
        // A spelling of the same directory that is not the canonical path.
        let spelled = vault.path().join(".");
        let err = LockGuard::acquire_within(&spelled, Duration::from_millis(300)).unwrap_err();
        assert!(err.is_timeout(), "{err}");
        // The kernel releases the lock when the holder dies: no stale lock to detect.
        child.kill().unwrap();
        child.wait().unwrap();
        LockGuard::acquire_within(&spelled, Duration::from_secs(5)).unwrap();
    }

    #[test]
    fn threads_of_one_process_exclude_each_other() {
        let vault = TempDir::new("lock-threads");
        let guard = LockGuard::acquire(vault.path()).unwrap();
        let root = vault.path().to_path_buf();
        let other = thread::spawn(move || {
            LockGuard::acquire_within(&root, Duration::from_millis(100)).map(|_| ())
        })
        .join()
        .unwrap();
        assert!(other.unwrap_err().is_timeout());
        drop(guard);
        let root = vault.path().to_path_buf();
        thread::spawn(move || LockGuard::acquire_within(&root, Duration::from_secs(5)).map(|_| ()))
            .join()
            .unwrap()
            .unwrap();
    }

    #[test]
    fn a_thread_holds_at_most_one_guard() {
        let vault = TempDir::new("lock-once");
        let guard = LockGuard::acquire(vault.path()).unwrap();
        let err = LockGuard::acquire_within(vault.path(), Duration::from_secs(5)).unwrap_err();
        assert!(matches!(err, LockError::AlreadyHeld), "{err}");
        drop(guard);
        LockGuard::acquire(vault.path()).unwrap();
    }

    #[test]
    fn acquire_waits_for_a_release_inside_the_timeout() {
        let vault = TempDir::new("lock-wait");
        let root = vault.path().to_path_buf();
        let (tx, rx) = std::sync::mpsc::channel();
        let holder = thread::spawn(move || {
            let guard = LockGuard::acquire(&root).unwrap();
            tx.send(()).unwrap();
            thread::sleep(Duration::from_millis(150));
            drop(guard);
        });
        rx.recv().unwrap();
        let started = Instant::now();
        LockGuard::acquire_within(vault.path(), Duration::from_secs(5)).unwrap();
        assert!(started.elapsed() >= Duration::from_millis(50));
        holder.join().unwrap();
    }

    #[test]
    fn a_missing_root_is_an_io_error() {
        let vault = TempDir::new("lock-missing");
        let err = LockGuard::acquire(&vault.path().join("nope")).unwrap_err();
        assert!(matches!(err, LockError::Io { .. }), "{err}");
    }
}
