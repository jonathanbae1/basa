//! Two `basa` processes edit one page at once, N edits each to distinct blocks and K each to one shared block. Every
//! distinct-block marker is in the final page; every same-block conflict keeps both versions (the page and a conflict
//! copy) and the retried edit lands; edits to two blocks of one allowlisted group conflict, because the group is the unit
//! of merge. Negative control: a raw read-modify-write writer loses markers and the detector reports it. The
//! two-state-root case uses a different `BASA_STATE_DIR` per process and still loses nothing, because the lock is on the
//! vault root (FORMAT ST-5). Spec: AGENT-API 3.3, 4.5, 8.
//!
//! Each "process" is a loop of real `basa` child processes (`page read`, then `page edit` with the revision the read
//! returned), one loop per thread, each with its own `--writer`.

mod support;

use serde_json::{Value, json};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::Duration;
use support::loss::{detect_loss, marker};
use support::*;

/// Edits to distinct blocks per writer, and edits to the one shared block per writer.
const N: usize = 20;
const K: usize = 8;
const PAGE: &str = "Shared.md";
const HEAD: &str = "---\nid: \"concurrent0000001\"\n---\n";

fn page_text() -> String {
    let mut t = format!("{HEAD}# Shared\n\n## Same\n\nsame-block baseline\n\n");
    for slot in ["A", "B"] {
        for i in 0..N {
            t.push_str(&format!("## {slot}{i:02}\n\nslot {slot}{i:02} empty\n\n"));
        }
    }
    t
}

fn same_target() -> Value {
    target(&["Shared", "Same"], Some(0))
}

/// Current revision and the text of the shared paragraph, from `page read --format blocks`.
fn read_same(cli: &Cli) -> (String, String) {
    let read = cli.read_blocks(PAGE);
    let blocks = blocks_of(&read);
    let text = block_at(&blocks, &["Shared", "Same"], Some(0))
        .markdown
        .clone();
    (read.rev(), text)
}

/// A small deterministic generator so the two loops interleave differently but repeatably.
struct Jitter(u64);

impl Jitter {
    fn pause(&mut self) {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        thread::sleep(Duration::from_millis((self.0 >> 33) % 6));
    }
}

#[derive(Debug)]
struct Conflict {
    marker: String,
    file: String,
    against: String,
}

#[derive(Debug, Default)]
struct Run {
    distinct: Vec<String>,
    same: Vec<String>,
    applied: usize,
    merged: usize,
    conflicts: Vec<Conflict>,
    problems: Vec<String>,
}

/// One writer: for each of N slots, read then edit the slot's own block; for the first K steps
/// also append the writer's marker to the shared block (read, edit, and on a conflict read again
/// and retry).
fn worker(cli: Cli, who: &'static str, slot: &'static str, seed: u64) -> Run {
    let mut run = Run::default();
    let mut jitter = Jitter(seed);
    for s in 0..N {
        // -- a block only this writer edits --
        let read = cli.read_blocks(PAGE);
        let Some(base) = read.revision().map(str::to_string) else {
            run.problems
                .push(format!("{who} step {s}: read failed: {}", read.describe()));
            continue;
        };
        let mk = marker(who, "d", s);
        let heading = format!("{slot}{s:02}");
        let ops = json!([replace_op(
            target(&["Shared", &heading], Some(0)),
            &format!("slot {heading} {mk}")
        )]);
        jitter.pause();
        let reply = cli.edit_ops(PAGE, &base, &ops, &[]);
        match reply.outcome() {
            Some("applied") => run.applied += 1,
            Some("merged") => run.merged += 1,
            _ => run.problems.push(format!(
                "{who} step {s}: an edit to a block nobody else touches must be applied or merged: {}",
                reply.describe()
            )),
        }
        if matches!(reply.outcome(), Some("applied" | "merged")) {
            run.distinct.push(mk);
        }

        // -- the block both writers edit --
        if s < K {
            let mk = marker(who, "s", s);
            for attempt in 0..40 {
                let (base, text) = read_same(&cli);
                let ops = json!([replace_op(same_target(), &format!("{text} {mk}"))]);
                jitter.pause();
                let reply = cli.edit_ops(PAGE, &base, &ops, &[]);
                match reply.outcome() {
                    Some("applied") => {
                        run.applied += 1;
                        run.same.push(mk.clone());
                        break;
                    }
                    Some("merged") => {
                        run.merged += 1;
                        run.same.push(mk.clone());
                        break;
                    }
                    Some("conflict") => {
                        match (reply.conflict_file(), reply.get("/against").as_str()) {
                            (Some(file), Some(against)) => run.conflicts.push(Conflict {
                                marker: mk.clone(),
                                file: file.to_string(),
                                against: against.to_string(),
                            }),
                            _ => run.problems.push(format!(
                                "{who}: conflict without file or against: {}",
                                reply.describe()
                            )),
                        }
                        if attempt == 39 {
                            run.problems
                                .push(format!("{who} step {s}: 40 conflicts in a row"));
                        }
                    }
                    _ => {
                        run.problems.push(format!(
                            "{who} step {s}: unexpected reply to a shared-block edit: {}",
                            reply.describe()
                        ));
                        break;
                    }
                }
            }
        }
    }
    run
}

/// Both writers read one revision, A writes, then B writes the same block: a deterministic
/// conflict. Checks that both versions are on disk, that the copy is readable through the API,
/// and that resolving it clears the copy. Returns the markers it wrote.
fn forced_conflict(v: &TestVault, a: &Cli, b: &Cli) -> Vec<String> {
    let (ra, text) = read_same(a);
    let (rb, text_b) = read_same(b);
    assert_eq!(ra, rb, "both writers read one revision");
    assert_eq!(text, text_b);
    let (ma, mb) = (marker("wa", "f", 0), marker("wb", "f", 0));

    let first = a.edit_ops(
        PAGE,
        &ra,
        &json!([replace_op(same_target(), &format!("{text} {ma}"))]),
        &[],
    );
    first.expect("applied", None);
    let ours = first.rev();

    let second = b.edit_ops(
        PAGE,
        &rb,
        &json!([replace_op(same_target(), &format!("{text} {mb}"))]),
        &[],
    );
    second.expect("conflict", None);
    assert_eq!(second.exit, Some(3), "{}", second.describe());
    assert_eq!(
        second.revision(),
        Some(ours.as_str()),
        "the page is reported unchanged: {}",
        second.describe()
    );
    assert_eq!(second.get("/against").as_str(), Some(ours.as_str()));
    assert_eq!(second.get("/conflict/base_missing").as_bool(), Some(false));
    assert!(
        second
            .get("/conflict/regions")
            .as_array()
            .is_some_and(|r| !r.is_empty()),
        "a same-block conflict names its region: {}",
        second.describe()
    );

    // Both versions are on disk: the page is A's, the copy beside it is B's.
    let file = second.conflict_file().expect("a conflict copy").to_string();
    assert!(
        file.starts_with("Shared (conflict wb ") && file.ends_with(").md"),
        "conflict copy name: {file}"
    );
    assert_eq!(
        v.hash(PAGE),
        ours,
        "the page is not changed by the conflict"
    );
    let page = v.read_text(PAGE);
    let copy = v.read_text(&file);
    assert!(
        page.contains(&ma) && !page.contains(&mb),
        "the page holds A's version"
    );
    assert!(
        copy.contains(&mb) && !copy.contains(&ma),
        "the copy holds B's version"
    );
    assert_eq!(v.conflict_copies(""), vec![file.clone()]);

    // The copy is readable through the API, and the page lists it (4.2).
    let read_copy = b.read(&file);
    read_copy.expect_read();
    assert_eq!(
        read_copy.str("conflict_of"),
        Some(PAGE),
        "{}",
        read_copy.describe()
    );
    assert!(
        read_copy.str("content").is_some_and(|c| c.contains(&mb)),
        "{}",
        read_copy.describe()
    );
    assert!(a.read(PAGE).names("/conflict_copies").contains(&file));

    // B reads again, merges by hand, writes with `resolves`: applied, and the copy is cleared.
    let (current, text_now) = read_same(b);
    assert_eq!(current, ours);
    assert!(text_now.contains(&ma));
    let resolved = b.edit_ops(
        PAGE,
        &current,
        &json!([replace_op(same_target(), &format!("{text_now} {mb}"))]),
        &[&file],
    );
    resolved.expect("applied", None);
    assert_eq!(
        resolved.names("/cleared"),
        vec![file.clone()],
        "{}",
        resolved.describe()
    );
    assert!(!v.exists(&file), "the resolved copy is deleted");
    let page = v.read_text(PAGE);
    assert!(
        page.contains(&ma) && page.contains(&mb),
        "both versions are in the page now"
    );
    vec![ma, mb]
}

fn run_concurrent(label: &str, separate_state_roots: bool) {
    let v = TestVault::with_files(label, &[(PAGE, page_text().as_bytes())]);
    let a = v.cli_as("wa");
    let b = if separate_state_roots {
        v.cli_as("wb").with_state(&v.extra_state("b"))
    } else {
        v.cli_as("wb")
    };
    if separate_state_roots {
        assert_ne!(a.state, b.state);
    }
    let forced = forced_conflict(&v, &a, &b);

    let (ca, cb) = (a.clone(), b.clone());
    let ha = thread::spawn(move || worker(ca, "wa", "A", 1));
    let hb = thread::spawn(move || worker(cb, "wb", "B", 2));
    let (ra, rb) = (
        ha.join().expect("writer A panicked"),
        hb.join().expect("writer B panicked"),
    );

    let problems: Vec<&String> = ra.problems.iter().chain(&rb.problems).collect();
    assert!(
        problems.is_empty(),
        "unexpected replies:\n{}",
        problems
            .iter()
            .map(|p| p.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    );
    let merged = ra.merged + rb.merged;
    let conflicts = ra.conflicts.len() + rb.conflicts.len();
    eprintln!(
        "{label}: applied {} merged {merged} conflicts {conflicts}",
        ra.applied + rb.applied
    );
    assert!(
        merged + conflicts > 0,
        "the two writers never overlapped (no merge and no conflict in {} edits): the run proves nothing",
        2 * (N + K)
    );

    // Loss: every marker a writer was told landed is in the final page, or in a copy.
    let page = v.read_text(PAGE);
    let copies: Vec<String> = v
        .conflict_copies("")
        .iter()
        .map(|f| v.read_text(f))
        .collect();
    let mut markers: Vec<String> = forced;
    for r in [&ra, &rb] {
        markers.extend(r.distinct.iter().cloned());
        markers.extend(r.same.iter().cloned());
    }
    assert_eq!(ra.distinct.len() + rb.distinct.len(), 2 * N);
    assert_eq!(ra.same.len() + rb.same.len(), 2 * K);
    let report = detect_loss(&markers, &page, &copies);
    assert!(report.lost.is_empty(), "lost updates: {:?}", report.lost);
    assert!(
        report.in_copies.is_empty(),
        "every successful write is in the page itself: {:?}",
        report.in_copies
    );
    assert_eq!(report.in_page.len(), markers.len());

    // Every distinct-block marker sits in its own slot, exactly once.
    for (run, slot) in [(&ra, "A"), (&rb, "B")] {
        for s in 0..N {
            let line = format!(
                "slot {slot}{s:02} {}",
                marker(if slot == "A" { "wa" } else { "wb" }, "d", s)
            );
            assert_eq!(
                page.matches(&line).count(),
                1,
                "slot {slot}{s:02} is missing or duplicated: {line}"
            );
        }
        assert_eq!(run.distinct.len(), N);
    }
    // The structure is intact: the frontmatter, and 3 + 4N blocks.
    assert!(page.starts_with(HEAD), "the frontmatter changed");
    let blocks = blocks_of(&a.read_blocks(PAGE));
    assert_eq!(blocks.len(), 3 + 4 * N, "a block was lost or duplicated");

    // Every same-block conflict keeps both versions: the incoming one in a copy that still
    // holds the writer's marker, the one it conflicted with readable by its revision.
    for (who, cli, run) in [("wa", &a, &ra), ("wb", &b, &rb)] {
        for c in &run.conflicts {
            assert!(
                c.file.starts_with(&format!("Shared (conflict {who} ")),
                "the copy is named for its writer: {}",
                c.file
            );
            assert!(v.exists(&c.file), "the copy {} is still on disk", c.file);
            assert!(
                v.read_text(&c.file).contains(&c.marker),
                "the copy {} lost the incoming version",
                c.file
            );
            let ours = cli.read_revision(PAGE, &c.against);
            ours.expect_read();
            assert!(
                !ours.str("content").unwrap_or("").contains(&c.marker),
                "the version it conflicted with does not hold the incoming edit"
            );
        }
    }
}

#[test]
fn two_processes_lose_no_edit_one_state_root() {
    run_concurrent("concurrent-shared-state", false);
}

/// The lock is on the vault root, so processes with different state roots still
/// exclude each other and merge.
#[test]
fn two_processes_lose_no_edit_two_state_roots() {
    run_concurrent("concurrent-two-roots", true);
}

const GROUP_PAGE: &str =
    "---\nid: \"group00000000001\"\n---\n# G\n\n- plain item\n- [ ] task item\n\nafter paragraph\n";

/// A bullet list that mixes a plain and a task item is one construct yielding a bullet list and
/// a task list: a `Group` span, the unit of merge (ENV-7). Two writers editing the two
/// blocks conflict; an edit outside the group merges.
#[test]
fn edits_to_two_blocks_of_one_group_conflict_and_a_neighbour_merges() {
    let v = TestVault::with_files("concurrent-group", &[("G.md", GROUP_PAGE.as_bytes())]);
    let a = v.cli_as("wa");
    let b = v.cli_as("wb");
    let read = a.read_blocks("G.md");
    let blocks = blocks_of(&read);
    let r = read.rev();
    assert_eq!(blocks.len(), 4, "{blocks:#?}");
    let (plain, task) = (&blocks[1], &blocks[2]);
    assert_eq!(
        (plain.kind.as_str(), task.kind.as_str()),
        ("bulletList", "taskList")
    );
    assert!(plain.grouped && task.grouped, "the mixed list is a group");
    assert_eq!(
        plain.range, task.range,
        "the span of a group is shared by its blocks"
    );
    assert_eq!(b.read("G.md").revision(), Some(r.as_str()));

    let first = a.edit_ops(
        "G.md",
        &r,
        &json!([replace_op(target(&["G"], Some(0)), "- plain edited")]),
        &[],
    );
    first.expect("applied", None);
    let ours = first.rev();

    // B edits the other block of the group against R: the group is the unit, so a conflict.
    let second = b.edit_ops(
        "G.md",
        &r,
        &json!([replace_op(target(&["G"], Some(1)), "- [ ] task edited")]),
        &[],
    );
    second.expect("conflict", None);
    assert_eq!(second.exit, Some(3), "{}", second.describe());
    assert_eq!(
        v.hash("G.md"),
        ours,
        "the page is untouched by the conflict"
    );
    assert_eq!(
        second.get("/conflict/regions/0/unit").as_str(),
        Some("blocks"),
        "{}",
        second.describe()
    );
    assert_eq!(
        second.get("/conflict/regions/0/base"),
        &json!([1, 3]),
        "the region covers both blocks of the group"
    );
    let copy = v.read_text(second.conflict_file().expect("copy"));
    assert!(
        copy.contains("task edited"),
        "the incoming version is kept: {copy}"
    );

    // B edits the paragraph after the group against R: merged, the group edit survives.
    let third = b.edit_ops(
        "G.md",
        &r,
        &json!([replace_op(target(&["G"], Some(2)), "after edited")]),
        &[],
    );
    third.expect("merged", None);
    let text = v.read_text("G.md");
    assert!(
        text.contains("plain edited")
            && text.contains("after edited")
            && text.contains("task item"),
        "{text}"
    );
    assert!(!text.contains("task edited"));
}

/// The detector must see loss, or the checks above prove nothing. Two plain read-modify-write
/// writers (no lock, no revision) both read the file before either writes, as two real writers
/// can; one marker per round is overwritten, and `detect_loss` reports exactly those.
#[test]
fn negative_control_raw_read_modify_write_loses_markers_and_the_detector_reports_it() {
    const ROUNDS: usize = 6;
    let tmp = TempDir::new("concurrent-raw");
    let file = tmp.path.join(PAGE);
    std::fs::write(&file, page_text()).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = [("wa", true), ("wb", false)]
        .into_iter()
        .map(|(who, writes_first)| {
            let (file, barrier) = (file.clone(), barrier.clone());
            thread::spawn(move || {
                let mut markers = Vec::new();
                for round in 0..ROUNDS {
                    let text = std::fs::read_to_string(&file).unwrap();
                    barrier.wait(); // both have read the same bytes
                    let mk = marker(who, "r", round);
                    let new = text.replacen(
                        "same-block baseline",
                        &format!("same-block baseline {mk}"),
                        1,
                    );
                    if writes_first {
                        std::fs::write(&file, &new).unwrap();
                    }
                    barrier.wait(); // the first writer is done
                    if !writes_first {
                        std::fs::write(&file, &new).unwrap();
                    }
                    barrier.wait(); // both are done
                    markers.push(mk);
                }
                markers
            })
        })
        .collect();
    let markers: Vec<String> = handles
        .into_iter()
        .flat_map(|h| h.join().unwrap())
        .collect();
    assert_eq!(markers.len(), 2 * ROUNDS);
    let report = detect_loss(&markers, &std::fs::read_to_string(&file).unwrap(), &[]);
    assert_eq!(
        report.lost.len(),
        ROUNDS,
        "each round the later writer overwrote the earlier one: {report:?}"
    );
    assert!(
        report.lost.iter().all(|m| m.starts_with("MK-wa-")),
        "the writer that wrote first lost: {:?}",
        report.lost
    );
    assert!(!report.in_page.is_empty());
}
