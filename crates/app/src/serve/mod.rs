//! `basa serve`: the hub of sync.
//!
//! * `basa serve init --vault <dir>` makes a vault a hub: an `epoch`, a `seq` of 0, an empty token
//!   file in the state directory, and `git init` in the vault.
//! * `basa serve --vault <dir> --listen 127.0.0.1:<port>` runs the hub: the sync routes, the agent
//!   door, the vault watcher and the git worker. It binds loopback only; `tailscale serve` gives it
//!   TLS.
//! * `basa serve token add|revoke|list` and `basa serve device remove` manage the bearer tokens.
//! * The Inbox's read state is `<state>/sync/inbox.json` (`inbox.rs`). A file the hub cannot use is moved aside as
//!   `inbox.json.corrupt-<ms>` and the hub starts with an empty map, which the devices fill again from their copies.
//!   To start over by hand, stop the hub and delete `inbox.json`, and delete `inbox-state.json` in each device's state
//!   directory: every change is unread again, and nothing else is lost.

mod files;
mod git;
mod http;
mod hub;
mod inbox;
mod manifest;
mod mcp_http;
mod platform;
mod push;
mod receipts;
mod sweep;
mod tokens;

use std::net::SocketAddr;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use axum::http::HeaderValue;
use basa_core::ops::RejectCode;
use serde_json::{Value, json};

use crate::cli::Executed;
use crate::cli::args::Globals;
use crate::door::replies::Failure;
pub(crate) use files::sha256_file;
use files::{random_hex, write_atomic};
use hub::{Dirs, Hub, WatchGuard};

pub const DEFAULT_LISTEN: &str = "127.0.0.1:7420";

pub fn run(words: &[String], globals: &Globals) -> Result<Executed, Failure> {
    let vault = crate::cli::vault_of(globals)?;
    let vault = Path::new(vault);
    let command = words.first().map(String::as_str).unwrap_or_default();
    match command {
        "init" => {
            no_extra(&words[1..])?;
            init(vault).map(Executed::Reply)
        }
        "token" => token(&words[1..], vault).map(Executed::Reply),
        "device" => device(&words[1..], vault).map(Executed::Reply),
        "" | "--listen" | "--git-debounce-ms" | "--allow-origin" => {
            serve(words, vault).map(Executed::Exit)
        }
        other => Err(Failure::bad_argument(
            "command",
            format!(
                "unknown command serve {other}: serve takes init, token, device, or runs the hub"
            ),
        )),
    }
}

fn no_extra(words: &[String]) -> Result<(), Failure> {
    match words.first() {
        Some(extra) => Err(Failure::bad_argument(
            "positional",
            format!("unexpected argument {extra}"),
        )),
        None => Ok(()),
    }
}

fn dirs_of(vault: &Path) -> Result<Dirs, Failure> {
    if !vault.is_dir() {
        return Err(Failure::new(
            RejectCode::NotFound,
            "vault",
            format!("{} is not a folder", vault.display()),
        )
        .with("argument", "vault"));
    }
    Dirs::of(vault).map_err(Failure::internal)
}

/// The directories of an initialized hub; a vault without an epoch is not one.
fn initialized(vault: &Path) -> Result<Dirs, Failure> {
    let dirs = dirs_of(vault)?;
    if !dirs.epoch_file().exists() {
        return Err(Failure::new(
            RejectCode::NotFound,
            "not_initialized",
            format!(
                "{} is not a hub: run `basa serve init --workspace {}`",
                vault.display(),
                vault.display()
            ),
        ));
    }
    Ok(dirs)
}

fn io_failure(what: &str, error: std::io::Error) -> Failure {
    Failure::new(RejectCode::Io, "io", format!("{what}: {error}"))
}

fn init(vault: &Path) -> Result<Value, Failure> {
    let dirs = dirs_of(vault)?;
    if let Ok(epoch) = std::fs::read_to_string(dirs.epoch_file()) {
        return Err(Failure::new(
            RejectCode::Exists,
            "already_initialized",
            format!(
                "this workspace is a hub already (epoch {}); a new epoch would make every device rebuild its base",
                epoch.trim()
            ),
        ));
    }
    let git = if vault.join(".git").exists() {
        "existing"
    } else {
        let status = Command::new("git")
            .arg("init")
            .arg("-q")
            .arg(vault)
            .stdin(Stdio::null())
            .status()
            .map_err(|e| io_failure("cannot run git", e))?;
        if !status.success() {
            return Err(Failure::new(RejectCode::Io, "git_init", "git init failed"));
        }
        "initialized"
    };
    for dir in [dirs.incoming(), dirs.receipts()] {
        std::fs::create_dir_all(&dir)
            .map_err(|e| io_failure(&format!("cannot create {}", dir.display()), e))?;
    }
    if !dirs.tokens_file().exists() {
        write_atomic(&dirs.tokens_file(), b"{\"tokens\":[]}\n")
            .map_err(|e| io_failure("cannot write the token file", e))?;
    }
    write_atomic(&dirs.seq_file(), b"0").map_err(|e| io_failure("cannot write the seq file", e))?;
    // the epoch is written last: its presence is what makes the vault a hub
    let epoch = random_hex(16).map_err(|e| io_failure("no random bytes", e))?;
    write_atomic(&dirs.epoch_file(), epoch.as_bytes())
        .map_err(|e| io_failure("cannot write the epoch", e))?;
    Ok(json!({
        "initialized": true,
        "epoch": epoch,
        "state_dir": basa_vault::paths::display(&dirs.state),
        "git": git,
    }))
}

fn token_failure(message: String) -> Failure {
    Failure::invalid("token", message)
}

fn token(words: &[String], vault: &Path) -> Result<Value, Failure> {
    let dirs = initialized(vault)?;
    let path = dirs.tokens_file();
    match words.first().map(String::as_str) {
        Some("add") => {
            let mut name = None;
            let mut agent = false;
            let mut schema = false;
            for word in &words[1..] {
                match word.as_str() {
                    "--agent" => agent = true,
                    "--schema" => schema = true,
                    flag if flag.starts_with("--") => {
                        return Err(Failure::bad_argument(
                            "flag",
                            format!("unknown flag {flag}"),
                        ));
                    }
                    other if name.is_none() => name = Some(other),
                    other => {
                        return Err(Failure::bad_argument(
                            "positional",
                            format!("unexpected argument {other}"),
                        ));
                    }
                }
            }
            let name =
                name.ok_or_else(|| Failure::bad_argument("name", "token add needs a name"))?;
            let (entry, token) = tokens::add(&path, name, agent, schema).map_err(token_failure)?;
            Ok(json!({
                "name": entry.name,
                "device": entry.device,
                "agent": entry.agent,
                "schema": entry.schema,
                "token": token,
                "note": "this is the only time the token is shown; the hub keeps its hash",
            }))
        }
        Some("revoke") => {
            let [_, name] = words else {
                return Err(Failure::bad_argument(
                    "name",
                    "usage: serve token revoke <name>",
                ));
            };
            let hit = tokens::revoke(&path, name)
                .map_err(|m| Failure::new(RejectCode::NotFound, "token", m))?;
            Ok(
                json!({ "revoked": hit.iter().map(|t| json!({ "name": t.name, "device": t.device })).collect::<Vec<_>>() }),
            )
        }
        Some("list") => {
            no_extra(&words[1..])?;
            let all =
                tokens::load(&path).map_err(|e| io_failure("cannot read the token file", e))?;
            Ok(json!({
                "tokens": all
                    .iter()
                    .map(|t| json!({ "name": t.name, "device": t.device, "agent": t.agent, "schema": t.schema, "revoked": t.revoked }))
                    .collect::<Vec<_>>()
            }))
        }
        other => Err(Failure::bad_argument(
            "command",
            format!(
                "unknown command serve token {}: token takes add, revoke, list",
                other.unwrap_or_default()
            ),
        )),
    }
}

fn device(words: &[String], vault: &Path) -> Result<Value, Failure> {
    let dirs = initialized(vault)?;
    let [command, name] = words else {
        return Err(Failure::bad_argument(
            "name",
            "usage: serve device remove <name|device id>",
        ));
    };
    if command != "remove" {
        return Err(Failure::bad_argument(
            "command",
            format!("unknown command serve device {command}: device takes remove"),
        ));
    }
    let receipts = receipts::Receipts::new(dirs.receipts());
    let hit = tokens::revoke(&dirs.tokens_file(), name)
        .map_err(|m| Failure::new(RejectCode::NotFound, "device", m))?;
    for entry in &hit {
        receipts
            .remove_device(&entry.device)
            .map_err(|e| io_failure("cannot delete the receipts", e))?;
    }
    Ok(
        json!({ "removed": hit.iter().map(|t| json!({ "name": t.name, "device": t.device })).collect::<Vec<_>>() }),
    )
}

struct Options {
    listen: SocketAddr,
    debounce: Duration,
    allow_origins: Vec<HeaderValue>,
}

fn options(words: &[String]) -> Result<Options, Failure> {
    let mut listen = None;
    let mut debounce = None;
    let mut allow_origins = Vec::new();
    let mut words = words.iter();
    while let Some(flag) = words.next() {
        let value = words.next().ok_or_else(|| {
            Failure::bad_argument(
                flag.trim_start_matches('-'),
                format!("{flag} needs a value"),
            )
        })?;
        match flag.as_str() {
            "--listen" => {
                let address: SocketAddr = value.parse().map_err(|_| {
                    Failure::bad_argument(
                        "listen",
                        format!("--listen takes an address like {DEFAULT_LISTEN}, not {value:?}"),
                    )
                })?;
                if listen.replace(address).is_some() {
                    return Err(Failure::bad_argument("listen", "--listen was given twice"));
                }
            }
            "--git-debounce-ms" => {
                let ms: u64 = value.parse().map_err(|_| {
                    Failure::bad_argument(
                        "git-debounce-ms",
                        "--git-debounce-ms takes a number of milliseconds",
                    )
                })?;
                if debounce.replace(Duration::from_millis(ms)).is_some() {
                    return Err(Failure::bad_argument(
                        "git-debounce-ms",
                        "--git-debounce-ms was given twice",
                    ));
                }
            }
            "--allow-origin" => allow_origins.push(HeaderValue::from_str(value).map_err(|_| {
                Failure::bad_argument(
                    "allow-origin",
                    format!("not a valid Origin header value: {value:?}"),
                )
            })?),
            other => {
                return Err(Failure::bad_argument(
                    "flag",
                    format!("unknown flag {other}"),
                ));
            }
        }
    }
    let listen =
        listen.unwrap_or_else(|| DEFAULT_LISTEN.parse().expect("the default address parses"));
    if !listen.ip().is_loopback() {
        return Err(Failure::bad_argument(
            "listen",
            format!(
                "--listen {listen} is not a loopback address: the hub speaks plain HTTP and binds 127.0.0.1 only; give it TLS with `tailscale serve`"
            ),
        ));
    }
    Ok(Options {
        listen,
        debounce: debounce.unwrap_or(git::DEFAULT_DEBOUNCE),
        allow_origins,
    })
}

/// Runs the hub until it is told to stop; returns the process exit code.
fn serve(words: &[String], vault: &Path) -> Result<i32, Failure> {
    let options = options(words)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| io_failure("cannot start the runtime", e))?;
    let hub = match Hub::open(vault, options.debounce) {
        Ok(hub) => hub,
        Err(message) => {
            eprintln!("basa serve: {message}");
            return Ok(1);
        }
    };
    match push::operation::settle_pending(&hub) {
        Ok(0) => {}
        Ok(count) => eprintln!(
            "basa serve: settled {count} op(s) that a stop left between their intent and their result"
        ),
        Err(message) => {
            eprintln!("basa serve: {message}");
            hub.shutdown();
            return Ok(1);
        }
    }
    sweep::sweep(&hub, &std::collections::HashSet::new());
    let watch = match WatchGuard::start(hub.clone()) {
        Ok(watch) => Some(watch),
        Err(error) => {
            eprintln!(
                "basa serve: no file watcher, direct changes on this machine will not raise seq: {error}"
            );
            None
        }
    };
    let result = runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind(options.listen).await?;
        let address = listener.local_addr()?;
        println!(
            "{}",
            json!({ "listening": address.to_string(), "epoch": hub.epoch, "seq": hub.snapshot().seq })
        );
        let shutdown_hub = hub.clone();
        axum::serve(listener, http::router(hub.clone(), options.allow_origins))
            .with_graceful_shutdown(async move {
                shutdown_hub.mcp_sessions.maintain_until(shutdown_requested()).await;
            })
            .await
    });
    drop(runtime);
    drop(watch);
    hub.shutdown();
    match result {
        Ok(()) => Ok(0),
        Err(error) => {
            eprintln!("basa serve: {error}");
            Ok(1)
        }
    }
}

// A desktop sidecar owns no lifetime beyond its parent's pipe. Use a regular
// thread: a pending blocking stdin read must not hold up runtime shutdown.
async fn shutdown_requested() {
    if std::env::var_os("BASA_SERVE_STDIN").is_none_or(|value| value != "1") {
        shutdown_signal().await;
        return;
    }
    let (closed, receiver) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        let _ = closed.send(());
    });
    tokio::select! {
        () = shutdown_signal() => {},
        _ = receiver => {},
    }
}

#[cfg(unix)]
async fn shutdown_signal() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut terminate = signal(SignalKind::terminate()).expect("a SIGTERM handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
}

/// Windows has no SIGTERM; Ctrl+C, Ctrl+Break (which a parent can send to the hub's console even when it started the
/// hub with Ctrl+C ignored) and a closed console all stop the hub.
#[cfg(windows)]
async fn shutdown_signal() {
    use tokio::signal::windows::{ctrl_break, ctrl_close};
    let mut close = ctrl_close().expect("a console-close handler");
    let mut interrupt = ctrl_break().expect("a Ctrl+Break handler");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = interrupt.recv() => {}
        _ = close.recv() => {}
    }
}
