//! Path grammar and confinement of a vault.
//!
//! - PA-1 `validate_relative`: refuses an empty path, a leading `/`, an empty, `.` or `..` segment, a
//!   backslash, a NUL and more than 4096 bytes; nothing else (no device names, no `:` on Unix).
//! - PA-2 `canonical_root`: the symlink-free absolute folder; `Io` for a missing path, `Invalid` for a file.
//! - PA-3 `resolve`: the lexical join, after the join (or its nearest existing ancestor) resolved inside the root.
//! - PA-4 `resolve_entry`: as `resolve`, but a symlink in the last component is the subject, not followed.
//! - PA-5 `to_relative`: lexical, `/`-separated; `None` for outside, relative or `..` paths.
//! - PA-6 `MAX_PATH_BYTES` is 4096.
//! - PA-7 `display`: the text a person reads; on Windows without the `\\?\` prefix.
//! - PA-8 `Error`: four variants with fixed `Display` texts; `Io` is the `source`.
//! - PA-9 `test_support::TempDir`: a canonical, empty, process-unique folder removed on drop (tests only).
//! - PL-1 on Windows a first segment with `:` (a drive or stream) is refused.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

/// The longest vault-relative path, in bytes.
pub const MAX_PATH_BYTES: usize = 4096;

#[derive(Debug)]
pub enum Error {
    /// `rel` breaks the grammar of PA-1.
    Invalid {
        path: String,
        reason: &'static str,
    },
    /// `rel` resolves outside the vault through a symlink.
    Outside {
        path: String,
    },
    /// A file over the read cap.
    TooLarge {
        path: String,
        size: u64,
        limit: u64,
    },
    Io {
        path: PathBuf,
        source: io::Error,
    },
}

impl Error {
    pub(crate) fn io(path: &Path, source: io::Error) -> Self {
        Error::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Invalid { path, reason } => write!(f, "invalid path {path:?}: {reason}"),
            Error::Outside { path } => write!(f, "path {path:?} is outside the workspace"),
            Error::TooLarge { path, size, limit } => {
                write!(f, "{path:?} is {size} bytes, over the {limit} byte limit")
            }
            Error::Io { path, source } => write!(f, "{}: {source}", path.display()),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// The vault folder with every symlink resolved (PA-2); it keys the state directory and the lock.
pub fn canonical_root(dir: &Path) -> Result<PathBuf> {
    let canonical = fs::canonicalize(dir).map_err(|e| Error::io(dir, e))?;
    if canonical.is_dir() {
        return Ok(canonical);
    }
    let path = dir.to_string_lossy().into_owned();
    Err(Error::Invalid {
        path,
        reason: "the workspace is not a folder",
    })
}

/// The reason `rel` is not a vault-relative path, if it is not one (PA-1).
fn violation(rel: &str) -> Option<&'static str> {
    type Rule = (fn(&str) -> bool, &'static str);
    const WHOLE: [Rule; 5] = [
        (|s| s.is_empty(), "empty path"),
        (|s| s.starts_with('/'), "path is absolute"),
        (
            |s| s.len() > MAX_PATH_BYTES,
            "path is longer than 4096 bytes",
        ),
        (|s| s.contains('\\'), "path contains a backslash"),
        (|s| s.contains('\0'), "path contains a NUL byte"),
    ];
    if let Some((_, reason)) = WHOLE.iter().find(|(broken, _)| broken(rel)) {
        return Some(reason);
    }
    let segment = rel.split('/').find_map(|segment| match segment {
        "" => Some("path has an empty segment"),
        "." => Some("path has a `.` segment"),
        ".." => Some("path has a `..` segment"),
        _ => None,
    });
    segment.or_else(|| {
        // `Path::join("C:/x")` replaces the root on Windows (PL-1).
        let prefixed = rel
            .split('/')
            .next()
            .is_some_and(|first| first.contains(':'));
        (cfg!(windows) && prefixed).then_some("path has a drive or stream prefix")
    })
}

/// Whether `rel` is a vault-relative path with `/` separators (PA-1).
pub fn validate_relative(rel: &str) -> Result<()> {
    match violation(rel) {
        None => Ok(()),
        Some(reason) => Err(Error::Invalid {
            path: rel.to_owned(),
            reason,
        }),
    }
}

/// `root/rel` when it stays inside `root` once symlinks are resolved. With `follow_last` a symlink as the
/// last component is resolved too (PA-3); without, only the folders above the entry are (PA-4).
fn confine(root: &Path, rel: &str, follow_last: bool) -> Result<PathBuf> {
    validate_relative(rel)?;
    let joined = root.join(rel);
    let mut probe = if follow_last {
        joined.as_path()
    } else {
        joined.parent().unwrap_or(root)
    };
    loop {
        match fs::canonicalize(probe) {
            Ok(real) if real.starts_with(root) => return Ok(joined),
            Ok(_) => {
                return Err(Error::Outside {
                    path: rel.to_owned(),
                });
            }
            Err(error) if probe == root => return Err(Error::io(root, error)),
            // The entry exists but does not resolve: a dangling or looping link.
            Err(error) if fs::symlink_metadata(probe).is_ok() => {
                return Err(Error::io(&joined, error));
            }
            // A path to create, or below a file: the nearest existing ancestor decides.
            Err(_) => probe = probe.parent().unwrap_or(root),
        }
    }
}

/// `root/rel`, confined to the vault, for an operation on what the path leads to (PA-3).
pub fn resolve(root: &Path, rel: &str) -> Result<PathBuf> {
    confine(root, rel, true)
}

/// `root/rel`, confined to the vault, for an operation on the entry itself (PA-4).
pub fn resolve_entry(root: &Path, rel: &str) -> Result<PathBuf> {
    confine(root, rel, false)
}

/// The vault-relative form of `absolute`, by its text alone (PA-5).
pub fn to_relative(root: &Path, absolute: &Path) -> Option<String> {
    let parts: Option<Vec<&str>> = absolute
        .strip_prefix(root)
        .ok()?
        .components()
        .map(|part| match part {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    Some(parts?.join("/"))
}

/// The path as a person reads it: lossy text, without the Windows verbatim prefix (PA-7).
pub fn display(path: &Path) -> String {
    let text = path.to_string_lossy();
    if !cfg!(windows) {
        return text.into_owned();
    }
    match (text.strip_prefix(r"\\?\UNC\"), text.strip_prefix(r"\\?\")) {
        (Some(share), _) => format!(r"\\{share}"),
        (None, Some(local)) => local.to_owned(),
        (None, None) => text.into_owned(),
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    /// A new empty canonical folder under the system temporary folder, removed on drop (PA-9).
    pub struct TempDir(PathBuf);

    impl TempDir {
        pub fn new(label: &str) -> Self {
            let n = NEXT.fetch_add(1, Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("basa-vault-{label}-{}-{n}", std::process::id()));
            fs::create_dir_all(&dir).expect("create the temporary folder");
            TempDir(fs::canonicalize(dir).expect("canonicalize the temporary folder"))
        }

        pub fn path(&self) -> &Path {
            &self.0
        }

        pub fn write(&self, rel: &str, bytes: &[u8]) {
            let file = self.0.join(rel);
            fs::create_dir_all(file.parent().expect("a file has a parent")).unwrap();
            fs::write(file, bytes).unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::TempDir;
    use super::*;
    use std::error::Error as _;

    fn reason(rel: &str) -> Option<&'static str> {
        match validate_relative(rel) {
            Err(Error::Invalid { reason, .. }) => Some(reason),
            _ => None,
        }
    }

    #[test]
    fn the_grammar_refuses_exactly_the_listed_shapes() {
        let long = "a".repeat(MAX_PATH_BYTES + 1);
        let refused = [
            ("", "empty path"),
            ("/abs", "path is absolute"),
            ("//host/share", "path is absolute"),
            ("a//b", "path has an empty segment"),
            ("a/", "path has an empty segment"),
            (".", "path has a `.` segment"),
            ("a/./b", "path has a `.` segment"),
            ("..", "path has a `..` segment"),
            ("a/../b", "path has a `..` segment"),
            ("a\\b", "path contains a backslash"),
            ("a\0b", "path contains a NUL byte"),
            (long.as_str(), "path is longer than 4096 bytes"),
        ];
        for (rel, expected) in refused {
            assert_eq!(reason(rel), Some(expected), "{rel:?}");
        }
        let exactly_max = "a".repeat(MAX_PATH_BYTES);
        let segment = "x".repeat(256);
        for rel in [
            "Projects/Alpha.md",
            ".trash/x.md",
            " a ",
            "a.",
            "..a",
            "a?*|<\">b",
            "한/😀.md",
        ] {
            assert!(validate_relative(rel).is_ok(), "{rel:?}");
        }
        assert!(validate_relative(&exactly_max).is_ok());
        assert!(validate_relative(&segment).is_ok());
        // `C:/x` is a name on Unix and a prefix on Windows.
        assert_eq!(validate_relative("C:/x").is_err(), cfg!(windows));
        assert_eq!(validate_relative("a:b").is_err(), cfg!(windows));
    }

    #[test]
    fn the_four_errors_read_as_the_contract_says() {
        let invalid = Error::Invalid {
            path: "a/../b".into(),
            reason: "path has a `..` segment",
        };
        assert_eq!(
            invalid.to_string(),
            "invalid path \"a/../b\": path has a `..` segment"
        );
        assert_eq!(
            Error::Outside { path: "e/x".into() }.to_string(),
            "path \"e/x\" is outside the workspace"
        );
        let large = Error::TooLarge {
            path: "big".into(),
            size: 33_554_433,
            limit: 33_554_432,
        };
        assert_eq!(
            large.to_string(),
            "\"big\" is 33554433 bytes, over the 33554432 byte limit"
        );
        let missing = Error::io(Path::new("/x/y"), io::Error::from(io::ErrorKind::NotFound));
        assert_eq!(
            missing.to_string(),
            format!("/x/y: {}", io::Error::from(io::ErrorKind::NotFound))
        );
        assert!(
            missing
                .source()
                .is_some_and(|s| s.downcast_ref::<io::Error>().is_some())
        );
        assert!(invalid.source().is_none());
    }

    #[test]
    fn a_root_is_canonical_whatever_its_spelling() {
        let dir = TempDir::new("root");
        dir.write("v/sub/a.md", b"a");
        let vault = dir.path().join("v");
        // spelled from the text a person reads: Windows does not normalize a `\\?\` path, so `/` or `..` there is a name
        let spellings = [
            vault.clone(),
            PathBuf::from(format!("{}/", display(&vault))),
            Path::new(&display(&vault)).join("sub/.."),
        ];
        for spelling in &spellings {
            assert_eq!(canonical_root(spelling).unwrap(), vault, "{spelling:?}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&vault, dir.path().join("link")).unwrap();
            assert_eq!(canonical_root(&dir.path().join("link")).unwrap(), vault);
        }
        let missing = dir.path().join("nope");
        match canonical_root(&missing) {
            Err(Error::Io { path, source }) => {
                assert_eq!((path, source.kind()), (missing, io::ErrorKind::NotFound));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            canonical_root(Path::new("")),
            Err(Error::Io { source, .. }) if source.kind() == io::ErrorKind::NotFound
        ));
        let file = vault.join("sub/a.md");
        assert!(matches!(
            canonical_root(&file),
            Err(Error::Invalid {
                reason: "the workspace is not a folder",
                ..
            })
        ));
    }

    #[cfg(unix)]
    mod confinement {
        use super::*;
        use std::os::unix::fs::symlink;

        struct Fixture {
            _dir: TempDir,
            root: PathBuf,
        }

        fn fixture() -> Fixture {
            let dir = TempDir::new("confine");
            dir.write("vault/a.md", b"a");
            dir.write("vault/sub/b.md", b"b");
            dir.write("outside/secret.txt", b"s");
            let (vault, outside) = (dir.path().join("vault"), dir.path().join("outside"));
            symlink(&outside, vault.join("escape")).unwrap();
            symlink(outside.join("secret.txt"), vault.join("leak.md")).unwrap();
            symlink("a.md", vault.join("inner.md")).unwrap();
            symlink("nowhere.md", vault.join("dangling.md")).unwrap();
            Fixture {
                root: canonical_root(&vault).unwrap(),
                _dir: dir,
            }
        }

        #[test]
        fn resolve_follows_the_last_link_and_resolve_entry_does_not() {
            let f = fixture();
            for rel in [
                "escape",
                "escape/secret.txt",
                "escape/newfile.txt",
                "escape/new/dir/f.txt",
                "leak.md",
            ] {
                assert!(
                    matches!(resolve(&f.root, rel), Err(Error::Outside { .. })),
                    "{rel}"
                );
            }
            for rel in [
                "missing.md",
                "new/file.md",
                "inner.md",
                "a.md",
                "sub",
                "a.md/x",
            ] {
                assert_eq!(resolve(&f.root, rel).unwrap(), f.root.join(rel), "{rel}");
            }
            assert!(matches!(
                resolve(&f.root, "dangling.md"),
                Err(Error::Io { path, source })
                    if path == f.root.join("dangling.md") && source.kind() == io::ErrorKind::NotFound
            ));
            for rel in ["escape", "leak.md", "dangling.md", "inner.md", "missing.md"] {
                assert_eq!(
                    resolve_entry(&f.root, rel).unwrap(),
                    f.root.join(rel),
                    "{rel}"
                );
            }
            for rel in [
                "escape/secret.txt",
                "escape/newfile.txt",
                "escape/new/dir/f.txt",
            ] {
                assert!(
                    matches!(resolve_entry(&f.root, rel), Err(Error::Outside { .. })),
                    "{rel}"
                );
            }
            assert!(matches!(
                resolve(&f.root, "../x"),
                Err(Error::Invalid { .. })
            ));
        }
    }

    #[test]
    fn to_relative_is_lexical() {
        let root = Path::new("/vault");
        let cases = [
            ("/vault/a.md", Some("a.md")),
            ("/vault/sub/b.md", Some("sub/b.md")),
            ("/vault", Some("")),
            ("/vault/sub/", Some("sub")),
            ("/vault/missing/x", Some("missing/x")),
            ("/vault/sub/../a.md", None),
            ("/vaultx/a.md", None),
            ("/elsewhere/a.md", None),
            ("rel/x", None),
            ("/", None),
        ];
        for (path, expected) in cases {
            assert_eq!(
                to_relative(root, Path::new(path)).as_deref(),
                expected,
                "{path}"
            );
        }
    }

    #[test]
    fn display_is_the_text_of_the_path() {
        if !cfg!(windows) {
            for text in ["/a b/ü", "", "/private/tmp/v"] {
                assert_eq!(display(Path::new(text)), text);
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn display_drops_the_verbatim_prefix_and_a_drive_prefix_is_refused() {
        assert_eq!(display(Path::new(r"\\?\C:\Users\x")), r"C:\Users\x");
        assert_eq!(display(Path::new(r"\\?\UNC\srv\share")), r"\\srv\share");
        assert!(matches!(
            resolve(Path::new(r"C:\vault"), "C:/x"),
            Err(Error::Invalid { .. })
        ));
    }

    #[test]
    fn temp_dirs_are_distinct_canonical_and_removed_on_drop() {
        let (a, b) = (TempDir::new("label-one"), TempDir::new("label-one"));
        assert_ne!(a.path(), b.path());
        assert_eq!(fs::canonicalize(a.path()).unwrap(), a.path());
        assert_eq!(fs::read_dir(b.path()).unwrap().count(), 0);
        a.write("x/y/z.md", b"zz");
        a.write("top.md", b"t");
        a.write("top.md", b"t2");
        assert_eq!(fs::read(a.path().join("top.md")).unwrap(), b"t2");
        let gone = a.path().to_path_buf();
        drop(a);
        assert!(!gone.exists());
    }
}
