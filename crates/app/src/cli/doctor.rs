//! Check the selected vault and, if configured, its sync hub without syncing or holding the lock.

use std::fs::{self, File, OpenOptions as FileOptions};
use std::io::{self, BufReader};
use std::path::{Path, PathBuf};
use std::time::Duration;

use basa_sync::state::HubConfig;
use basa_vault::base_store::{FileBaseStore, state_dir_for};
use basa_vault::journal::Journal;
use basa_vault::lock::LockGuard;
use basa_vault::retrieval::IndexState;
use basa_vault::session::{OpenOptions, Vault};
use serde_json::{Value, json};
use ureq::Agent;
use ureq::http::Uri;

use crate::door::{args::valid_writer, replies::Failure, table::CliTable};

pub(super) const TABLE: CliTable = CliTable::new("checks", &["check", "status", "message", "fix"]);
const STATE_FIX: &str = "Restore read and write permissions on the Basa state directory, or point BASA_STATE_DIR to a writable directory outside the workspace.";
const TOKEN_FIX: &str = "Supply a current device bearer token with --token.";
const HUB_FIX: &str =
    "Check the URL and network, and make sure the hub is running a Basa version with /v1/whoami.";

pub(super) fn run(root: &Path, words: &[String]) -> Result<Value, Failure> {
    let (mut hub, mut token, mut index) = (None, None, None);
    let mut words = words.iter().map(String::as_str);
    while let Some(flag) = words.next() {
        let slot = match flag {
            "--hub" => &mut hub,
            "--token" => &mut token,
            "--search-index" => &mut index,
            word => {
                return Err(Failure::bad_argument(
                    "command",
                    format!("unexpected doctor argument {word}"),
                ));
            }
        };
        let name = &flag[2..];
        let value = words
            .next()
            .filter(|value| !value.starts_with("--"))
            .ok_or_else(|| Failure::bad_argument(name, format!("{flag} needs a value")))?;
        if slot.replace(value).is_some() {
            return Err(Failure::bad_argument(
                name,
                format!("{flag} was given twice"),
            ));
        }
    }
    if !matches!(index, None | Some("clear" | "rebuild" | "status")) {
        return Err(Failure::bad_argument(
            "search-index",
            "Choose status, clear or rebuild.",
        ));
    }
    let options = OpenOptions {
        state_root: std::env::var_os("BASA_STATE_DIR").map(PathBuf::from),
    };
    let vault = Vault::open(root, options.clone());
    let mut checks = Vec::new();
    add(
        &mut checks,
        "vault",
        vault.as_ref().map(|_| "Workspace opened."),
        "Pass an existing workspace folder with --workspace and check that it can be read and its state directory can be created.",
    );

    let state = vault
        .as_ref()
        .map(|vault| vault.state_dir().to_owned())
        .or_else(|_| state_dir_for(root, options.state_root.as_deref()));
    add(
        &mut checks,
        "state_dir",
        in_state(&state, |dir| {
            write_probe(dir)?;
            Ok(format!("{} is writable.", dir.display()))
        }),
        STATE_FIX,
    );
    add(
        &mut checks,
        "lock",
        LockGuard::acquire(root).map(|_| "Workspace lock taken and released."),
        "Wait for the current writer to finish and check that the workspace folder is writable.",
    );
    add(
        &mut checks,
        "journal",
        in_state(&state, Journal::open).map(|_| "Write journal is readable."),
        "Restore read permissions on the state directory's journal and its segments.",
    );
    add(
        &mut checks,
        "base_store",
        in_state(&state, read_base_store).map(|()| "Base store is readable."),
        "Restore read permissions on the state directory's base store and its revision files.",
    );

    if let Ok(vault) = &vault {
        add(
            &mut checks,
            "search_index",
            search_index(vault, index),
            "Check state directory permissions and run doctor --search-index rebuild. Search can still scan the workspace without the local index.",
        );
    }

    let configured = match hub {
        Some(url) => Ok(Some(url.to_owned())),
        None => state
            .as_ref()
            .ok()
            .map_or(Ok(None), |state| HubConfig::load(state))
            .map(|config| config.map(|config| config.url)),
    };
    match configured {
        Ok(Some(url)) => check_hub(&mut checks, &url, token),
        Ok(None) if token.is_some() => add(
            &mut checks,
            "hub_config",
            Err::<String, _>("No hub URL is configured."),
            "Supply --hub <url> or run basa sync to configure the hub.",
        ),
        Ok(None) => {}
        Err(error) => add(
            &mut checks,
            "hub_config",
            Err::<String, _>(error),
            "Repair the state directory's sync/hub.json, or pass --hub <url>.",
        ),
    }
    Ok(json!({"ok": checks.iter().all(|check| check["status"] == "ok"), "checks": checks}))
}

fn search_index(vault: &Vault, command: Option<&str>) -> io::Result<String> {
    let info = match command {
        Some("clear") => {
            vault.clear_search_index()?;
            return Ok("Local search index cleared.".into());
        }
        Some("rebuild") => vault.rebuild_search_index()?,
        _ => vault.search_index_status(),
    };
    match info.state {
        IndexState::Stale => Err(io::Error::other("The workspace scan is out of date.")),
        IndexState::Degraded => {
            Err(io::Error::other(info.problem.unwrap_or_else(|| {
                "The search index is unavailable.".into()
            })))
        }
        IndexState::OverCapacity => {
            Ok("The index exceeds its local storage limit. Search uses the workspace scan.".into())
        }
        _ if info.disk_bytes == 0 => Ok("No persisted search index. Built on demand.".into()),
        _ => Ok(format!(
            "Local search index readable ({} bytes).",
            info.disk_bytes
        )),
    }
}

fn add(
    checks: &mut Vec<Value>,
    name: &str,
    result: Result<impl Into<String>, impl ToString>,
    fix: &str,
) {
    let (status, message, fix) = match result {
        Ok(message) => ("ok", message.into(), None),
        Err(error) => ("fail", error.to_string(), Some(fix)),
    };
    checks.push(json!({"check": name, "status": status, "message": message, "fix": fix}));
}

fn in_state<T>(
    dir: &io::Result<PathBuf>,
    action: impl FnOnce(&Path) -> io::Result<T>,
) -> io::Result<T> {
    dir.as_deref()
        .map_err(|error| io::Error::new(error.kind(), error.to_string()))
        .and_then(|path| {
            action(path).map_err(|error| {
                io::Error::new(error.kind(), format!("{}: {error}", path.display()))
            })
        })
}

fn write_probe(state: &Path) -> io::Result<()> {
    if fs::metadata(state)?.permissions().readonly() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the directory is read-only",
        ));
    }
    let probe = state.join(format!(".doctor-{}", std::process::id()));
    drop(
        FileOptions::new()
            .write(true)
            .create_new(true)
            .open(&probe)?,
    );
    fs::remove_file(probe)
}

fn read_base_store(state: &Path) -> io::Result<()> {
    let base = FileBaseStore::new(state)?;
    for shard in fs::read_dir(base.dir())? {
        let shard = shard?;
        if shard.file_name() == "tmp" || !shard.file_type()?.is_dir() {
            continue;
        }
        for entry in fs::read_dir(shard.path())? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                File::open(entry.path())?;
            }
        }
    }
    Ok(())
}

fn check_hub(checks: &mut Vec<Value>, base: &str, token: Option<&str>) {
    let base = base.trim().trim_end_matches('/');
    let secure = base.parse::<Uri>().is_ok_and(|uri| {
        uri.host().is_some()
            && !base.contains(['?', '#', '@'])
            && match uri.scheme_str() {
                Some("https") => true,
                Some("http") => uri.host() == Some("127.0.0.1"),
                _ => false,
            }
    });
    if !secure {
        add(
            checks,
            "hub",
            Err::<String, _>("The hub URL cannot safely carry a bearer token."),
            "Use an https:// hub URL (http://127.0.0.1 is allowed for a local hub).",
        );
        return;
    }
    let agent: Agent = Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .into();
    let endpoint = format!("{base}/v1/whoami");
    let mut request = agent.get(endpoint);
    let token = token
        .map(str::trim)
        .filter(|token| !token.is_empty() && !token.contains(['\r', '\n']));
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let response = match request.call() {
        Ok(response) => response,
        Err(error) => {
            add(checks, "hub", Err::<String, _>(error), HUB_FIX);
            return;
        }
    };
    let status = response.status().as_u16();
    if !matches!(status, 200 | 401 | 403) {
        add(
            checks,
            "hub",
            Err::<String, _>(format!("/v1/whoami returned HTTP {status}.")),
            HUB_FIX,
        );
        return;
    }
    add(
        checks,
        "hub",
        Ok::<_, String>("Hub answered /v1/whoami."),
        HUB_FIX,
    );
    if token.is_none() || status != 200 {
        let why = if token.is_none() {
            "No usable bearer token was supplied.".to_owned()
        } else {
            format!("Hub refused the bearer token (HTTP {status}).")
        };
        add(checks, "hub_token", Err::<String, _>(why), TOKEN_FIX);
        return;
    }
    let reader = response.into_body().into_with_config().limit(4096).reader();
    let identity: Result<Value, _> = serde_json::from_reader(BufReader::new(reader));
    let Some((writer, kind)) = identity.as_ref().ok().and_then(|id| {
        let writer = id
            .get("writer")?
            .as_str()
            .filter(|name| valid_writer(name))?;
        let kind = id
            .get("kind")?
            .as_str()
            .filter(|kind| matches!(*kind, "device" | "agent"))?;
        Some((writer, kind))
    }) else {
        add(
            checks,
            "hub_token",
            Err::<String, _>("The server did not return a Basa token identity."),
            HUB_FIX,
        );
        return;
    };
    add(
        checks,
        "hub_token",
        Ok::<_, String>(format!("Hub accepted the token for {writer}.")),
        TOKEN_FIX,
    );
    let kind = if kind == "device" {
        Ok("Device token can be used for sync.")
    } else {
        Err("This is an agent token; sync needs a device token.")
    };
    add(checks, "hub_token_kind", kind, TOKEN_FIX);
}
