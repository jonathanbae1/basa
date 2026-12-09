//! `basa sync --vault <dir> --hub <url> --token-file <file> [--device <name>] [--release true]`: one sync cycle of
//! this vault with a hub, for a device without the app. Standard output carries
//! the cycle's report. `basa sync status` reports the sync hold; `sync hold` and `sync release` are tools of
//! the door.
//!
//! The hub URL and the device name are kept in `<state>/sync/hub.json`, so after the first run `--hub` may be left
//! out. The token is never stored: it is read from the `0600` file named by `--token-file` on every run.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use basa_core::ops::RejectCode;
use basa_sync::hold;
use basa_sync::state::HubConfig;
use basa_sync::{CycleOptions, HttpTransport, cycle};
use basa_vault::session::{OpenOptions, Vault};
use serde_json::{Value, json};

use crate::cli::args::Globals;
use crate::door::replies::{Failure, vault_failure};
use crate::door::sync::hold_failure;

const DEFAULT_DEVICE: &str = "cli";

struct Flags {
    hub: Option<String>,
    token_file: Option<String>,
    device: Option<String>,
    release: Option<String>,
}

fn parse(words: &[String]) -> Result<Flags, Failure> {
    let mut flags = Flags {
        hub: None,
        token_file: None,
        device: None,
        release: None,
    };
    let mut i = 0;
    while i < words.len() {
        let name = words[i].as_str();
        let slot = match name {
            "--hub" => &mut flags.hub,
            "--token-file" => &mut flags.token_file,
            "--device" => &mut flags.device,
            "--release" => &mut flags.release,
            other => {
                return Err(Failure::bad_argument(
                    "positional",
                    format!(
                        "unexpected argument {other}: sync takes --hub, --token-file, --device and --release"
                    ),
                ));
            }
        };
        let argument = &name[2..];
        let value = words
            .get(i + 1)
            .ok_or_else(|| Failure::bad_argument(argument, format!("{name} needs a value")))?;
        if slot.replace(value.clone()).is_some() {
            return Err(Failure::bad_argument(
                argument,
                format!("{name} was given twice"),
            ));
        }
        i += 2;
    }
    match flags.release.as_deref() {
        None | Some("true" | "false") => Ok(flags),
        Some(other) => Err(Failure::bad_argument(
            "release",
            format!("--release takes true or false, not {other}"),
        )),
    }
}

/// The token in `path`, which only its owner may read: the hub's bearer token is a password.
fn read_token(path: &str) -> Result<String, Failure> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path)
            .map_err(|e| Failure::bad_argument("token-file", format!("cannot read {path}: {e}")))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            return Err(Failure::invalid(
                "token_file_mode",
                format!(
                    "{path} is readable by others (mode {:o}): run `chmod 600 {path}`",
                    mode & 0o777
                ),
            )
            .with("argument", "token-file"));
        }
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| Failure::bad_argument("token-file", format!("cannot read {path}: {e}")))?;
    let token = text.trim();
    if token.is_empty() {
        return Err(Failure::bad_argument(
            "token-file",
            format!("{path} is empty"),
        ));
    }
    Ok(token.to_owned())
}

fn io_failure(what: &str, error: impl std::fmt::Display) -> Failure {
    Failure::new(RejectCode::Io, "io", format!("{what}: {error}"))
}

fn open_vault(globals: &Globals) -> Result<Vault, Failure> {
    let vault_dir = crate::cli::vault_of(globals)?;
    let options = OpenOptions {
        state_root: std::env::var_os("BASA_STATE_DIR").map(PathBuf::from),
    };
    Vault::open(Path::new(vault_dir), options).map_err(|e| vault_failure(&e, "vault", vault_dir))
}

/// `basa sync status`: the sync hold, `null` when sync is not held.
fn status(words: &[String], globals: &Globals) -> Result<Value, Failure> {
    if let Some(extra) = words.first() {
        return Err(Failure::bad_argument(
            "positional",
            format!("unexpected argument {extra}: status takes none"),
        ));
    }
    let vault = open_vault(globals)?;
    let current = hold::load(vault.state_dir())
        .map_err(|e| io_failure("sync/hold.json cannot be read", e))?;
    Ok(json!({ "hold": current.map(|h| h.status(hold::now_ms())) }))
}

pub fn run(words: &[String], globals: &Globals) -> Result<Value, Failure> {
    if words.first().map(String::as_str) == Some("status") {
        return status(&words[1..], globals);
    }
    let flags = parse(words)?;
    let token_file = flags.token_file.as_deref().ok_or_else(|| {
        Failure::bad_argument(
            "token-file",
            "sync needs --token-file <file> holding the hub token",
        )
    })?;
    let token = read_token(token_file)?;

    let vault = open_vault(globals)?;
    let state_dir = vault.state_dir().to_path_buf();

    let stored =
        HubConfig::load(&state_dir).map_err(|e| io_failure("sync/hub.json cannot be read", e))?;
    let config = HubConfig {
        url: match (&flags.hub, &stored) {
            (Some(url), _) => url.clone(),
            (None, Some(stored)) => stored.url.clone(),
            (None, None) => {
                return Err(Failure::bad_argument(
                    "hub",
                    "the first sync needs --hub <url> (https://...)",
                ));
            }
        },
        device: flags
            .device
            .clone()
            .or_else(|| stored.as_ref().map(|s| s.device.clone()))
            .unwrap_or_else(|| DEFAULT_DEVICE.to_owned()),
    };
    let transport = HttpTransport::new(&config.url, &token)
        .map_err(|message| Failure::bad_argument("hub", message))?;
    if stored.as_ref() != Some(&config) {
        config
            .store(&state_dir)
            .map_err(|e| io_failure("sync/hub.json cannot be written", e))?;
    }
    // The person's override: any hold, expired or not, is released before the cycle.
    let released = if flags.release.as_deref() == Some("true") {
        hold::release_any(&state_dir, hold::LOCK_WAIT).map_err(hold_failure)?
    } else {
        None
    };

    let vault = Mutex::new(vault);
    let options = CycleOptions {
        device: &config.device,
        ..CycleOptions::default()
    };
    let report = cycle(&vault, &transport, &options);
    let mut reply = serde_json::to_value(&report).map_err(|e| Failure::internal(e.to_string()))?;
    if released.is_some() {
        reply["released"] = json!(released);
    }
    if let Some(held) = &report.held {
        // Exit code 1: nothing was walked or sent.
        reply["code"] = json!("held");
        reply["message"] = json!(if held.expired {
            format!(
                "sync is held by {} ({:?}) and the hold has expired; nothing was sent. Only the person releases it: \
`basa sync --release true` releases it and syncs",
                held.hold.holder, held.hold.reason
            )
        } else {
            format!(
                "sync is held by {} ({:?}); nothing was sent. The holder releases it with `basa sync release \
--writer {}`; `basa sync --release true` releases it and syncs",
                held.hold.holder, held.hold.reason, held.hold.holder
            )
        });
    } else if !report.errors.is_empty() {
        // Exit code 1: the cycle stopped; what it saved stays saved and the next run resumes.
        reply["code"] = json!("io");
        reply["message"] = json!(report.errors.join("; "));
    }
    Ok(reply)
}
