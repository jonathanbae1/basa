//! The hub's git commit worker.
//!
//! One thread, so commits never overlap. A commit follows a change after a quiet period (5 s by
//! default), or at once when the caller asks for it (a push request that changed files). Before it
//! stages anything the worker keeps files over 15 MB out of git:
//!
//! * each one is written to `.git/info/exclude` as a literal, anchored path with the glob characters
//!   escaped (the block between two marker lines is rewritten whole on every run, so a file that
//!   shrank or went away is staged again);
//! * a tracked one is removed from the index with `git rm --cached` (the file stays on disk, the
//!   smaller versions committed earlier stay in history);
//! * the commit message lists `Large-File: <sha256> <path>` for each, and a commit is made when
//!   that list differs from the one in the last commit even if nothing else changed.
//!
//! A commit covers every change since the last one, so it names every writer that reported one: the first line
//! lists them in the order they first wrote, and the author is the one writer, or `hub` when there were several.

use basa_core::legacy_layout;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::files::{sha256_file, write_atomic};
use super::platform::{arg_from_bytes, ctime_ns, mtime_ns, name_bytes};

/// A file larger than this stays out of git.
pub const LARGE_FILE_BYTES: u64 = 15 * 1024 * 1024;

pub const DEFAULT_DEBOUNCE: Duration = Duration::from_secs(5);

const BLOCK_BEGIN: &str = "# basa: managed block, rewritten on every commit; do not edit";
const BLOCK_END: &str = "# basa: end of managed block";
/// Temporary names of atomic writes and of sync moves are never content (section 2).
const TRANSIENT: [&str; 3] = [".basa-tmp-*", legacy_layout::TEMP_GLOB, ".basa-sync-*"];
const LARGE_PREFIX: &str = "Large-File: ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Urgency {
    /// Commit after the quiet period: a change the hub's vault saw, an HTTP-door write.
    Debounced,
    /// Commit now: a push request that changed files.
    Now,
}

enum Message {
    Changed {
        writer: String,
        urgency: Urgency,
    },
    /// Commit what is pending and this writer's changes now, then answer.
    CommitNow {
        writer: String,
        done: Sender<()>,
    },
}

pub struct GitWorker {
    sender: Mutex<Option<Sender<Message>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl GitWorker {
    pub fn start(root: PathBuf, debounce: Duration) -> io::Result<GitWorker> {
        let (sender, receiver) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("basa-git".into())
            .spawn(move || run(&root, debounce, &receiver))?;
        Ok(GitWorker {
            sender: Mutex::new(Some(sender)),
            thread: Mutex::new(Some(thread)),
        })
    }

    pub fn notify(&self, writer: &str, urgency: Urgency) {
        let sender = self
            .sender
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(sender) = sender.as_ref() {
            let _ = sender.send(Message::Changed {
                writer: writer.to_string(),
                urgency,
            });
        }
    }

    /// Commits at once and returns when the commit is made (or failed and was logged). Nothing that is notified after
    /// this call returns can share that commit.
    pub fn commit_now(&self, writer: &str) {
        let (done, answered) = mpsc::channel();
        let sent = self
            .sender
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .is_some_and(|sender| {
                sender
                    .send(Message::CommitNow {
                        writer: writer.to_string(),
                        done,
                    })
                    .is_ok()
            });
        if sent {
            // an error here means the worker ended, which `stop` reports by joining it
            let _ = answered.recv();
        }
    }

    /// Commits what is pending and ends the worker.
    pub fn stop(&self) {
        self.sender
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(thread) = self
            .thread
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = thread.join();
        }
    }
}

/// The commit's author when more than one writer changed the vault since the last commit.
const MIXED_AUTHOR: &str = "hub";

fn run(root: &Path, debounce: Duration, receiver: &mpsc::Receiver<Message>) {
    let mut state = GitState::new(root);
    // what is waiting: every writer since the last commit, in the order they first wrote, when it is due, and
    // whether a writer asked for it now
    let mut pending: Option<(Vec<String>, Instant, bool)> = None;
    loop {
        let message = match &pending {
            None => match receiver.recv() {
                Ok(message) => Some(message),
                Err(_) => return,
            },
            Some((_, due, _)) => {
                match receiver.recv_timeout(due.saturating_duration_since(Instant::now())) {
                    Ok(message) => Some(message),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => {
                        let (writers, _, _) = pending.take().expect("pending");
                        commit_and_log(&mut state, &writers);
                        return;
                    }
                }
            }
        };
        match message {
            Some(Message::Changed { writer, urgency }) => {
                let (mut writers, already_urgent) = match pending.take() {
                    Some((writers, _, urgent)) => (writers, urgent),
                    None => (Vec::new(), false),
                };
                if !writers.contains(&writer) {
                    writers.push(writer);
                }
                pending = Some(match urgency {
                    Urgency::Now => (writers, Instant::now(), true),
                    // a quiet period restarts at each change, unless a commit is already due
                    Urgency::Debounced if already_urgent => (writers, Instant::now(), true),
                    Urgency::Debounced => (writers, Instant::now() + debounce, false),
                });
            }
            Some(Message::CommitNow { writer, done }) => {
                let mut writers = pending
                    .take()
                    .map(|(writers, _, _)| writers)
                    .unwrap_or_default();
                if !writers.contains(&writer) {
                    writers.push(writer);
                }
                commit_and_log(&mut state, &writers);
                let _ = done.send(());
            }
            None => {
                let (writers, _, _) = pending.take().expect("pending");
                commit_and_log(&mut state, &writers);
            }
        }
    }
}

fn commit_and_log(state: &mut GitState, writers: &[String]) {
    let named: Vec<&str> = writers.iter().map(String::as_str).collect();
    match state.commit(&named) {
        Ok(Commit::Nothing) => {}
        Ok(Commit::Made { large }) => {
            eprintln!(
                "basa serve: git: committed for {} ({large} large file(s) kept out of git)",
                named.join(", ")
            );
        }
        Err(message) => eprintln!("basa serve: git: {message}"),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Commit {
    Nothing,
    Made { large: usize },
}

/// A large file as the commit message records it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct LargeFile {
    /// Vault-relative path as raw bytes.
    path: Vec<u8>,
    sha256: String,
}

impl LargeFile {
    fn line(&self) -> String {
        let shown = String::from_utf8_lossy(&self.path)
            .replace('\n', "\\n")
            .replace('\r', "\\r");
        format!("{LARGE_PREFIX}{} {shown}", self.sha256)
    }
}

/// `(size, mtime, ctime)`, the times in nanoseconds.
type Stamp = (u64, i128, i128);

pub struct GitState {
    root: PathBuf,
    /// The large files recorded by the last commit; `None` until read from `HEAD`.
    recorded: Option<Vec<String>>,
    /// Hashes of large files by path, valid while `(size, mtime, ctime)` hold.
    hashes: HashMap<Vec<u8>, (Stamp, String)>,
}

impl GitState {
    pub fn new(root: &Path) -> GitState {
        GitState {
            root: root.to_path_buf(),
            recorded: None,
            hashes: HashMap::new(),
        }
    }

    fn git(&self, args: &[OsString], stdin: Option<&[u8]>) -> Result<Output, String> {
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(&self.root)
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command
            .spawn()
            .map_err(|e| format!("cannot run git: {e}"))?;
        if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
            pipe.write_all(bytes)
                .map_err(|e| format!("cannot write to git: {e}"))?;
        }
        child
            .wait_with_output()
            .map_err(|e| format!("git did not finish: {e}"))
    }

    fn git_ok(&self, args: &[OsString]) -> Result<Output, String> {
        let output = self.git(args, None)?;
        if output.status.success() {
            Ok(output)
        } else {
            Err(format!(
                "git {} failed: {}",
                args.first()
                    .map(|a| a.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }
    }

    /// Stages and commits what changed; see the module comment. `writers` are the writers of what changed since the
    /// last commit, in order, at least one.
    pub fn commit(&mut self, writers: &[&str]) -> Result<Commit, String> {
        if !self.root.join(".git").exists() {
            return Err("the workspace is not a git work tree (run `basa serve init`)".into());
        }
        let large = self
            .large_files()
            .map_err(|e| format!("cannot list large files: {e}"))?;
        self.write_exclude_block(&large)?;
        self.untrack(&large)?;
        let mut add: Vec<OsString> = ["add", "-A", "--", "."]
            .iter()
            .map(OsString::from)
            .collect();
        for file in &large {
            if exclude_pattern(&file.path).is_none() {
                // a name the exclude file cannot hold: keep it out by pathspec
                let mut spec = b":(exclude,literal)".to_vec();
                spec.extend_from_slice(&file.path);
                add.push(arg_from_bytes(spec));
            }
        }
        self.git_ok(&add)?;
        let staged = !self
            .git(&["diff".into(), "--cached".into(), "--quiet".into()], None)?
            .status
            .success();
        let lines: Vec<String> = large.iter().map(LargeFile::line).collect();
        let recorded = match &self.recorded {
            Some(recorded) => recorded.clone(),
            None => self.recorded_in_head(),
        };
        if !staged && lines == recorded {
            self.recorded = Some(recorded);
            return Ok(Commit::Nothing);
        }
        let author = match writers {
            [only] => *only,
            _ => MIXED_AUTHOR,
        };
        let mut message = format!("basa hub: changes by {}\n", writers.join(", "));
        if !lines.is_empty() {
            message.push('\n');
            for line in &lines {
                message.push_str(line);
                message.push('\n');
            }
        }
        let args: Vec<OsString> = [
            "-c".to_string(),
            format!("user.name={author}"),
            "-c".into(),
            format!("user.email={author}@basa"),
            "-c".into(),
            "commit.gpgsign=false".into(),
            "commit".into(),
            "--quiet".into(),
            "--no-verify".into(),
            "--allow-empty".into(),
            "-F".into(),
            "-".into(),
        ]
        .into_iter()
        .map(OsString::from)
        .collect();
        let output = self.git(&args, Some(message.as_bytes()))?;
        if !output.status.success() {
            return Err(format!(
                "git commit failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        self.recorded = Some(lines);
        Ok(Commit::Made { large: large.len() })
    }

    /// The `Large-File:` lines of the last commit, or none when there is no commit.
    fn recorded_in_head(&self) -> Vec<String> {
        match self.git(&["log".into(), "-1".into(), "--format=%B".into()], None) {
            Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter(|line| line.starts_with(LARGE_PREFIX))
                .map(str::to_string)
                .collect(),
            _ => Vec::new(),
        }
    }

    fn large_files(&mut self) -> io::Result<Vec<LargeFile>> {
        let mut found = Vec::new();
        let mut stack = vec![(self.root.clone(), Vec::<u8>::new())];
        while let Some((dir, prefix)) = stack.pop() {
            for entry in fs::read_dir(&dir)? {
                let entry = entry?;
                let name = entry.file_name();
                if prefix.is_empty() && name == ".git" {
                    continue;
                }
                let mut relative = prefix.clone();
                relative.extend_from_slice(&name_bytes(&name));
                let meta = match fs::symlink_metadata(entry.path()) {
                    Ok(meta) => meta,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue, // gone since listing
                    Err(e) => return Err(e),
                };
                if meta.is_dir() {
                    relative.push(b'/');
                    stack.push((entry.path(), relative));
                } else if meta.is_file() && meta.len() > LARGE_FILE_BYTES {
                    let stamp = (meta.len(), mtime_ns(&meta), ctime_ns(&meta));
                    let sha256 = match self.hashes.get(&relative) {
                        Some((known, sha)) if *known == stamp => sha.clone(),
                        _ => {
                            let sha = sha256_file(&entry.path())?;
                            self.hashes.insert(relative.clone(), (stamp, sha.clone()));
                            sha
                        }
                    };
                    found.push(LargeFile {
                        path: relative,
                        sha256,
                    });
                }
            }
        }
        found.sort();
        let current: HashSet<&Vec<u8>> = found.iter().map(|f| &f.path).collect();
        self.hashes.retain(|path, _| current.contains(path));
        Ok(found)
    }

    fn write_exclude_block(&self, large: &[LargeFile]) -> Result<(), String> {
        let path = self.root.join(".git/info/exclude");
        let old = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
        };
        let mut block = format!("{BLOCK_BEGIN}\n");
        for pattern in TRANSIENT {
            block.push_str(pattern);
            block.push('\n');
        }
        let mut block = block.into_bytes();
        for file in large {
            if let Some(pattern) = exclude_pattern(&file.path) {
                block.extend_from_slice(&pattern);
                block.push(b'\n');
            }
        }
        block.extend_from_slice(format!("{BLOCK_END}\n").as_bytes());
        let updated = replace_block(&old, &block);
        if updated != old {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
            }
            write_atomic(&path, &updated)
                .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        }
        Ok(())
    }

    /// `git rm --cached` for each large file the index tracks.
    fn untrack(&self, large: &[LargeFile]) -> Result<(), String> {
        if large.is_empty() {
            return Ok(());
        }
        let listed = self.git_ok(&["ls-files".into(), "-z".into()])?;
        let tracked: BTreeSet<&[u8]> = listed
            .stdout
            .split(|b| *b == 0)
            .filter(|p| !p.is_empty())
            .collect();
        let hit: Vec<&LargeFile> = large
            .iter()
            .filter(|f| tracked.contains(f.path.as_slice()))
            .collect();
        for chunk in hit.chunks(100) {
            let mut args: Vec<OsString> = ["rm", "--cached", "-q", "--ignore-unmatch", "--"]
                .iter()
                .map(OsString::from)
                .collect();
            for file in chunk {
                let mut spec = b":(literal)".to_vec();
                spec.extend_from_slice(&file.path);
                args.push(arg_from_bytes(spec));
            }
            self.git_ok(&args)?;
        }
        Ok(())
    }
}

/// One `.git/info/exclude` line for a vault-relative path: anchored with a leading `/`, glob
/// characters and trailing spaces escaped. `None` for a name a line cannot hold (a line break).
pub fn exclude_pattern(path: &[u8]) -> Option<Vec<u8>> {
    if path.iter().any(|b| *b == b'\n' || *b == b'\r') {
        return None;
    }
    let mut line = vec![b'/'];
    let trailing = path.iter().rev().take_while(|b| **b == b' ').count();
    for (index, byte) in path.iter().enumerate() {
        if matches!(byte, b'\\' | b'*' | b'?' | b'[' | b']')
            || (*byte == b' ' && index >= path.len() - trailing)
        {
            line.push(b'\\');
        }
        line.push(*byte);
    }
    Some(line)
}

/// `old` with the managed block replaced by `block` (appended when `old` has none).
fn replace_block(old: &[u8], block: &[u8]) -> Vec<u8> {
    let text = old;
    let begin = find(text, BLOCK_BEGIN.as_bytes());
    let end = find(text, BLOCK_END.as_bytes());
    let mut out = Vec::new();
    match (begin, end) {
        (Some(begin), Some(end)) if begin < end => {
            out.extend_from_slice(&text[..begin]);
            out.extend_from_slice(block);
            let mut rest = end + BLOCK_END.len();
            if text.get(rest) == Some(&b'\n') {
                rest += 1;
            }
            out.extend_from_slice(&text[rest..]);
        }
        _ => {
            out.extend_from_slice(text);
            if !text.is_empty() && !text.ends_with(b"\n") {
                out.push(b'\n');
            }
            out.extend_from_slice(block);
        }
    }
    out
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// A scratch git repository for tests.
#[cfg(test)]
fn scratch_repo() -> PathBuf {
    use super::files::random_hex;
    let dir = std::env::temp_dir().join(format!("basa-git-{}", random_hex(6).unwrap()));
    fs::create_dir_all(&dir).unwrap();
    let init = Command::new("git")
        .arg("-C")
        .arg(&dir)
        .args(["init", "-q"])
        .status()
        .unwrap();
    assert!(init.success());
    dir
}

#[cfg(test)]
mod tests {
    use super::super::files::random_hex;
    use super::*;

    fn lines(dir: &Path, args: &[&str]) -> Vec<String> {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn big(dir: &Path, name: &str, fill: u8) -> String {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![fill; (LARGE_FILE_BYTES + 1) as usize]).unwrap();
        sha256_file(&path).unwrap()
    }

    #[test]
    fn exclude_lines_are_anchored_and_escape_glob_characters() {
        let line = |p: &str| String::from_utf8(exclude_pattern(p.as_bytes()).unwrap()).unwrap();
        assert_eq!(line("Big/video.mov"), "/Big/video.mov");
        assert_eq!(line("a*b?[c]\\d"), "/a\\*b\\?\\[c\\]\\\\d");
        assert_eq!(line("#tag.bin"), "/#tag.bin");
        assert_eq!(line("!x.bin"), "/!x.bin");
        assert_eq!(line("name  "), "/name\\ \\ ");
        assert_eq!(line("a b.bin"), "/a b.bin");
        assert!(exclude_pattern(b"a\nb").is_none());
    }

    #[test]
    fn the_managed_block_is_replaced_and_the_rest_of_the_file_kept() {
        let first = replace_block(b"# mine\nfoo\n", b"# basa: managed block, rewritten on every commit; do not edit\n/a\n# basa: end of managed block\n");
        assert!(first.starts_with(b"# mine\nfoo\n# basa: managed"));
        let second = replace_block(
            &first,
            b"# basa: managed block, rewritten on every commit; do not edit\n# basa: end of managed block\n",
        );
        let text = String::from_utf8(second).unwrap();
        assert!(
            text.starts_with("# mine\nfoo\n") && !text.contains("/a\n"),
            "{text}"
        );
        assert_eq!(text.matches("rewritten on every commit").count(), 1);
    }

    #[test]
    fn a_large_file_is_excluded_and_its_path_and_hash_go_in_the_commit_message() {
        let dir = scratch_repo();
        fs::write(dir.join("Note.md"), "# Note\n").unwrap();
        let sha = big(&dir, "Media/clip [1] #2.mov", 7);
        let mut state = GitState::new(&dir);
        assert_eq!(state.commit(&["mac"]).unwrap(), Commit::Made { large: 1 });
        let tracked = lines(&dir, &["ls-files"]);
        assert_eq!(tracked, vec!["Note.md".to_string()]);
        let message = lines(&dir, &["log", "-1", "--format=%B"]).join("\n");
        assert!(
            message.contains(&format!("Large-File: {sha} Media/clip [1] #2.mov")),
            "{message}"
        );
        assert_eq!(
            lines(&dir, &["log", "-1", "--format=%an <%ae>"]),
            vec!["mac <mac@basa>".to_string()]
        );
        // the exclude file holds the escaped, anchored path
        let exclude = fs::read_to_string(dir.join(".git/info/exclude")).unwrap();
        assert!(
            exclude.contains("\n/Media/clip \\[1\\] #2.mov\n"),
            "{exclude}"
        );
        // nothing changed: no commit
        assert_eq!(state.commit(&["mac"]).unwrap(), Commit::Nothing);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_that_grows_past_the_limit_after_being_committed_leaves_the_index() {
        let dir = scratch_repo();
        fs::write(dir.join("clip.bin"), vec![1u8; 1024]).unwrap();
        let mut state = GitState::new(&dir);
        state.commit(&["mac"]).unwrap();
        assert_eq!(lines(&dir, &["ls-files"]), vec!["clip.bin".to_string()]);
        let before = lines(&dir, &["rev-list", "--count", "HEAD"]);
        let sha = big(&dir, "clip.bin", 2);
        assert_eq!(state.commit(&["mac"]).unwrap(), Commit::Made { large: 1 });
        assert!(
            lines(&dir, &["ls-files"]).is_empty(),
            "the grown file is no longer tracked"
        );
        assert!(dir.join("clip.bin").exists(), "the file stays on disk");
        assert_eq!(
            lines(&dir, &["rev-list", "--count", "HEAD"]),
            vec!["2".to_string()]
        );
        assert_eq!(before, vec!["1".to_string()]);
        let message = lines(&dir, &["log", "-1", "--format=%B"]).join("\n");
        assert!(
            message.contains(&format!("Large-File: {sha} clip.bin")),
            "{message}"
        );
        // the smaller version is still in history
        assert_eq!(
            lines(&dir, &["cat-file", "-s", "HEAD~1:clip.bin"]),
            vec!["1024".to_string()]
        );
        // a later edit of the large file alone changes the record, so it is committed
        let changed = big(&dir, "clip.bin", 3);
        let mut again = GitState::new(&dir);
        assert_eq!(again.commit(&["mac"]).unwrap(), Commit::Made { large: 1 });
        let message = lines(&dir, &["log", "-1", "--format=%B"]).join("\n");
        assert!(
            message.contains(&format!("Large-File: {changed} clip.bin")),
            "{message}"
        );
        // and when it shrinks it is staged again
        fs::write(dir.join("clip.bin"), b"small").unwrap();
        assert_eq!(again.commit(&["mac"]).unwrap(), Commit::Made { large: 0 });
        assert_eq!(lines(&dir, &["ls-files"]), vec!["clip.bin".to_string()]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn transient_names_are_not_committed_and_a_missing_repository_is_an_error() {
        let dir = scratch_repo();
        fs::write(dir.join("A.md"), "a").unwrap();
        fs::write(dir.join(".basa-tmp-x"), "t").unwrap();
        fs::write(dir.join(format!("{}x", legacy_layout::TEMP_MARKER)), "t").unwrap();
        fs::write(
            dir.join(format!("Page.md{}123", legacy_layout::TEMP_MARKER)),
            "t",
        )
        .unwrap();
        fs::create_dir_all(dir.join("F")).unwrap();
        fs::write(
            dir.join(format!("F/Sub.md{}abc", legacy_layout::TEMP_MARKER)),
            "t",
        )
        .unwrap();
        fs::write(dir.join("F/.basa-sync-id"), "s").unwrap();
        GitState::new(&dir).commit(&["hub"]).unwrap();
        assert_eq!(lines(&dir, &["ls-files"]), vec!["A.md".to_string()]);
        fs::remove_dir_all(&dir).unwrap();
        let bare = std::env::temp_dir().join(format!("basa-nogit-{}", random_hex(6).unwrap()));
        fs::create_dir_all(&bare).unwrap();
        assert!(
            GitState::new(&bare)
                .commit(&["hub"])
                .unwrap_err()
                .contains("not a git work tree")
        );
        fs::remove_dir_all(&bare).unwrap();
    }

    #[test]
    fn the_worker_commits_after_the_quiet_period_and_on_demand_and_at_stop() {
        let dir = scratch_repo();
        fs::write(dir.join("A.md"), "a").unwrap();
        let worker = GitWorker::start(dir.clone(), Duration::from_millis(300)).unwrap();
        worker.notify("hub", Urgency::Debounced);
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            lines(&dir, &["ls-files"]).is_empty(),
            "not before the quiet period"
        );
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(lines(&dir, &["ls-files"]), vec!["A.md".to_string()]);
        fs::write(dir.join("B.md"), "b").unwrap();
        worker.notify("mac", Urgency::Now);
        std::thread::sleep(Duration::from_millis(1000));
        assert_eq!(lines(&dir, &["ls-files"]).len(), 2);
        fs::write(dir.join("C.md"), "c").unwrap();
        worker.notify("agent", Urgency::Debounced);
        worker.stop();
        assert_eq!(
            lines(&dir, &["ls-files"]).len(),
            3,
            "stop commits what is pending"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    /// An agent writes, then a Mac push lands inside the quiet period. The one commit that covers both
    /// names both, and its author is `hub`; a commit with one writer keeps that writer as author (control).
    #[test]
    fn a_commit_of_several_writers_names_them_all_and_is_authored_by_the_hub() {
        let dir = scratch_repo();
        fs::write(dir.join("Row.md"), "row").unwrap();
        let worker = GitWorker::start(dir.clone(), Duration::from_secs(60)).unwrap();
        worker.notify("agent", Urgency::Debounced);
        fs::write(dir.join("Plan.md"), "plan").unwrap();
        worker.notify("mac", Urgency::Now);
        worker.notify("agent", Urgency::Debounced);
        worker.stop();
        assert_eq!(
            lines(&dir, &["rev-list", "--count", "HEAD"]),
            vec!["1".to_string()],
            "one commit for the window"
        );
        assert_eq!(
            lines(&dir, &["log", "-1", "--format=%s"]),
            vec!["basa hub: changes by agent, mac".to_string()]
        );
        assert_eq!(
            lines(&dir, &["log", "-1", "--format=%an <%ae>"]),
            vec!["hub <hub@basa>".to_string()]
        );

        fs::write(dir.join("Row.md"), "row, again").unwrap();
        GitState::new(&dir).commit(&["agent"]).unwrap();
        assert_eq!(
            lines(&dir, &["log", "-1", "--format=%an %s"]),
            vec!["agent basa hub: changes by agent".to_string()]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    /// The hub's startup commit: `commit_now` returns only once the commit is made, so a notice sent after it starts a
    /// window of its own.
    #[test]
    fn commit_now_returns_after_its_commit_and_a_later_notice_gets_its_own() {
        let dir = scratch_repo();
        fs::write(dir.join("Down.md"), "changed while the hub was down").unwrap();
        let worker = GitWorker::start(dir.clone(), Duration::from_secs(60)).unwrap();
        worker.commit_now("hub");
        assert_eq!(
            lines(&dir, &["log", "--format=%an %s"]),
            vec!["hub basa hub: changes by hub".to_string()]
        );

        fs::write(dir.join("Pushed.md"), "a push").unwrap();
        worker.notify("mac", Urgency::Now);
        worker.stop();
        assert_eq!(
            lines(&dir, &["log", "--format=%an"]),
            vec!["mac".to_string(), "hub".to_string()]
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}
