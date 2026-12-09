//! The web view's read-only copy of the page index and the lookups that read it.
//!
//! The editor passes the mirror once (`setMirror`, the `pages` array of the bridge's `mirror`
//! message, `spec/BRIDGE.md`) and every later lookup reads it here instead of crossing the
//! boundary with the whole index. Page order within a parent is the order of the entries, as in
//! `editor/src/host/mirror.ts`.

use crate::api::{order_key_of, page_from};
use crate::host::{self, Kind};
use basa_core::markdown::{FileRef, Namer, Resolver};
use basa_core::model::{PageId, WorkspaceState};
use basa_core::search::resolve_link_target;
use serde::Deserialize;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// One entry of the bridge's `mirror` message (`MirrorPage`).
#[derive(Debug, Deserialize)]
struct MirrorPage {
    id: PageId,
    #[serde(default)]
    path: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    parent: Option<PageId>,
    #[serde(default)]
    revision: Option<String>,
    #[serde(flatten)]
    metadata: serde_json::Map<String, Value>,
}

#[derive(Default)]
pub struct Mirror {
    pub state: WorkspaceState,
    pub revisions: HashMap<PageId, Option<String>>,
    by_path: HashMap<String, PageId>,
}

thread_local! {
    // swapped whole, so a callback that sets a new mirror while a call reads the old one is safe
    static MIRROR: RefCell<Rc<Mirror>> = RefCell::new(Rc::new(Mirror::default()));
}

impl Mirror {
    fn from_pages(pages: Vec<MirrorPage>) -> Result<Mirror, String> {
        let mut mirror = Mirror::default();
        let mut counts: HashMap<Option<PageId>, f64> = HashMap::new();
        for page in pages {
            let order = counts.entry(page.parent.clone()).or_insert(0.0);
            let mut fields = page.metadata;
            fields.insert("id".into(), Value::String(page.id.clone()));
            fields.insert("path".into(), Value::String(page.path.clone()));
            fields.insert("title".into(), Value::String(page.title));
            fields.insert("icon".into(), serde_json::to_value(page.icon).unwrap());
            fields.insert(
                "parentId".into(),
                serde_json::to_value(page.parent).unwrap(),
            );
            fields.insert("order".into(), serde_json::json!(*order));
            fields.insert("orderKey".into(), Value::String(order_key_of(*order)));
            let meta = page_from(&Value::Object(fields)).map_err(|e| e.message)?;
            *order += 1.0;
            mirror.by_path.insert(page.path, page.id.clone());
            mirror.revisions.insert(page.id.clone(), page.revision);
            mirror.state.pages.insert(page.id, meta);
        }
        Ok(mirror)
    }
}

/// Replaces the mirror; returns the number of pages it holds.
pub fn set(pages: &Value) -> Result<usize, String> {
    let pages =
        Vec::<MirrorPage>::deserialize(pages).map_err(|e| format!("invalid mirror: {e}"))?;
    let mirror = Mirror::from_pages(pages)?;
    let count = mirror.state.pages.len();
    MIRROR.with(|m| *m.borrow_mut() = Rc::new(mirror));
    Ok(count)
}

/// Runs `f` on the current mirror, which stays as it is for the whole call.
pub fn with<R>(f: impl FnOnce(&Mirror) -> R) -> R {
    let mirror = MIRROR.with(|m| Rc::clone(&m.borrow()));
    f(&mirror)
}

/// Which of the optional callbacks the caller passed; those are asked instead of the mirror.
#[derive(Debug, Clone, Copy, Default)]
pub struct HostFlags {
    pub resolve_page: bool,
    pub resolve_link: bool,
    pub resolve_file: bool,
    pub title_of: bool,
    pub link_target: bool,
    pub file_path: bool,
}

impl HostFlags {
    /// From the `host` array of an options object: the names of the callbacks the caller passed.
    pub fn from_options(options: &Value) -> HostFlags {
        let mut flags = HostFlags::default();
        let names = options.get("host").and_then(Value::as_array);
        for name in names.into_iter().flatten().filter_map(Value::as_str) {
            match name {
                "resolvePage" => flags.resolve_page = true,
                "resolveLink" => flags.resolve_link = true,
                "resolveFile" => flags.resolve_file = true,
                "titleOf" => flags.title_of = true,
                "linkTarget" => flags.link_target = true,
                "filePath" => flags.file_path = true,
                _ => {}
            }
        }
        flags
    }
}

/// The mapping's `Resolver` and `Namer` over the mirror, with the caller's own callbacks winning
/// where it passed them.
pub struct Lookups<'a> {
    pub mirror: &'a Mirror,
    pub host: HostFlags,
    pub keep_unresolved: bool,
}

impl<'a> Lookups<'a> {
    pub fn new(mirror: &'a Mirror, options: &Value) -> Self {
        Lookups {
            mirror,
            host: HostFlags::from_options(options),
            keep_unresolved: options
                .get("keepUnresolved")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        }
    }
}

/// `%41`-style escapes in a relative link; anything that is not valid UTF-8 is left as written.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = text.get(i + 1..i + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

impl Resolver for Lookups<'_> {
    fn resolve_page(&self, target: &str) -> Option<PageId> {
        if self.host.resolve_page {
            return host::ask(Kind::ResolvePage, target);
        }
        resolve_link_target(&self.mirror.state, target)
    }

    /// A link relative to the vault root, such as `Folder/Page.md`; the mirror knows page paths
    /// only, so a link relative to the page's own folder is not resolved here.
    fn resolve_link(&self, href: &str) -> Option<PageId> {
        if self.host.resolve_link {
            return host::ask(Kind::ResolveLink, href);
        }
        let decoded = percent_decode(href);
        let path = decoded.strip_prefix("./").unwrap_or(&decoded);
        self.mirror.by_path.get(path).cloned()
    }

    /// Files are not in the mirror, so only the caller's own callback can answer.
    fn resolve_file(&self, href: &str) -> Option<FileRef> {
        if !self.host.resolve_file {
            return None;
        }
        let reply: Value = serde_json::from_str(&host::ask(Kind::ResolveFile, href)?).ok()?;
        Some(FileRef {
            file_id: reply.get("fileId")?.as_str()?.to_string(),
            name: reply.get("name")?.as_str()?.to_string(),
            image: reply.get("image")?.as_bool()?,
        })
    }

    fn keep_unresolved(&self) -> bool {
        self.keep_unresolved
    }
}

impl Namer for Lookups<'_> {
    fn title_of(&self, id: &str) -> Option<String> {
        if self.host.title_of {
            return host::ask(Kind::TitleOf, id);
        }
        self.mirror
            .state
            .pages
            .get(id)
            .map(|page| page.display_title().to_string())
    }

    /// Use the caller’s link-target override; otherwise the serializer falls back to the page title.
    fn link_target(&self, id: &str) -> Option<String> {
        if self.host.link_target {
            return host::ask(Kind::LinkTarget, id);
        }
        None
    }

    /// Files are not in the mirror, so only the caller's own callback can name one.
    fn file_path(&self, file_id: &str) -> Option<String> {
        if self.host.file_path {
            return host::ask(Kind::FilePath, file_id);
        }
        None
    }
}
