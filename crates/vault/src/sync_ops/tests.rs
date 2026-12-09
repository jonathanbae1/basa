use super::*;
use crate::journal::Phase;
use crate::paths::test_support::TempDir;
use crate::read::sha256_hex;
use crate::session::OpenOptions;
use basa_core::ops::{Change, Snapshot, WriteRequest};
use std::path::PathBuf;

struct Fx {
    outer: TempDir,
    n: std::cell::Cell<u32>,
}

impl Fx {
    fn new(files: &[(&str, &[u8])]) -> (Fx, Vault) {
        let outer = TempDir::new("syncops");
        std::fs::create_dir_all(outer.path().join("vault")).unwrap();
        for (rel, bytes) in files {
            outer.write(&format!("vault/{rel}"), bytes);
        }
        let fx = Fx {
            outer,
            n: std::cell::Cell::new(0),
        };
        let vault = Vault::open(
            &fx.root(),
            OpenOptions {
                state_root: Some(fx.outer.path().join("state")),
            },
        )
        .unwrap();
        (fx, vault)
    }

    fn root(&self) -> PathBuf {
        self.outer.path().join("vault")
    }

    fn read(&self, rel: &str) -> Vec<u8> {
        std::fs::read(self.root().join(rel)).unwrap()
    }

    fn exists(&self, rel: &str) -> bool {
        std::fs::symlink_metadata(self.root().join(rel)).is_ok()
    }

    /// Every file of the vault, vault-relative and sorted (folders excluded).
    fn files(&self) -> Vec<String> {
        fn visit(root: &Path, dir: &Path, out: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    visit(root, &path, out);
                } else {
                    out.push(crate::paths::to_relative(root, &path).unwrap());
                }
            }
        }
        let mut out = Vec::new();
        visit(&self.root(), &self.root(), &mut out);
        out.sort();
        out
    }

    /// The names directly in `dir`, files and folders.
    fn names(&self, dir: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.root().join(dir))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// A file outside the vault that `sync_put_file` can read from.
    fn source(&self, bytes: &[u8]) -> PathBuf {
        self.n.set(self.n.get() + 1);
        let rel = format!("incoming/{}", self.n.get());
        self.outer.write(&rel, bytes);
        self.outer.path().join(rel)
    }
}

fn page(id: &str, body: &str) -> Vec<u8> {
    format!("---\nid: {id}\n---\n{body}\n").into_bytes()
}

fn mv(id: Option<&str>, from: &str, to: &str, base_bytes: &[u8]) -> SyncMove {
    SyncMove {
        id: id.map(str::to_owned),
        from: from.to_owned(),
        to: to.to_owned(),
        base: sha256_hex(base_bytes),
    }
}

fn put(vault: &mut Vault, fx: &Fx, path: &str, base: Option<&[u8]>, bytes: &[u8]) -> WriteOutcome {
    let source = fx.source(bytes);
    vault.sync_put_file(path, base.map(sha256_hex), &source, "hub", Some("dev:1"))
}

// ---- sync_put_file ----------------------------------------------------------------------

#[test]
fn put_file_creates_a_file_in_a_new_folder_and_journals_both_phases() {
    let (fx, mut vault) = Fx::new(&[]);
    let out = put(&mut vault, &fx, "img/new/pic.png", None, b"PNG1");
    assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
    assert_eq!(out.revision.as_deref(), Some(sha256_hex(b"PNG1").as_str()));
    assert_eq!(fx.read("img/new/pic.png"), b"PNG1");
    assert_eq!(fx.files(), ["img/new/pic.png"], "no temp file");
    let commits = vault.journal.commits_with_op("dev:1").unwrap();
    let intents = vault.journal.intents_with_op("dev:1").unwrap();
    assert_eq!((commits.len(), intents.len()), (1, 1));
    assert_eq!(commits[0].kind, Kind::Created);
    assert_eq!(commits[0].writer, "hub");
    assert_eq!(commits[0].old, None);
    assert_eq!(commits[0].phase, Phase::Commit);
    assert_eq!(
        vault.class_of("img/new/pic.png", &sha256_hex(b"PNG1")),
        Some(basa_core::ops::WriterClass::Coordinated)
    );
}

#[test]
fn put_file_replaces_the_base_and_a_repeat_is_a_noop() {
    let (fx, mut vault) = Fx::new(&[("a.bin", b"v1")]);
    let out = put(&mut vault, &fx, "a.bin", Some(b"v1"), b"v2");
    assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
    assert!(!out.noop);
    assert_eq!(fx.read("a.bin"), b"v2");
    assert_eq!(
        vault.journal.commits_with_op("dev:1").unwrap()[0].kind,
        Kind::Applied
    );
    // The same push again: the file is already v2, the base is stale, the bytes are equal.
    let again = put(&mut vault, &fx, "a.bin", Some(b"v1"), b"v2");
    assert_eq!(again.outcome, Outcome::Applied, "{again:?}");
    assert!(again.noop);
    assert_eq!(fx.files(), ["a.bin"]);
    // And with the base equal to the bytes already there.
    let same = put(&mut vault, &fx, "a.bin", Some(b"v2"), b"v2");
    assert!(same.noop && same.outcome == Outcome::Applied);
}

#[test]
fn put_file_with_a_stale_base_writes_the_d15_copy() {
    let (fx, mut vault) = Fx::new(&[("img/pic.png", b"ours")]);
    let out = put(&mut vault, &fx, "img/pic.png", Some(b"the base"), b"theirs");
    assert_eq!(out.outcome, Outcome::Conflict, "{out:?}");
    assert_eq!(fx.read("img/pic.png"), b"ours", "the file is untouched");
    let name = out.conflict.clone().unwrap().file.unwrap();
    let date = journal::utc_date(journal::unix_ms());
    assert_eq!(name, format!("pic (conflict hub {date}).png"));
    assert_eq!(fx.read(&format!("img/{name}")), b"theirs");
    assert_eq!(out.revision.as_deref(), Some(sha256_hex(b"ours").as_str()));
    assert_eq!(out.against, out.revision);
    assert_eq!(fx.names("img"), [name.as_str(), "pic.png"]);
    // A second conflict the same day takes the next number.
    let second = put(
        &mut vault,
        &fx,
        "img/pic.png",
        Some(b"the base"),
        b"theirs again",
    );
    let second_name = second.conflict.unwrap().file.unwrap();
    assert_eq!(second_name, format!("pic (conflict hub {date} 2).png"));
    // Both lines of each copy carry the tag.
    let tagged = vault.journal.commits_with_op("dev:1").unwrap();
    assert!(tagged.iter().all(|l| l.kind == Kind::ConflictCopy));
    assert_eq!(tagged.len(), 2);
    assert_eq!(vault.journal.intents_with_op("dev:1").unwrap().len(), 2);
}

#[test]
fn put_file_conflict_name_is_exact_and_reject_writes_nothing() {
    let (fx, mut vault) = Fx::new(&[("pic.png", b"ours")]);
    let source = fx.source(b"theirs");
    let name = "pic (conflict phone 2026-11-14).png";
    let out = vault.sync_put_file_with(
        "pic.png",
        Some(sha256_hex(b"base")),
        &source,
        "hub",
        Some("dev:2"),
        OnConflict::Copy,
        Some(name),
    );
    assert_eq!(out.outcome, Outcome::Conflict, "{out:?}");
    assert_eq!(out.conflict.unwrap().file.as_deref(), Some(name));
    assert_eq!(fx.read(name), b"theirs");

    // A taken name is a rejection, a bad name is invalid; neither changes anything.
    let taken = vault.sync_put_file_with(
        "pic.png",
        Some(sha256_hex(b"base")),
        &source,
        "hub",
        None,
        OnConflict::Copy,
        Some(name),
    );
    assert_eq!(taken.code, Some(RejectCode::Exists), "{taken:?}");
    for bad in ["", "a/b.png", ".hidden", "pic.png", "x\\y"] {
        let out = vault.sync_put_file_with(
            "pic.png",
            Some(sha256_hex(b"base")),
            &source,
            "hub",
            None,
            OnConflict::Copy,
            Some(bad),
        );
        assert_eq!(out.code, Some(RejectCode::Invalid), "{bad:?}: {out:?}");
    }
    assert_eq!(fx.files().len(), 2);

    // Reject: no copy, no journal line, the file as it was.
    let (fx, mut vault) = Fx::new(&[("pic.png", b"ours")]);
    let source = fx.source(b"theirs");
    let out = vault.sync_put_file_with(
        "pic.png",
        Some(sha256_hex(b"base")),
        &source,
        "sync",
        Some("dev:3"),
        OnConflict::Reject,
        None,
    );
    assert_eq!(out.outcome, Outcome::Rejected, "{out:?}");
    assert_eq!(out.code, Some(RejectCode::Conflict));
    assert_eq!(fx.files(), ["pic.png"]);
    assert_eq!(fx.read("pic.png"), b"ours");
    assert!(vault.journal.intents_with_op("dev:3").unwrap().is_empty());
}

#[test]
fn put_file_recreates_a_file_deleted_since_the_base_and_keeps_both_creations() {
    let (fx, mut vault) = Fx::new(&[("both.bin", b"hub's")]);
    let out = put(&mut vault, &fx, "gone/x.bin", Some(b"old"), b"device edit");
    assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
    assert_eq!(out.detail.as_ref().unwrap()["restored"], true);
    assert_eq!(fx.read("gone/x.bin"), b"device edit");
    // Two creations of one path: different bytes conflict, identical bytes do not.
    let clash = put(&mut vault, &fx, "both.bin", None, b"device's");
    assert_eq!(clash.outcome, Outcome::Conflict, "{clash:?}");
    let same = put(&mut vault, &fx, "both.bin", None, b"hub's");
    assert!(same.noop && same.outcome == Outcome::Applied, "{same:?}");
}

#[test]
fn put_file_refuses_pages_hidden_paths_and_unreadable_sources_without_a_trace() {
    let (fx, mut vault) = Fx::new(&[]);
    let source = fx.source(b"x");
    for path in [
        "Page.md",
        ".git/config",
        "a/../b.png",
        "/abs.png",
        ".basa-tmp-0123456789ab",
        "dir/.basa-sync-x",
    ] {
        let out = vault.sync_put_file(path, None, &source, "hub", None);
        assert_eq!(out.code, Some(RejectCode::Invalid), "{path}: {out:?}");
    }
    let missing = fx.outer.path().join("incoming/nope");
    let out = vault.sync_put_file("new/dir/f.bin", None, &missing, "hub", None);
    assert_eq!(out.code, Some(RejectCode::Io), "{out:?}");
    let out = vault.sync_put_file("f.bin", None, &source, "bad writer!", None);
    assert_eq!(out.code, Some(RejectCode::Invalid), "{out:?}");
    let out = vault.sync_put_file("f.bin", Some("nothex".into()), &source, "hub", None);
    assert_eq!(out.code, Some(RejectCode::Invalid), "{out:?}");
    assert!(fx.files().is_empty());
    assert!(!fx.exists("new"), "no folder for a write that failed");
}

#[test]
fn a_conflict_copy_page_file_is_an_opaque_file_to_put() {
    let (fx, mut vault) = Fx::new(&[("A.md", b"a")]);
    let name = "A (conflict bob 2026-11-14 101010).md";
    let out = put(&mut vault, &fx, name, None, b"theirs");
    assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
    assert_eq!(fx.read(name), b"theirs");
}

// ---- sync_delete ------------------------------------------------------------------------

#[test]
fn delete_removes_the_base_journals_it_and_prunes_empty_folders() {
    let (fx, mut vault) = Fx::new(&[
        ("a/b/c.bin", b"c"),
        ("keep.bin", b"k"),
        ("a/other.bin", b"o"),
    ]);
    let out = vault.sync_delete("a/b/c.bin", sha256_hex(b"c"), "hub", Some("dev:5"));
    assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
    assert_eq!(out.revision, None);
    assert_eq!(fx.files(), ["a/other.bin", "keep.bin"]);
    assert!(!fx.exists("a/b"), "the empty folder went");
    assert!(fx.exists("a"), "a folder with a file stays");
    let commits = vault.journal.commits_with_op("dev:5").unwrap();
    let intents = vault.journal.intents_with_op("dev:5").unwrap();
    assert_eq!((commits.len(), intents.len()), (1, 1));
    assert_eq!(commits[0].kind, Kind::Deleted);
    assert_eq!(commits[0].old, Some(sha256_hex(b"c")));
    assert_eq!(commits[0].new, None);

    // The root and `.trash/` are never removed.
    let out = vault.sync_delete("keep.bin", sha256_hex(b"k"), "hub", None);
    assert_eq!(out.outcome, Outcome::Applied);
    assert!(fx.root().is_dir());
    let (fx, mut vault) = Fx::new(&[(".trash/Old.md", b"old")]);
    let out = vault.sync_delete(".trash/Old.md", sha256_hex(b"old"), "hub", None);
    assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
    assert!(fx.exists(".trash"), "the trash folder stays");
}

#[test]
fn delete_of_an_edited_file_is_a_conflict_that_removes_nothing_and_writes_no_copy() {
    let (fx, mut vault) = Fx::new(&[("p.md", b"edited on the hub")]);
    let out = vault.sync_delete("p.md", sha256_hex(b"the base"), "hub", Some("dev:6"));
    assert_eq!(out.outcome, Outcome::Conflict, "{out:?}");
    assert_eq!(out.conflict.as_ref().unwrap().file, None);
    assert_eq!(
        out.revision.as_deref(),
        Some(sha256_hex(b"edited on the hub").as_str())
    );
    assert_eq!(fx.files(), ["p.md"]);
    assert!(vault.journal.intents_with_op("dev:6").unwrap().is_empty());
    // Already gone is the state the caller wants.
    let gone = vault.sync_delete("never.md", sha256_hex(b"x"), "hub", None);
    assert!(gone.noop && gone.outcome == Outcome::Applied, "{gone:?}");
}

// ---- sync_move_group --------------------------------------------------------------------

fn no_park_files(fx: &Fx) {
    let leftover: Vec<String> = fx
        .files()
        .into_iter()
        .chain(fx.names(""))
        .filter(|name| name.contains(".basa-sync-") || name.contains(".basa-tmp-"))
        .collect();
    assert!(leftover.is_empty(), "left behind: {leftover:?}");
}

fn applied(results: &[SyncMoveResult]) {
    for r in results {
        assert_eq!(r.outcome, Outcome::Applied, "{r:?}");
    }
}

#[test]
fn a_swap_of_two_pages_succeeds_and_leaves_no_temporary_name() {
    let a = page("id-a", "alpha");
    let b = page("id-b", "beta");
    let (fx, mut vault) = Fx::new(&[("A.md", &a), ("B.md", &b)]);
    let results = vault.sync_move_group(
        &[
            mv(Some("id-a"), "A.md", "B.md", &a),
            mv(Some("id-b"), "B.md", "A.md", &b),
        ],
        "hub",
        Some("dev:10"),
    );
    applied(&results);
    assert_eq!(results[0].path, "B.md");
    assert_eq!(results[0].revision, Some(sha256_hex(&a)));
    assert_eq!(fx.read("B.md"), a);
    assert_eq!(fx.read("A.md"), b);
    no_park_files(&fx);
    assert_eq!(fx.files(), ["A.md", "B.md"]);
    // Four changes, each with both phases tagged: `deleted` and `created` for each page.
    let commits = vault.journal.commits_with_op("dev:10").unwrap();
    let intents = vault.journal.intents_with_op("dev:10").unwrap();
    assert_eq!((commits.len(), intents.len()), (4, 4));
    assert_eq!(
        commits.iter().filter(|l| l.kind == Kind::Deleted).count(),
        2
    );
    assert!(commits.iter().all(|l| l.writer == "hub"));
    // The index follows the ids.
    assert_eq!(vault.index.state.pages["id-a"].path, "B.md");
    assert_eq!(vault.index.state.pages["id-b"].path, "A.md");
}

#[test]
fn a_case_only_rename_succeeds_on_this_volume() {
    let a = page("id-a", "alpha");
    let (fx, mut vault) = Fx::new(&[("Notes/Alpha.md", &a)]);
    let results = vault.sync_move_group(
        &[mv(Some("id-a"), "Notes/Alpha.md", "Notes/alpha.md", &a)],
        "hub",
        Some("dev:11"),
    );
    applied(&results);
    assert_eq!(
        fx.names("Notes"),
        ["alpha.md"],
        "the new spelling, one file"
    );
    assert_eq!(fx.read("Notes/alpha.md"), a);
    no_park_files(&fx);
    assert_eq!(vault.index.state.pages["id-a"].path, "Notes/alpha.md");
    assert_eq!(vault.journal.commits_with_op("dev:11").unwrap().len(), 2);
}

#[test]
fn a_chain_and_a_three_cycle_are_ordered_without_overwriting() {
    let (p, q, r, s) = (
        page("p", "1"),
        page("q", "2"),
        page("r", "3"),
        page("s", "4"),
    );
    let (fx, mut vault) = Fx::new(&[("P.md", &p), ("Q.md", &q), ("R.md", &r), ("S.md", &s)]);
    // P to Q to R to P is a cycle; S moves on its own.
    let results = vault.sync_move_group(
        &[
            mv(Some("p"), "P.md", "Q.md", &p),
            mv(Some("q"), "Q.md", "R.md", &q),
            mv(Some("r"), "R.md", "P.md", &r),
            mv(Some("s"), "S.md", "d/S2.md", &s),
        ],
        "hub",
        None,
    );
    applied(&results);
    assert_eq!(fx.read("Q.md"), p);
    assert_eq!(fx.read("R.md"), q);
    assert_eq!(fx.read("P.md"), r);
    assert_eq!(fx.read("d/S2.md"), s);
    no_park_files(&fx);
    // A plain chain with no cycle: A to B, B to C.
    let (a, b) = (page("a", "x"), page("b", "y"));
    let (fx, mut vault) = Fx::new(&[("A.md", &a), ("B.md", &b)]);
    let results = vault.sync_move_group(
        &[
            mv(Some("a"), "A.md", "B.md", &a),
            mv(Some("b"), "B.md", "C.md", &b),
        ],
        "hub",
        None,
    );
    applied(&results);
    assert_eq!(fx.files(), ["B.md", "C.md"]);
    assert_eq!(fx.read("B.md"), a);
    assert_eq!(fx.read("C.md"), b);
}

#[test]
fn a_group_with_one_bad_precondition_moves_nothing() {
    let a = page("id-a", "alpha");
    let b = page("id-b", "beta");
    let (fx, mut vault) = Fx::new(&[("A.md", &a), ("B.md", &b)]);
    let results = vault.sync_move_group(
        &[
            mv(Some("id-a"), "A.md", "A2.md", &a),
            mv(Some("ghost"), "Ghost.md", "Ghost2.md", b"whatever"),
            mv(Some("id-b"), "B.md", "B2.md", &b),
        ],
        "hub",
        Some("dev:12"),
    );
    assert_eq!(fx.files(), ["A.md", "B.md"], "nothing moved");
    assert_eq!(results[0].outcome, Outcome::Rejected);
    assert_eq!(results[0].reason.as_deref(), Some("group_aborted"));
    assert_eq!(
        results[1].code,
        Some(RejectCode::NotFound),
        "{:?}",
        results[1]
    );
    assert_eq!(results[2].reason.as_deref(), Some("group_aborted"));
    assert!(vault.journal.intents_with_op("dev:12").unwrap().is_empty());
    no_park_files(&fx);
}

#[test]
fn a_page_edited_since_its_base_still_moves_and_its_content_is_untouched() {
    let a = page("id-a", "alpha");
    let edited = page("id-a", "alpha EDITED on the hub");
    let (fx, mut vault) = Fx::new(&[("A.md", &edited)]);
    let results = vault.sync_move_group(
        &[mv(Some("id-a"), "A.md", "Notes/A2.md", &a)],
        "hub",
        Some("dev:20"),
    );
    applied(&results);
    assert_eq!(results[0].path, "Notes/A2.md");
    assert_eq!(
        results[0].revision,
        Some(sha256_hex(&edited)),
        "the revision it holds now"
    );
    assert_eq!(fx.files(), ["Notes/A2.md"]);
    assert_eq!(
        fx.read("Notes/A2.md"),
        edited,
        "the content follows the id unchanged"
    );
    let commits = vault.journal.commits_with_op("dev:20").unwrap();
    assert!(
        commits
            .iter()
            .all(|l| l.old == Some(sha256_hex(&edited)) || l.new == Some(sha256_hex(&edited)))
    );
    // The same group again is a replay, whatever the page holds by then.
    let again = vault.sync_move_group(
        &[mv(Some("id-a"), "A.md", "Notes/A2.md", &a)],
        "hub",
        Some("dev:20"),
    );
    assert!(
        again[0].noop && again[0].outcome == Outcome::Applied,
        "{:?}",
        again[0]
    );
}

#[test]
fn a_page_that_is_somewhere_else_is_a_conflict_and_nothing_moves() {
    let a = page("id-a", "alpha");
    let b = page("id-b", "b");
    let (fx, mut vault) = Fx::new(&[("A.md", &a), ("Elsewhere/B.md", &b)]);
    let results = vault.sync_move_group(
        &[
            mv(Some("id-a"), "A.md", "A2.md", &a),
            mv(Some("id-b"), "B.md", "B2.md", &b),
        ],
        "hub",
        None,
    );
    assert_eq!(results[1].outcome, Outcome::Conflict, "{:?}", results[1]);
    assert_eq!(results[1].reason.as_deref(), Some("moved_elsewhere"));
    assert_eq!(results[1].path, "Elsewhere/B.md", "where the hub has it");
    assert_eq!(results[0].reason.as_deref(), Some("group_aborted"));
    assert_eq!(fx.files(), ["A.md", "Elsewhere/B.md"]);
}

#[test]
fn a_destination_held_by_another_file_rejects_the_group() {
    let a = page("id-a", "alpha");
    let (fx, mut vault) = Fx::new(&[("A.md", &a), ("Taken.md", b"someone else's")]);
    let results = vault.sync_move_group(&[mv(Some("id-a"), "A.md", "Taken.md", &a)], "hub", None);
    assert_eq!(
        results[0].code,
        Some(RejectCode::Exists),
        "{:?}",
        results[0]
    );
    assert_eq!(results[0].reason.as_deref(), Some("destination_exists"));
    assert_eq!(fx.read("Taken.md"), b"someone else's");
    assert_eq!(fx.read("A.md"), a);
    // A file in the way of a folder.
    let (fx, mut vault) = Fx::new(&[("A.md", &a), ("Dir", b"a file named like a folder")]);
    let results = vault.sync_move_group(&[mv(Some("id-a"), "A.md", "Dir/A.md", &a)], "hub", None);
    assert_eq!(
        results[0].code,
        Some(RejectCode::Exists),
        "{:?}",
        results[0]
    );
    assert_eq!(fx.files(), ["A.md", "Dir"]);
}

#[test]
fn a_replayed_group_is_applied_with_nothing_done() {
    let a = page("id-a", "alpha");
    let b = page("id-b", "beta");
    let (fx, mut vault) = Fx::new(&[("A.md", &a), ("B.md", &b)]);
    let group = [
        mv(Some("id-a"), "A.md", "B.md", &a),
        mv(Some("id-b"), "B.md", "A.md", &b),
    ];
    applied(&vault.sync_move_group(&group, "hub", Some("dev:13")));
    let lines = vault.journal.commits_with_op("dev:13").unwrap().len();
    let again = vault.sync_move_group(&group, "hub", Some("dev:13"));
    applied(&again);
    assert!(again.iter().all(|r| r.noop), "{again:?}");
    assert_eq!(fx.read("B.md"), a);
    assert_eq!(fx.read("A.md"), b);
    assert_eq!(
        vault.journal.commits_with_op("dev:13").unwrap().len(),
        lines
    );
}

#[test]
fn a_page_move_and_a_file_move_share_one_group_and_two_files_swap() {
    let a = page("id-a", "alpha");
    let (fx, mut vault) = Fx::new(&[
        ("Docs/A.md", &a),
        ("img/one.png", b"ONE"),
        ("img/two.png", b"TWO"),
        ("old/pic.png", b"PIC"),
    ]);
    let results = vault.sync_move_group(
        &[
            mv(Some("id-a"), "Docs/A.md", "Moved/A.md", &a),
            mv(None, "old/pic.png", "new/pic.png", b"PIC"),
            mv(None, "img/one.png", "img/two.png", b"ONE"),
            mv(None, "img/two.png", "img/one.png", b"TWO"),
        ],
        "hub",
        Some("dev:14"),
    );
    applied(&results);
    assert_eq!(results[0].id.as_deref(), Some("id-a"));
    assert_eq!(results[1].id, None);
    assert_eq!(
        fx.files(),
        ["Moved/A.md", "img/one.png", "img/two.png", "new/pic.png"]
    );
    assert_eq!(fx.read("img/one.png"), b"TWO");
    assert_eq!(fx.read("img/two.png"), b"ONE");
    assert_eq!(fx.read("new/pic.png"), b"PIC");
    assert!(
        !fx.exists("Docs") && !fx.exists("old"),
        "emptied folders are removed"
    );
    no_park_files(&fx);
    assert_eq!(vault.journal.commits_with_op("dev:14").unwrap().len(), 8);
}

#[test]
fn a_file_that_is_not_the_synced_revision_does_not_move() {
    let (fx, mut vault) = Fx::new(&[("pic.png", b"changed")]);
    let results = vault.sync_move_group(
        &[mv(None, "pic.png", "pic2.png", b"the synced bytes")],
        "hub",
        None,
    );
    assert_eq!(results[0].outcome, Outcome::Conflict, "{:?}", results[0]);
    assert_eq!(results[0].reason.as_deref(), Some("changed"));
    assert_eq!(fx.files(), ["pic.png"]);
    // A file already at `to` with the synced bytes is a replay.
    let (_fx, mut vault) = Fx::new(&[("pic2.png", b"synced")]);
    let results = vault.sync_move_group(&[mv(None, "pic.png", "pic2.png", b"synced")], "hub", None);
    assert!(
        results[0].noop && results[0].outcome == Outcome::Applied,
        "{:?}",
        results[0]
    );
}

#[test]
fn a_changed_file_fails_the_group_even_beside_an_edited_page_that_could_move() {
    let a = page("id-a", "alpha");
    let edited = page("id-a", "alpha EDITED");
    let (fx, mut vault) = Fx::new(&[("A.md", &edited), ("pic.png", b"changed")]);
    let results = vault.sync_move_group(
        &[
            mv(Some("id-a"), "A.md", "A2.md", &a),
            mv(None, "pic.png", "pic2.png", b"the synced bytes"),
        ],
        "hub",
        Some("dev:21"),
    );
    assert_eq!(results[1].outcome, Outcome::Conflict, "{:?}", results[1]);
    assert_eq!(results[1].reason.as_deref(), Some("changed"));
    assert_eq!(results[1].revision, Some(sha256_hex(b"changed")));
    assert_eq!(results[0].reason.as_deref(), Some("group_aborted"));
    assert_eq!(fx.files(), ["A.md", "pic.png"], "nothing moved");
    assert!(vault.journal.intents_with_op("dev:21").unwrap().is_empty());
}

#[test]
fn a_trash_of_an_edited_page_is_refused_and_nothing_in_the_group_moves() {
    let a = page("id-a", "alpha");
    let edited = page("id-a", "alpha EDITED");
    let b = page("id-b", "b");
    let (fx, mut vault) = Fx::new(&[("A.md", &edited), ("B.md", &b)]);
    // An NFD file name and a subfolder still go into `.trash/`.
    for to in [".trash/A.md", ".trash/Cafe\u{301}.md", ".trash/sub/A.md"] {
        let results = vault.sync_move_group(
            &[
                mv(Some("id-b"), "B.md", "B2.md", &b),
                mv(Some("id-a"), "A.md", to, &a),
            ],
            "hub",
            Some("dev:30"),
        );
        assert_eq!(
            results[1].outcome,
            Outcome::Conflict,
            "{to}: {:?}",
            results[1]
        );
        assert_eq!(results[1].reason.as_deref(), Some("changed"));
        assert_eq!(results[1].revision, Some(sha256_hex(&edited)));
        assert_eq!(results[0].reason.as_deref(), Some("group_aborted"));
        assert_eq!(fx.files(), ["A.md", "B.md"], "{to}: nothing moved");
        assert_eq!(fx.read("A.md"), edited);
    }
    assert!(vault.journal.intents_with_op("dev:30").unwrap().is_empty());
    // Another spelling of the trash folder is not `.trash`: refused earlier as a hidden path.
    let results =
        vault.sync_move_group(&[mv(Some("id-a"), "A.md", ".TRASH/A.md", &a)], "hub", None);
    assert_eq!(results[0].reason.as_deref(), Some("bad_path"));
    assert_eq!(fx.files(), ["A.md", "B.md"]);
}

#[test]
fn a_trash_of_an_unchanged_page_succeeds_and_a_rename_of_an_edited_page_keeps_its_bytes() {
    let a = page("id-a", "alpha");
    let (fx, mut vault) = Fx::new(&[("A.md", &a)]);
    let results =
        vault.sync_move_group(&[mv(Some("id-a"), "A.md", ".trash/A.md", &a)], "hub", None);
    applied(&results);
    assert_eq!(fx.read(".trash/A.md"), a);

    let c = page("id-c", "gamma");
    let edited = page("id-c", "gamma EDITED");
    let (fx, mut vault) = Fx::new(&[("C.md", &edited)]);
    let results =
        vault.sync_move_group(&[mv(Some("id-c"), "C.md", "Renamed/C.md", &c)], "hub", None);
    applied(&results);
    assert_eq!(
        fx.read("Renamed/C.md"),
        edited,
        "rename plus edit keeps the edited bytes"
    );
}

#[test]
fn a_move_into_the_trash_and_clashing_or_malformed_moves() {
    let a = page("id-a", "alpha");
    let b = page("id-b", "b");
    let (fx, mut vault) = Fx::new(&[("A.md", &a), ("B.md", &b)]);
    let results =
        vault.sync_move_group(&[mv(Some("id-a"), "A.md", ".trash/A.md", &a)], "hub", None);
    applied(&results);
    assert_eq!(fx.read(".trash/A.md"), a);
    assert!(!fx.exists("A.md"));

    for (moves, reason) in [
        (
            vec![
                mv(Some("id-b"), "B.md", "X.md", &b),
                mv(None, "B.md", "Y.md", &b),
            ],
            "duplicate",
        ),
        (
            vec![
                mv(Some("id-b"), "B.md", "X.md", &b),
                mv(None, "C.bin", "x.md", b"c"),
            ],
            "duplicate",
        ),
        (vec![mv(Some("id-b"), "B.md", "X.png", &b)], "bad_path"),
        (
            vec![mv(Some("id-b"), "B.md", ".hidden/X.md", &b)],
            "bad_path",
        ),
        (vec![mv(Some("id-b"), "B.md", "../X.md", &b)], "bad_path"),
        (vec![mv(Some("bad id!"), "B.md", "X.md", &b)], "bad_id"),
    ] {
        let results = vault.sync_move_group(&moves, "hub", None);
        assert!(
            results.iter().any(|r| r.reason.as_deref() == Some(reason)),
            "{reason}: {results:?}"
        );
        assert!(results.iter().all(|r| r.outcome == Outcome::Rejected));
        assert!(fx.exists("B.md"));
    }
    assert!(vault.sync_move_group(&[], "hub", None).is_empty());
    let results = vault.sync_move_group(&[mv(Some("id-b"), "B.md", "X.md", &b)], "no good", None);
    assert_eq!(results[0].reason.as_deref(), Some("bad_writer"));
}

// ---- vault lock, pins -------------------------------------------------------------------

#[test]
fn with_lock_holds_the_vault_lock_for_the_closure() {
    let (_fx, vault) = Fx::new(&[]);
    let inside = vault
        .with_lock(|_guard| {
            // This thread already holds it; another acquisition cannot succeed.
            LockGuard::acquire_within(vault.root(), std::time::Duration::from_millis(30))
                .err()
                .map(|e| matches!(e, LockError::AlreadyHeld))
        })
        .unwrap();
    assert_eq!(inside, Some(true));
    // Released afterwards.
    assert!(vault.with_lock(|_| ()).is_ok());
}

#[test]
fn a_write_with_an_unreadable_state_json_skips_eviction_and_warns_cleanup() {
    let (fx, mut vault) = Fx::new(&[("A.md", b"a\n")]);
    let old = vault.retain(b"an old revision").unwrap();
    let entry = vault.state_dir().join("base").join(&old[..2]).join(&old);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&entry)
        .unwrap();
    file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_hours(744))
        .unwrap();
    drop(file);
    std::fs::create_dir_all(vault.state_dir().join("sync")).unwrap();
    std::fs::write(vault.state_dir().join("sync/state.json"), "{ torn").unwrap();

    let request = |base: &[u8], bytes: &[u8]| WriteRequest {
        path: "A.md".into(),
        base: Some(sha256_hex(base)),
        change: Change::Replace {
            bytes: bytes.to_vec(),
        },
        writer: "tester".into(),
        resolves: Vec::new(),
        snapshot: Snapshot::IfDue,
        on_conflict: basa_core::ops::OnConflict::default(),
        tag: None,
        conflict_name: None,
    };
    let out = vault.write(request(b"a\n", b"b\n"));
    assert_eq!(out.outcome, Outcome::Applied, "{out:?}");
    assert!(out.warnings.iter().any(|w| w == "cleanup"), "{out:?}");
    assert!(entry.is_file(), "nothing was evicted blind");
    // The write gave the page the id it lacked (ID-2), so the file is not exactly `b\n`.
    assert!(String::from_utf8_lossy(&fx.read("A.md")).ends_with("b\n"));

    // Once the file is readable and does not name the entry, the next due sweep evicts it.
    std::fs::write(vault.state_dir().join("sync/state.json"), "{\"base\":{}}").unwrap();
    let current = fx.read("A.md");
    let out = vault.write(request(&current, b"c\n"));
    assert!(out.warnings.is_empty(), "{out:?}");
    assert!(!entry.exists());
}

// ---- crash recovery of grouped moves ------------------------------------------------------

use crate::session::PageRef;
use basa_core::report::Report;
use std::process::{Command, Stdio};

const ROOT_ENV: &str = "BASA_TEST_GROUP_ROOT";
const STATE_ENV: &str = "BASA_TEST_GROUP_STATE";
const KIND_ENV: &str = "BASA_TEST_GROUP_KIND";
const CHILD: &str = "sync_ops::tests::group_child";

/// The pages of a group and the moves that rearrange them: `swap` is A and B exchanging paths,
/// `cycle` is P to Q, Q to R, R to P.
fn group_pages(kind: &str) -> Vec<(&'static str, &'static str, Vec<u8>)> {
    match kind {
        "swap" => vec![
            ("id-a", "A.md", page("id-a", "alpha")),
            ("id-b", "B.md", page("id-b", "beta")),
        ],
        _ => vec![
            ("id-p", "P.md", page("id-p", "one")),
            ("id-q", "Q.md", page("id-q", "two")),
            ("id-r", "R.md", page("id-r", "three")),
        ],
    }
}

/// Where each page of `group_pages` goes: the path of the next page, the last to the first.
fn group_moves(kind: &str) -> Vec<SyncMove> {
    let pages = group_pages(kind);
    (0..pages.len())
        .map(|i| {
            let (id, from, bytes) = &pages[i];
            let to = pages[(i + 1) % pages.len()].1;
            mv(Some(id), from, to, bytes)
        })
        .collect()
}

/// Runs only when a parent test spawned this binary with the environment set; a plain
/// `cargo test` passes it without doing anything.
#[test]
fn group_child() {
    let Ok(root) = std::env::var(ROOT_ENV) else {
        return;
    };
    let state = std::env::var(STATE_ENV).unwrap();
    let kind = std::env::var(KIND_ENV).unwrap();
    let mut vault = Vault::open(
        Path::new(&root),
        OpenOptions {
            state_root: Some(PathBuf::from(state)),
        },
    )
    .unwrap();
    let results = vault.sync_move_group(&group_moves(&kind), "hub", Some("dev:40"));
    println!("CHILD-DONE {results:?}");
}

struct Crashed {
    fx: Fx,
    state_dir: PathBuf,
}

/// Whether `status` is what `std::process::abort` leaves: death by a signal on Unix, the fast-fail code on Windows.
fn aborted(status: std::process::ExitStatus) -> bool {
    #[cfg(unix)]
    {
        status.code().is_none()
    }
    #[cfg(windows)]
    {
        status.code() == Some(0xC000_0409_u32 as i32) // STATUS_STACK_BUFFER_OVERRUN
    }
}

/// A vault with the pages of `kind`, and a child process that starts the group and aborts after
/// its `after`-th rename.
fn crash_after(kind: &str, after: usize) -> Crashed {
    let files: Vec<(String, Vec<u8>)> = group_pages(kind)
        .into_iter()
        .map(|(_, path, bytes)| (path.to_owned(), bytes))
        .collect();
    let refs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let (fx, vault) = Fx::new(&refs);
    let state_dir = vault.state_dir().to_path_buf();
    drop(vault);
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", CHILD, "--nocapture", "--test-threads=1"])
        .env(ROOT_ENV, fx.root())
        .env(STATE_ENV, fx.outer.path().join("state"))
        .env(KIND_ENV, kind)
        .env("BASA_SYNC_FAIL_AFTER_RENAME", after.to_string())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        aborted(out.status) && !stdout.contains("CHILD-DONE"),
        "the child should have aborted after rename {after}: {:?} {stdout}",
        out.status
    );
    Crashed { fx, state_dir }
}

fn plans(state_dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(recovery::moves_dir(state_dir))
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    found.sort();
    found
}

fn reopen(crashed: &Crashed) -> Vault {
    Vault::open(
        &crashed.fx.root(),
        OpenOptions {
            state_root: Some(crashed.fx.outer.path().join("state")),
        },
    )
    .unwrap()
}

/// Every page of `kind` is at the path the group gave it, every id resolves, nothing is hidden,
/// and no plan is left.
fn assert_group_made(crashed: &Crashed, vault: &Vault, kind: &str) {
    let fx = &crashed.fx;
    let pages = group_pages(kind);
    for (i, (id, _, bytes)) in pages.iter().enumerate() {
        let to = pages[(i + 1) % pages.len()].1;
        assert_eq!(&fx.read(to), bytes, "{id} is at {to}");
        assert_eq!(vault.index.state.pages[*id].path, to);
        assert_eq!(
            vault.resolve(&PageRef::Id((*id).to_owned())).as_deref(),
            Some(*id)
        );
    }
    no_park_files(fx);
    assert_eq!(fx.files().len(), pages.len());
    assert!(plans(&crashed.state_dir).is_empty(), "the plan is deleted");
}

#[test]
fn a_swap_killed_after_each_rename_is_finished_on_reopen() {
    for after in 1..=3 {
        let crashed = crash_after("swap", after);
        // The plan was stored before the first rename and lists the parking step too.
        let stored = plans(&crashed.state_dir);
        assert_eq!(stored.len(), 1, "after {after}: {stored:?}");
        let plan: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&stored[0]).unwrap()).unwrap();
        assert_eq!(plan["tag"], "dev:40");
        let steps = plan["steps"].as_array().unwrap();
        assert_eq!(steps.len(), 3, "{plan}");
        assert_eq!(steps[0]["from"], "A.md");
        assert!(steps[0]["to"].as_str().unwrap().starts_with(".basa-sync-"));
        assert_eq!(steps[2]["to"], "B.md");
        if after < 3 {
            let hidden = crashed
                .fx
                .names("")
                .into_iter()
                .any(|n| n.starts_with(".basa-sync-"));
            assert!(hidden, "after {after}: a page is parked");
        }

        let vault = reopen(&crashed);
        assert_group_made(&crashed, &vault, "swap");
        assert!(
            vault
                .reports()
                .iter()
                .all(|r| !matches!(r, Report::Other { code, .. } if code == "cleanup")),
            "a plan that is finished is not a cleanup: {:?}",
            vault.reports()
        );
    }
}

#[test]
fn a_three_cycle_killed_partway_is_finished_on_reopen() {
    for after in 1..=4 {
        let crashed = crash_after("cycle", after);
        assert_eq!(plans(&crashed.state_dir).len(), 1, "after {after}");
        let vault = reopen(&crashed);
        assert_group_made(&crashed, &vault, "cycle");
    }
}

#[test]
fn a_group_that_finds_a_crashed_plan_finishes_it_and_the_replay_is_a_noop() {
    let files = group_pages("swap");
    let refs: Vec<(&str, &[u8])> = files.iter().map(|(_, p, b)| (*p, b.as_slice())).collect();
    let (fx, mut vault) = Fx::new(&refs);
    let state_dir = vault.state_dir().to_path_buf();
    // Another process crashes in the middle of the same group while this one has the vault open.
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", CHILD, "--nocapture", "--test-threads=1"])
        .env(ROOT_ENV, fx.root())
        .env(STATE_ENV, fx.outer.path().join("state"))
        .env(KIND_ENV, "swap")
        .env("BASA_SYNC_FAIL_AFTER_RENAME", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .unwrap();
    assert!(aborted(out.status));
    assert_eq!(plans(&state_dir).len(), 1);
    let results = vault.sync_move_group(&group_moves("swap"), "hub", Some("dev:40"));
    applied(&results);
    assert!(results.iter().all(|r| r.noop), "{results:?}");
    assert!(plans(&state_dir).is_empty());
    no_park_files(&fx);
    assert_eq!(fx.read("B.md"), files[0].2);
    assert_eq!(fx.read("A.md"), files[1].2);
    assert_eq!(vault.index.state.pages["id-a"].path, "B.md");
}

#[test]
fn a_completed_group_leaves_no_plan() {
    let a = page("id-a", "alpha");
    let b = page("id-b", "beta");
    let (fx, mut vault) = Fx::new(&[("A.md", &a), ("B.md", &b)]);
    applied(&vault.sync_move_group(
        &[
            mv(Some("id-a"), "A.md", "B.md", &a),
            mv(Some("id-b"), "B.md", "A.md", &b),
        ],
        "hub",
        Some("dev:41"),
    ));
    assert!(plans(vault.state_dir()).is_empty());
    assert!(!recovery::pending(&fx.root(), vault.state_dir()));
}

#[test]
fn a_parked_file_that_no_plan_names_is_restored_and_reported() {
    let (fx, vault) = Fx::new(&[("My Title.md", b"taken")]);
    drop(vault);
    fx.outer.write(
        "vault/.basa-sync-id-x",
        b"---\nid: id-x\ntitle: My Title\n---\nbody\n",
    );
    fx.outer
        .write("vault/.basa-sync-id-y", b"---\nid: id-y\n---\nno title\n");
    fx.outer
        .write("vault/.basa-sync-0123abcd", b"\x89PNG not a page");
    let vault = Vault::open(
        &fx.root(),
        OpenOptions {
            state_root: Some(fx.outer.path().join("state")),
        },
    )
    .unwrap();
    no_park_files(&fx);
    assert_eq!(
        fx.read("My Title.md"),
        b"taken",
        "an existing file is never replaced"
    );
    assert!(fx.read("My Title 2.md").starts_with(b"---\nid: id-x"));
    assert!(fx.read("id-y.md").starts_with(b"---\nid: id-y"));
    assert_eq!(fx.read("Recovered 0123abcd"), b"\x89PNG not a page");
    // The restored pages are scanned: their ids resolve.
    for id in ["id-x", "id-y"] {
        assert!(vault.resolve(&PageRef::Id(id.into())).is_some(), "{id}");
    }
    let cleanups = vault
        .reports()
        .iter()
        .filter(|r| matches!(r, Report::Other { code, .. } if code == "cleanup"))
        .count();
    assert_eq!(cleanups, 3, "{:?}", vault.reports());
}

/// A plan whose page A.md was parked and goes on to B.md.
fn parked_plan(a: &[u8]) -> String {
    let rev = sha256_hex(a);
    format!(
        r#"{{"version":1,"tag":"dev:9","steps":[
            {{"from":"A.md","to":".basa-sync-id-a","rev":"{rev}"}},
            {{"from":".basa-sync-id-a","to":"B.md","rev":"{rev}"}}]}}"#
    )
}

#[test]
fn a_step_that_cannot_be_finished_puts_the_parked_page_back() {
    let a = page("id-a", "alpha");
    let (fx, vault) = Fx::new(&[("B.md", b"another file holds B")]);
    let state_dir = vault.state_dir().to_path_buf();
    drop(vault);
    // A.md was parked and its final rename, to B.md, can no longer be made.
    fx.outer.write("vault/.basa-sync-id-a", &a);
    let dir = recovery::moves_dir(&state_dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("dev_9.json"), parked_plan(&a)).unwrap();
    let vault = Vault::open(
        &fx.root(),
        OpenOptions {
            state_root: Some(fx.outer.path().join("state")),
        },
    )
    .unwrap();
    assert_eq!(fx.read("A.md"), a, "put back where it was parked from");
    assert_eq!(fx.read("B.md"), b"another file holds B");
    no_park_files(&fx);
    assert!(plans(&state_dir).is_empty());
    assert_eq!(vault.index.state.pages["id-a"].path, "A.md");
    assert!(vault
        .reports()
        .iter()
        .any(|r| matches!(r, Report::Other { code, message } if code == "cleanup" && message.contains("put back"))));

    // When the original path is taken too, the next free name is used.
    fx.outer.write("vault/.basa-sync-id-a", &a);
    std::fs::write(dir.join("dev_9.json"), parked_plan(&a)).unwrap();
    drop(vault);
    let _ = Vault::open(
        &fx.root(),
        OpenOptions {
            state_root: Some(fx.outer.path().join("state")),
        },
    )
    .unwrap();
    assert_eq!(fx.read("A 2.md"), a);
    no_park_files(&fx);
}

#[test]
fn an_unreadable_plan_is_set_aside_with_a_report() {
    let (fx, vault) = Fx::new(&[("A.md", b"a")]);
    let state_dir = vault.state_dir().to_path_buf();
    drop(vault);
    let dir = recovery::moves_dir(&state_dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("torn.json"), b"{ not json").unwrap();
    let vault = Vault::open(
        &fx.root(),
        OpenOptions {
            state_root: Some(fx.outer.path().join("state")),
        },
    )
    .unwrap();
    assert!(
        plans(&state_dir)
            .iter()
            .all(|p| p.extension().is_some_and(|e| e == "bad"))
    );
    assert!(
        vault
            .reports()
            .iter()
            .any(|r| matches!(r, Report::Other { code, .. } if code == "cleanup"))
    );
    assert_eq!(fx.read("A.md"), b"a");
}
