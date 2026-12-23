//! Grants belong to a request, not to the model's history or the links it follows.
use std::cell::RefCell;
use std::collections::BTreeMap;

use basa_core::{load::Loaded, model::PageMeta, tree, vault_paths::is_in_trash};
use basa_vault::session::Vault;

use super::{FfiAssistantRequest, FfiAssistantScope};

/// Only ids actually read when constructing the question can be roots. An open
/// page also listed as an explicit connection is still a connection.
#[derive(Default)]
pub(super) struct Grants<'a> {
    open: Option<&'a str>,
    connected: Vec<&'a str>,
    workspace: bool,
}

impl<'a> Grants<'a> {
    pub fn new(request: &'a FfiAssistantRequest) -> Self {
        Self {
            workspace: request.scope == FfiAssistantScope::Workspace,
            ..Self::default()
        }
    }

    pub fn include(&mut self, request: &'a FfiAssistantRequest, id: &str) {
        if let Some(root) = request
            .added_page_ids
            .iter()
            .find(|root| root.as_str() == id)
        {
            self.connected.push(root);
        } else if request.page_id.as_deref() == Some(id) {
            self.open = request.page_id.as_deref();
        }
    }

    pub fn direct(&self, id: &str) -> bool {
        self.workspace || self.open == Some(id) || self.connected.contains(&id)
    }

    pub fn view<'v>(&'v self, vault: &'v Vault) -> View<'v> {
        View {
            grants: self,
            vault,
            checked: RefCell::default(),
        }
    }
}

/// A view lives only as long as a vault lock. Recheck the actual ancestry after
/// every model turn, including when the page moved without changing its bytes.
pub(super) struct View<'v> {
    grants: &'v Grants<'v>,
    vault: &'v Vault,
    checked: RefCell<BTreeMap<&'v str, bool>>,
}

fn lineage(index: &Loaded, id: &str, mut visit: impl FnMut(&PageMeta) -> bool) -> bool {
    let Some(first) = index.state.pages.get(id) else {
        return false;
    };
    for page in std::iter::once(first).chain(tree::ancestors_of(&index.state.pages, id)) {
        if page.trashed_at.is_some()
            || is_in_trash(&page.path)
            || (!index.folder_only.contains(&page.id)
                && index
                    .pages
                    .get(&page.id)
                    .is_none_or(|p| p.read_only.is_some()))
            || !visit(page)
        {
            return false;
        }
        if page.parent_id.is_none() {
            return true;
        }
    }
    // ancestry stops early for a missing parent or a cycle, neither is a root.
    false
}

impl View<'_> {
    fn current(&self, id: &str) -> bool {
        let Some(page) = self.vault.index().state.pages.get(id) else {
            return false;
        };
        *self
            .checked
            .borrow_mut()
            .entry(&page.id)
            .or_insert_with(|| {
                if self.vault.index().folder_only.contains(id) {
                    return basa_vault::paths::resolve(self.vault.root(), &page.path)
                        .is_ok_and(|dir| dir.is_dir());
                }
                self.vault
                    .assistant_read(id)
                    .is_ok_and(|(_, rev)| self.vault.scanned_revision(&page.path) == Some(&rev))
            })
    }

    pub fn readable_ancestors(&self, id: &str) -> bool {
        lineage(self.vault.index(), id, |p| {
            (p.id == id && !self.vault.index().folder_only.contains(id)) || self.current(&p.id)
        })
    }

    pub fn subtree(&self, id: &str) -> bool {
        if self.grants.workspace {
            return true;
        }
        if self.grants.connected.is_empty() {
            return false;
        }
        let mut connected = false;
        let valid = lineage(self.vault.index(), id, |p| {
            connected |= self.grants.connected.contains(&p.id.as_str());
            true
        });
        valid && connected && self.readable_ancestors(id)
    }

    pub fn permits(&self, id: &str) -> bool {
        self.grants.workspace
            || if self.grants.open == Some(id) {
                self.readable_ancestors(id)
            } else {
                self.subtree(id)
            }
    }

    /// Search snippets, task text and child labels come from the index rather
    /// than a fresh page read. Don't disclose a stale or now-inaccessible file.
    pub fn permits_indexed(&self, id: &str) -> bool {
        self.grants.workspace || (self.permits(id) && self.current(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use basa_core::{
        envelope::{LIMITS, parse_page},
        markdown::NoResolver,
    };

    #[test]
    fn no_grant_through_an_incomplete_trashed_or_cyclic_chain() {
        let mut index = Loaded::default();
        for (id, parent) in [
            ("top", None),
            ("middle", Some("top")),
            ("leaf", Some("middle")),
        ] {
            index.state.pages.insert(
                id.into(),
                PageMeta::new(id.into(), parent.map(str::to_owned), format!("{id}.md")),
            );
            index
                .pages
                .insert(id.into(), parse_page(b"content", &NoResolver, LIMITS));
        }
        assert!(lineage(&index, "leaf", |_| true));
        index.state.pages.get_mut("top").unwrap().parent_id = Some("middle".into());
        assert!(!lineage(&index, "leaf", |_| true));
        index.state.pages.get_mut("top").unwrap().parent_id = None;
        index.state.pages.get_mut("middle").unwrap().trashed_at = Some(1.);
        assert!(!lineage(&index, "leaf", |_| true));
        index.state.pages.remove("middle");
        assert!(!lineage(&index, "leaf", |_| true));
    }
}
