//! The additive-only guard of the agent doors.
//!
//! An agent writes to the hub over `POST /v1/call/<tool>` and `/mcp`. Every change to a tool, an argument or a reply must
//! be additive: no tool, argument or reply key removed, no JSON type changed, no new required argument, no enum or
//! numeric bound narrowed, and no exit code, `outcome`, `code`, `detail.reason` or MCP `isError` changed for a given call.
//!
//! Three recorded files in `crates/app/tests/contract/baseline/` hold what the doors did when the baseline was taken,
//! and each test compares what they do now:
//!
//! - `schemas.json`: the input schema of each of the 19 tools from `tools/list` (stdio MCP and the
//!   hub's `/mcp`).
//! - `replies.json`: a scripted call set (`contract/script.rs`) over copies of the fixture vaults,
//!   run through the command line, `basa mcp`, and a local hub's `POST /v1/call/<tool>` and
//!   `POST /mcp`: per call the exit code / `isError` / HTTP status, `outcome`, `code`,
//!   `detail.reason`, `detail.why`, the boolean flags and the reply's shape. Values such as
//!   revisions, ids and times are not stored.
//! - `http_door.json`: an agent's calls (`contract/http_door.rs`) against a local hub as writer `agent`.
//!
//! `cargo test -p basa --test door_contract` compares; `BASA_CONTRACT_RECORD=1` writes the baseline.
//! Recording replaces the baseline: do it only for a deliberate, reviewed change of the contract,
//! never to make a failing comparison pass.

mod contract;
mod serve_common;
mod support;

use contract::compare::{call_record, record_problems, tool_record, tools_problems};
use contract::doors::{Caller, DOORS, Hub, McpDoor, make_door};
use contract::script::{Run, comparable, kitchen_vault, run_script};
use contract::{http_door, script};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use support::{Reply, TempDir, TestVault, repo_root};

const FORMAT: u64 = 1;

fn baseline(name: &str) -> PathBuf {
    repo_root()
        .join("crates/app/tests/contract/baseline")
        .join(name)
}

fn recording() -> bool {
    std::env::var_os("BASA_CONTRACT_RECORD").is_some()
}

/// Pretty JSON with every object's keys in sorted order, so a recording is stable and its diffs
/// show what changed.
fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            Value::Object(
                keys.into_iter()
                    .map(|k| (k.clone(), sorted(&map[k])))
                    .collect(),
            )
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted).collect()),
        other => other.clone(),
    }
}

fn write_baseline(name: &str, value: &Value) {
    let mut text = serde_json::to_string_pretty(&sorted(value)).unwrap();
    text.push('\n');
    std::fs::create_dir_all(baseline(name).parent().unwrap()).unwrap();
    std::fs::write(baseline(name), text).unwrap();
}

fn read_baseline(name: &str) -> Value {
    let text = std::fs::read_to_string(baseline(name)).unwrap_or_else(|e| {
        panic!(
            "no baseline {}: {e}; record it with BASA_CONTRACT_RECORD=1",
            baseline(name).display()
        )
    });
    let value: Value =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name} is not JSON: {e}"));
    assert_eq!(
        value["format"], FORMAT,
        "{name} has another format than this test reads"
    );
    value
}

#[track_caller]
fn assert_no_problems(what: &str, problems: Vec<String>) {
    assert!(
        problems.is_empty(),
        "{what}: the doors no longer do what the baseline records ({} difference(s)); changes must be additive:\n  {}",
        problems.len(),
        problems.join("\n  ")
    );
}

/// Records `current` or compares it with the baseline of the same name.
#[track_caller]
fn settle(name: &str, current: Value, problems: impl FnOnce(&Value, &Value) -> Vec<String>) {
    if recording() {
        write_baseline(name, &current);
        return;
    }
    let recorded = read_baseline(name);
    assert_no_problems(name, problems(&recorded, &current));
}

// ---- schemas ----

fn tools_of(list: &Value) -> Map<String, Value> {
    list.as_array()
        .expect("tools/list has a tools array")
        .iter()
        .map(|t| {
            (
                t["name"].as_str().expect("a tool name").to_string(),
                tool_record(t),
            )
        })
        .collect()
}

#[test]
fn tool_input_schemas_only_grow() {
    let mut stdio = McpDoor::new(TestVault::empty("contract-schemas-stdio"));
    let stdio_list = stdio.tools_list().expect("stdio tools/list");
    let hub = Hub::start(TestVault::empty("contract-schemas-hub"));
    let mut hub = contract::doors::HubMcpDoor::new(hub);
    let hub_list = hub.tools_list().expect("hub tools/list");

    let tools = tools_of(&stdio_list);
    assert_eq!(
        tools_of(&hub_list),
        tools,
        "stdio MCP and the hub's /mcp list the same tools"
    );

    if recording() {
        write_baseline(
            "schemas.json",
            &json!({ "format": FORMAT, "tools": Value::Object(tools) }),
        );
        return;
    }
    let recorded = read_baseline("schemas.json");
    assert_no_problems(
        "schemas.json (stdio MCP)",
        tools_problems(&recorded["tools"], &stdio_list),
    );
    assert_no_problems(
        "schemas.json (hub /mcp)",
        tools_problems(&recorded["tools"], &hub_list),
    );
}

// ---- the call set ----

/// `(door, signal, reply)` of one call for each run, in the order of the runs.
fn assemble(runs: &[Run]) -> (Map<String, Value>, Vec<String>) {
    let mut calls = Map::new();
    let mut tools = Vec::new();
    for id in &runs[0].order {
        let first = &runs[0].entries[id];
        let doors: Vec<(&str, Value, &Value)> = runs
            .iter()
            .map(|run| {
                (
                    run.door,
                    run.entries[id].signal.clone(),
                    &run.entries[id].reply,
                )
            })
            .collect();
        calls.insert(id.clone(), call_record(&first.tool, &first.args, &doors));
        tools.push(first.tool.clone());
    }
    (calls, tools)
}

/// The doors answer one call alike: each frames its answer as the reply says (exit code, `isError`,
/// HTTP status), and the replies agree. Where they cannot (the hub has no sync hold; the hub has
/// written the ids of pages that had none) the difference is the documented one.
#[track_caller]
fn assert_doors_agree(runs: &[Run]) {
    let by = |door: &str| runs.iter().find(|r| r.door == door).unwrap();
    let (cli, mcp, http, hub_mcp) = (by("cli"), by("mcp"), by("http"), by("hub_mcp"));
    for id in &cli.order {
        let tool = &cli.entries[id].tool;
        for run in runs {
            let e = &run.entries[id];
            assert!(
                e.problem.is_none(),
                "{id} through {}: {:?}",
                run.door,
                e.problem
            );
            let reply = Reply {
                exit: None,
                is_error: None,
                json: e.reply.clone(),
                raw: String::new(),
                stderr: String::new(),
                problem: None,
            };
            let (exit, is_error) = reply.expected_signal();
            let want = match run.door {
                "cli" => json!({ "exit": exit }),
                "http" => json!({ "status": 200 }),
                _ => json!({ "is_error": is_error }),
            };
            assert_eq!(
                e.signal, want,
                "{id} through {}: the signal disagrees with the reply {}",
                run.door, e.reply
            );
        }
        // the command line and the stdio server share a process model, as do the two hub doors
        for (a, b) in [(cli, mcp), (http, hub_mcp)] {
            assert_eq!(
                comparable(&a.entries[id].reply),
                comparable(&b.entries[id].reply),
                "{id}: {} and {} answer differently",
                a.door,
                b.door
            );
        }
        // across the two: the same outcome, code, reason and shape
        let view = |run: &Run| {
            let f = contract::compare::fields_of(&run.entries[id].reply);
            let mut flags = f["flags"].clone();
            if let Some(m) = flags.as_object_mut() {
                m.remove("id_persisted"); // the hub writes the ids of pages that have none
            }
            (
                f["outcome"].clone(),
                f["code"].clone(),
                f["reason"].clone(),
                f["why"].clone(),
                flags,
                f["shape"].clone(),
            )
        };
        let succeeded = cli.entries[id].reply.get("code").is_none();
        if (tool == "sync_hold" || tool == "sync_release") && succeeded {
            // the hub refuses both: a hold pauses one device's sync, and the hub is not a device
            assert_eq!(
                http.entries[id].reply["detail"]["reason"], "not_supported",
                "{id}: {}",
                http.entries[id].reply
            );
            assert_eq!(http.entries[id].reply["code"], "invalid");
        } else {
            assert_eq!(
                view(cli),
                view(http),
                "{id}: the command line and the hub answer differently"
            );
        }
    }
}

#[test]
fn replies_only_grow_and_the_four_doors_agree() {
    let staging = TempDir::new("contract-kitchen");
    kitchen_vault(&staging.path);
    // each door has its own vault and state, so they run side by side
    let runs: Vec<Run> = std::thread::scope(|scope| {
        let staging = &staging.path;
        let handles: Vec<_> = DOORS
            .iter()
            .map(|kind| {
                scope.spawn(move || {
                    let mut door = make_door(kind, "contract", staging);
                    let mut rec = script::Rec::new(door.as_mut());
                    run_script(&mut rec);
                    rec.run
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("a door's run"))
            .collect()
    });
    assert_doors_agree(&runs);

    // every tool is called at least once, and the success and refusal classes are all reached
    let (calls, tools) = assemble(&runs);
    let tool_names: std::collections::BTreeSet<&str> = tools.iter().map(String::as_str).collect();
    assert_eq!(
        tool_names.len(),
        19,
        "the call set reaches every tool: {tool_names:?}"
    );
    let reached = |code: &str| calls.values().any(|c| c["variants"][0]["code"] == code);
    let outcome = |o: &str| calls.values().any(|c| c["variants"][0]["outcome"] == o);
    for o in ["applied", "merged", "conflict", "rejected"] {
        assert!(outcome(o), "no call ends {o}");
    }
    for code in [
        "invalid",
        "not_found",
        "address",
        "read_only",
        "over_limit",
        "exists",
        "conflict",
    ] {
        assert!(reached(code), "no call is refused with {code}");
    }
    for reason in ["unknown_property", "unknown_option", "computed_property"] {
        assert!(
            calls.values().any(|c| c["variants"][0]["reason"] == reason),
            "no call is refused with {reason}"
        );
    }

    settle(
        "replies.json",
        json!({ "format": FORMAT, "calls": Value::Object(calls) }),
        |recorded, current| {
            let mut out = Vec::new();
            let now = current["calls"].as_object().unwrap();
            for (id, record) in recorded["calls"].as_object().unwrap() {
                match now.get(id) {
                    Some(n) => out.extend(record_problems(id, record, n)),
                    None => out.push(format!("{id}: the call is no longer made")),
                }
            }
            for id in now.keys() {
                if recorded["calls"].get(id).is_none() {
                    out.push(format!("{id}: a new call that the baseline does not hold; record it (BASA_CONTRACT_RECORD=1)"));
                }
            }
            out
        },
    );
}

// ---- an agent over the HTTP door ----

/// The replay with an `idempotency_key` on every write. Every assertion of the replay holds, and the calls and
/// their replies are the unkeyed ones except for the key.
#[test]
fn an_agents_calls_still_land_with_an_idempotency_key_on_every_write() {
    let plain = http_door::replay("contract-agent-plain");
    let keyed = http_door::replay_keyed("contract-agent-keyed");
    assert_eq!(plain.order, keyed.order, "the same calls in the same order");
    for id in &plain.order {
        let (a, b) = (&plain.entries[id], &keyed.entries[id]);
        assert_eq!(a.signal, b.signal, "{id}: the same status");
        assert_eq!(a.reply.get("outcome"), b.reply.get("outcome"), "{id}");
        assert_eq!(a.reply.get("code"), b.reply.get("code"), "{id}");
        assert!(
            b.reply.get("replayed").is_none(),
            "{id}: a first call is not a replay"
        );
    }
}

#[test]
fn an_agents_calls_over_the_http_door_still_land() {
    let run = http_door::replay("contract-agent");
    let calls: BTreeMap<String, Value> = run
        .order
        .iter()
        .map(|id| {
            let e = &run.entries[id];
            (
                id.clone(),
                call_record(&e.tool, &e.args, &[("http", e.signal.clone(), &e.reply)]),
            )
        })
        .collect();
    let calls: Map<String, Value> = calls.into_iter().collect();
    settle(
        "http_door.json",
        json!({ "format": FORMAT, "calls": Value::Object(calls) }),
        |recorded, current| {
            let mut out = Vec::new();
            let now = current["calls"].as_object().unwrap();
            for (id, record) in recorded["calls"].as_object().unwrap() {
                match now.get(id) {
                    Some(n) => out.extend(record_problems(id, record, n)),
                    None => out.push(format!("{id}: the call is no longer made")),
                }
            }
            out
        },
    );
}
