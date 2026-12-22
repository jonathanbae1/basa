//! Conversions between core types and the FFI records. Pure functions over the index, so they run
//! without an open vault.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use basa_core::daily::{date_key, parse_date_key};
use basa_core::graph::{self, GraphLinkKind, GraphNodeKind, GraphOptions};
use basa_core::graph_layout::{LayoutOptions, layout};
use basa_core::links::{backlinks_to, unlinked_mentions as find_unlinked_mentions};
use basa_core::load::Loaded;
use basa_core::model::{PageKind, PageMeta, WorkspaceState};
use basa_core::ops::WriterClass;
use basa_core::ops::revision_of;
use basa_core::report::ReadOnlyReason;
use basa_core::search::{SearchSnippet, search_workspace_where};
use basa_core::tree::{effective_parent, flatten_tree};
use basa_vault::read::{read_file, sha256_hex};
use basa_vault::session::{PageRead, Vault, VaultError as CoreError};
use serde_json::{Value, json};

use crate::{
    FfiBacklink, FfiChangeOrigin, FfiGraph, FfiGraphLink, FfiGraphLinkKind, FfiGraphNode,
    FfiGraphNodeKind, FfiGraphOptions, FfiMention, FfiPageKind, FfiPageNode, FfiPageRead,
    FfiReadOnly, FfiSearchHit, FfiSnippet, VaultError,
};

/// The empty document of a page without content.
const EMPTY_DOC_JSON: &str = r#"{"type":"doc","content":[{"type":"paragraph"}]}"#;

fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

// ---------------------------------------------------------------- errors

/// A batch that a killed process left committed cannot be finished: the app shows this message and
/// serves nothing of the vault until a retry settles it.
pub(crate) fn batch_pending(error: &CoreError) -> VaultError {
    VaultError::Io {
        path: String::new(),
        message: format!("batch_pending: {error}"),
    }
}

/// A failure of `Vault::open`; `path` is what the caller passed.
pub(crate) fn open_error(error: CoreError, path: &str) -> VaultError {
    match error {
        CoreError::NotADirectory(path) => VaultError::NotADirectory {
            path: path.display().to_string(),
        },
        CoreError::StateInsideVault(state) => VaultError::Io {
            path: state.display().to_string(),
            message: "the local state directory is inside the workspace".into(),
        },
        CoreError::NotFound(what) => VaultError::Io {
            path: path.to_owned(),
            message: format!("not found: {what}"),
        },
        CoreError::Io { path, source } => VaultError::Io {
            path: path.display().to_string(),
            message: source.to_string(),
        },
        pending @ CoreError::BatchPending { .. } => batch_pending(&pending),
    }
}

/// A failure of `Vault::read_page` for `page_id`.
pub(crate) fn page_error(error: CoreError, page_id: &str) -> VaultError {
    match error {
        CoreError::NotFound(_) => VaultError::PageNotFound {
            page_id: page_id.to_owned(),
        },
        CoreError::NotADirectory(path) => VaultError::NotADirectory {
            path: path.display().to_string(),
        },
        CoreError::StateInsideVault(state) => VaultError::Io {
            path: state.display().to_string(),
            message: "the local state directory is inside the workspace".into(),
        },
        CoreError::Io { path, source } => VaultError::Io {
            path: path.display().to_string(),
            message: source.to_string(),
        },
        pending @ CoreError::BatchPending { .. } => batch_pending(&pending),
    }
}

/// A failure of `Vault::today`: the daily note could not be created (spec 2, `WriteRefused`).
pub(crate) fn write_error(error: CoreError) -> VaultError {
    VaultError::WriteRefused {
        message: error.to_string(),
    }
}

/// `YYYY-MM-DD` of a real calendar date. The core's parser also accepts overflowing days and months
/// (as JavaScript's `Date` does), so the date must survive a round trip.
pub(crate) fn validate_local_date(local_date: &str) -> Result<(), VaultError> {
    match parse_date_key(local_date) {
        Some(date) if date_key(date) == local_date => Ok(()),
        _ => Err(VaultError::InvalidArgument {
            name: "local_date".into(),
            message: format!("{local_date:?} is not a calendar date in YYYY-MM-DD form"),
        }),
    }
}

// ---------------------------------------------------------------- tree and mirror

fn page_kind(kind: PageKind) -> FfiPageKind {
    match kind {
        PageKind::Page => FfiPageKind::Page,
        PageKind::Journal => FfiPageKind::Journal,
        PageKind::Templates => FfiPageKind::Templates,
        PageKind::Database => FfiPageKind::Database,
        PageKind::Canvas => FfiPageKind::Canvas,
    }
}

/// The sidebar tree in pre-order. A page whose parent is missing is top level (the core shows it
/// there), so `parent_id` and `depth` agree.
pub(crate) fn page_tree(index: &Loaded) -> Vec<FfiPageNode> {
    let pages = &index.state.pages;
    flatten_tree(pages)
        .into_iter()
        .map(|(page, depth)| FfiPageNode {
            id: page.id.clone(),
            parent_id: effective_parent(pages, page).cloned(),
            path: page.path.clone(),
            title: page.display_title().to_owned(),
            icon: page.icon.clone(),
            kind: page_kind(page.kind),
            depth: count(depth),
            has_file: !index.folder_only.contains(&page.id),
            is_folder: page.kind == PageKind::Page
                && (index.folder_only.contains(&page.id)
                    || page.extra.get("basaFolder") == Some(&Value::Bool(true))),
        })
        .collect()
}

/// The bridge mirror in tree order, with metadata and the current file revisions.
pub(crate) fn mirror(vault: &Vault) -> Value {
    let index = vault.index();
    Value::Array(
        flatten_tree(&index.state.pages)
            .into_iter()
            .map(|(page, _)| {
                // The revision the index was built from, so a page read by the scan costs no file read here; a file the
                // scan lists without reading (not `.md`) is read now.
                let revision = if index.folder_only.contains(&page.id) {
                    None
                } else if let Some(revision) = vault.scanned_revision(&page.path) {
                    Some(revision.clone())
                } else {
                    match read_file(vault.root(), &page.path) {
                        Ok(bytes) => Some(revision_of(&bytes)),
                        Err(error) => {
                            eprintln!("cannot read mirror revision for {}: {error}", page.path);
                            None
                        }
                    }
                };
                json!({
                    "id": page.id,
                    "path": page.path,
                    "title": page.display_title(),
                    "icon": page.icon,
                    "parent": effective_parent(&index.state.pages, page),
                    "kind": page.kind,
                    "tags": page.tags,
                    "properties": page.properties,
                    "extra": page.extra,
                    "database": page.database,
                    "cover": page.cover,
                    "dailyDate": page.daily_date,
                    "createdAt": page.created_at,
                    "updatedAt": page.updated_at,
                    "trashedAt": page.trashed_at,
                    "archivedAt": page.archived_at,
                    "favorite": page.favorite,
                    "hideTasks": page.hide_tasks,
                    "revision": revision,
                })
            })
            .collect(),
    )
}

// ---------------------------------------------------------------- read_page

/// The code and the English display text of a read-only reason (`spec/FORMAT.md` LIM-6). The
/// match has no wildcard: a new core reason must be added here on purpose.
pub(crate) fn read_only(reason: ReadOnlyReason) -> FfiReadOnly {
    let (code, message) = match reason {
        ReadOnlyReason::OverLimit => ("over_limit", "File too large to edit"),
        ReadOnlyReason::InvalidUtf8 => ("invalid_utf8", "Invalid UTF-8"),
        ReadOnlyReason::FrontmatterError => ("frontmatter_error", "Invalid frontmatter"),
        ReadOnlyReason::DepthLimit => ("depth_limit", "Nested too deeply to edit"),
        ReadOnlyReason::NodeLimit => ("node_limit", "Too many blocks to edit"),
        ReadOnlyReason::UnknownType => ("unknown_type", "Contains content the editor cannot edit"),
    };
    FfiReadOnly {
        code: code.into(),
        message: message.into(),
    }
}

/// A folder-only page has no file: the empty document, no read-only reason and the revision
/// of zero bytes.
pub(crate) fn folder_only_read(page: &PageMeta) -> FfiPageRead {
    FfiPageRead {
        page_id: page.id.clone(),
        path: page.path.clone(),
        title: page.display_title().to_owned(),
        revision: revision_of(&[]),
        doc_json: EMPTY_DOC_JSON.into(),
        read_only: None,
    }
}

pub(crate) fn page_read(read: &PageRead) -> Result<FfiPageRead, VaultError> {
    // The over-limit shape (ENV-9) has no tree: it gets the empty document.
    let doc_json = match read.doc() {
        Some(doc) => serde_json::to_string(doc).map_err(|error| VaultError::Internal {
            message: format!("cannot serialize the block tree of {}: {error}", read.id),
        })?,
        None => EMPTY_DOC_JSON.into(),
    };
    Ok(FfiPageRead {
        page_id: read.id.clone(),
        path: read.path.clone(),
        title: read.title.clone(),
        revision: read.revision.clone(),
        doc_json,
        read_only: read.read_only.map(read_only),
    })
}

// ---------------------------------------------------------------- search and backlinks

/// Milliseconds since the Unix epoch, the unit of `PageMeta::updated_at`. The core has no clock.
pub(crate) fn now_ms() -> f64 {
    // A clock before 1970 only loses the recency bonus of the score.
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |elapsed| elapsed.as_millis() as f64)
}

fn snippet(snippet: SearchSnippet) -> FfiSnippet {
    FfiSnippet {
        before: snippet.before,
        matched: snippet.r#match,
        after: snippet.after,
    }
}

pub(crate) fn search(
    state: &WorkspaceState,
    query: &str,
    limit: u32,
    now: f64,
) -> Vec<FfiSearchHit> {
    search_where(state, query, limit, now, |_| true)
}

pub(crate) fn search_where(
    state: &WorkspaceState,
    query: &str,
    limit: u32,
    now: f64,
    include: impl Fn(&str) -> bool,
) -> Vec<FfiSearchHit> {
    search_workspace_where(state, query, limit as usize, 1, now, include)
        .into_iter()
        .map(|result| FfiSearchHit {
            page_id: result.page.id.clone(),
            title: result.page.display_title().to_owned(),
            icon: result.page.icon.clone(),
            path: result.path,
            score: result.score,
            title_match: result.title_match,
            snippet: result.snippet.map(snippet),
        })
        .collect()
}

pub(crate) fn backlinks(
    state: &WorkspaceState,
    page_id: &str,
) -> Result<Vec<FfiBacklink>, VaultError> {
    if !state.pages.contains_key(page_id) {
        return Err(VaultError::PageNotFound {
            page_id: page_id.to_owned(),
        });
    }
    Ok(backlinks_to(state, page_id)
        .into_iter()
        .map(|backlink| FfiBacklink {
            source_id: backlink.source.id.clone(),
            title: backlink.source.display_title().to_owned(),
            icon: backlink.source.icon.clone(),
            contexts: backlink.contexts,
        })
        .collect())
}

pub(crate) fn unlinked_mentions(
    state: &WorkspaceState,
    page_id: &str,
    limit: u32,
) -> Result<Vec<FfiMention>, VaultError> {
    if !state.pages.contains_key(page_id) {
        return Err(VaultError::PageNotFound {
            page_id: page_id.to_owned(),
        });
    }
    Ok(find_unlinked_mentions(state, page_id, limit as usize)
        .into_iter()
        .map(|mention| FfiMention {
            source_id: mention.source.id.clone(),
            title: mention.source.display_title().to_owned(),
            icon: mention.source.icon.clone(),
            snippet: mention.snippet,
            block: count(mention.block),
            from: count(mention.from),
            to: count(mention.to),
            text: mention.text,
        })
        .collect())
}

// ---------------------------------------------------------------- graph

pub(crate) fn graph(state: &WorkspaceState, options: &FfiGraphOptions) -> FfiGraph {
    let built = graph::build_graph(
        state,
        &GraphOptions {
            orphans: options.orphans,
            tags: options.tags,
            hierarchy: options.hierarchy,
            focus: options.focus.clone(),
            depth: options.depth as usize,
        },
    );
    let ids: Vec<String> = built.nodes.iter().map(|node| node.id.clone()).collect();
    let position: HashMap<&str, usize> = ids
        .iter()
        .enumerate()
        .map(|(index, id)| (id.as_str(), index))
        .collect();
    // `build_graph` keeps only links whose ends are nodes, so both lookups succeed.
    let pairs: Vec<(usize, usize)> = built
        .links
        .iter()
        .filter_map(|link| {
            Some((
                *position.get(link.source.as_str())?,
                *position.get(link.target.as_str())?,
            ))
        })
        .collect();
    let positions = layout(&ids, &pairs, &LayoutOptions::default());
    let nodes = built
        .nodes
        .into_iter()
        .zip(positions)
        .map(|(node, (x, y))| FfiGraphNode {
            id: node.id,
            label: node.label,
            kind: match node.kind {
                GraphNodeKind::Page => FfiGraphNodeKind::Page,
                GraphNodeKind::Tag => FfiGraphNodeKind::Tag,
            },
            page_id: node.page_id,
            degree: count(node.degree),
            group: node.group,
            x,
            y,
        })
        .collect();
    let links = built
        .links
        .into_iter()
        .map(|link| FfiGraphLink {
            source: link.source,
            target: link.target,
            kind: match link.kind {
                GraphLinkKind::Link => FfiGraphLinkKind::Link,
                GraphLinkKind::Child => FfiGraphLinkKind::Child,
                GraphLinkKind::Tag => FfiGraphLinkKind::Tag,
            },
        })
        .collect();
    FfiGraph { nodes, links }
}

// ---------------------------------------------------------------- change origin

/// Whether a change of `path` is reported in `FfiChangeEvent::files`: a file the Files list shows (`is_listed_file`).
pub(crate) fn is_reported_file(path: &str) -> bool {
    basa_vault::files::is_listed_file(path)
}

/// `Coordinated` when the journal knows the current bytes of every changed page as written through
/// the write path; `Direct` otherwise, also when nothing changed but removals or a file cannot be
/// read (the journal then has no record to compare with).
pub(crate) fn batch_origin(vault: &Vault, changed: &[String]) -> FfiChangeOrigin {
    let coordinated = !changed.is_empty()
        && changed.iter().all(|id| {
            let Some(meta) = vault.index().state.pages.get(id) else {
                return false;
            };
            let Ok(bytes) = read_file(vault.root(), &meta.path) else {
                return false;
            };
            vault.class_of(&meta.path, &sha256_hex(&bytes)) == Some(WriterClass::Coordinated)
        });
    if coordinated {
        FfiChangeOrigin::Coordinated
    } else {
        FfiChangeOrigin::Direct
    }
}
