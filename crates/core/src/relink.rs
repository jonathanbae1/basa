//! Links that must be rewritten after a page moved or was copied.
//!
//! A move changes the path of the page and of everything below it, and a copy adds pages that
//! share names and titles with the originals. Neither changes what an author meant by a link, so
//! the rule is the same for both: `capture` records what every link of a page resolved to before,
//! the vault changes, and `relink` rewrites exactly the links that now resolve to something else
//! (or to nothing) so that they name what they named. `[[Title]]` links that still resolve the
//! same are not touched, as the rename leaves them; a path-qualified or relative link is
//! rewritten in the form the author used, relative to the page's folder after the change.
//!
//! The `[[link]]` values of a row's relation properties in the frontmatter follow the same
//! rule with the resolution of the property (`relation.rs`, which is database-scoped) in place of
//! the body's, and are patched in place: only the target's bytes change, and a rewritten link is
//! the text the relation's own link builder writes (a title, or `Database/Row` when the title is
//! not unique). Pure, as `retarget`, whose scanner it shares.

use crate::envelope::Page;
use crate::markdown::Resolver;
use crate::model::PageId;
use crate::retarget::{
    BlockEdit, RetargetError, Site, SiteKind, edit_relations, edit_spans, markdown_title,
    target_end,
};
use crate::vault_paths::relative_path;
use std::collections::{BTreeMap, BTreeSet};

/// What a link names: a page, or a file that is not a page (an attachment).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Target {
    Page(PageId),
    /// The vault-relative path of the file.
    File(String),
}

/// How a target is looked up: a wiki link by name, title or path, a Markdown link by path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Lookup {
    Wiki,
    Path,
}

impl Lookup {
    fn of(kind: SiteKind) -> Lookup {
        match kind {
            SiteKind::Wiki | SiteKind::WikiEmbed => Lookup::Wiki,
            SiteKind::Link | SiteKind::Image | SiteKind::Definition => Lookup::Path,
        }
    }
}

/// The relation properties of a page's database and how their links are read and written, as the
/// vault is when the closure is built (`capture` takes the vault before a change, `relink` after it).
pub struct RelationLinks<'a> {
    /// The names of the relation properties that hold links in a row's frontmatter (not the computed
    /// reverse ones).
    pub properties: &'a [String],
    /// The page a link of the property (its name, then the link target without anchor) resolves to;
    /// `None` for a link that is broken or ambiguous.
    pub resolve: &'a dyn Fn(&str, &str) -> Option<PageId>,
    /// The text inside `[[ ]]` that names the page in the property: its title when that is unique,
    /// else its path.
    pub link: &'a dyn Fn(&str, &PageId) -> Option<String>,
}

/// What the links of one page resolved to, keyed by how and as what the source wrote them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Before {
    named: BTreeMap<(Lookup, String), Target>,
    /// The pages the relation links of the frontmatter named, by property name and target as written.
    relations: BTreeMap<(String, String), PageId>,
    /// Links that `relink` writes as a path even when they still resolve to `named`: a bare name that
    /// reaches the copy today shares its name with the original (`remapped`).
    pinned: BTreeSet<(Lookup, String)>,
}

impl Before {
    /// The pages the links name, for a caller that wants to know whether the page links into a set.
    pub fn pages(&self) -> impl Iterator<Item = &PageId> {
        let body = self.named.values().filter_map(|target| match target {
            Target::Page(id) => Some(id),
            Target::File(_) => None,
        });
        body.chain(self.relations.values())
    }

    /// What the links of a page's copy have to name when a link to a page of the copied subtree means
    /// that page's copy (`copies`: original id to copy id), as it does for a page made from a template
    /// or saved as one. Links to other pages and to files keep their targets. A wiki link that
    /// names its page by a bare name or title is pinned: the original keeps that name, so the link is
    /// written as the copy's path whether or not it resolves to the copy now, and stays on the copy
    /// when another copy of the same pages is made later.
    pub fn remapped(&self, copies: &BTreeMap<PageId, PageId>) -> Before {
        let mut after = Before {
            named: BTreeMap::new(),
            relations: BTreeMap::new(),
            pinned: self.pinned.clone(),
        };
        for (key, id) in &self.relations {
            after
                .relations
                .insert(key.clone(), copies.get(id).unwrap_or(id).clone());
        }
        for (key, target) in &self.named {
            let copy = match target {
                Target::Page(id) => copies.get(id),
                Target::File(_) => None,
            };
            match copy {
                Some(copy) => {
                    let (lookup, written) = key;
                    let path = &written[..target_end(written)];
                    if *lookup == Lookup::Wiki && !path.contains('/') && !path.starts_with('.') {
                        after.pinned.insert(key.clone());
                    }
                    after.named.insert(key.clone(), Target::Page(copy.clone()));
                }
                None => {
                    after.named.insert(key.clone(), target.clone());
                }
            }
        }
        after
    }
}

fn resolve(lookup: Lookup, target: &str, resolver: &dyn Resolver) -> Option<Target> {
    let path = &target[..target_end(target)];
    let page = match lookup {
        Lookup::Wiki => resolver.resolve_page(path),
        Lookup::Path => resolver.resolve_link(path),
    };
    page.map(Target::Page).or_else(|| {
        resolver
            .resolve_file(path)
            .map(|file| Target::File(file.file_id))
    })
}

/// What every link of `page` (the parse of `source`) resolves to with `resolver`, which reads
/// the page's folder as it is before the change; with `relations`, also the links of the row's
/// relation properties in the frontmatter (`capture_relations`).
pub fn capture(
    page: &Page,
    source: &[u8],
    resolver: &dyn Resolver,
    relations: Option<&RelationLinks>,
) -> Result<Before, RetargetError> {
    let mut before = Before::default();
    edit_spans(page, source, &|_| true, &mut |site: &Site| {
        let lookup = Lookup::of(site.kind);
        if let Some(target) = resolve(lookup, site.target, resolver) {
            before
                .named
                .insert((lookup, site.target.to_owned()), target);
        }
        None
    })?;
    if let Some(relations) = relations {
        before.relations = capture_relations(page, source, relations).relations;
    }
    Ok(before)
}

/// What the relation links of the frontmatter of `page` resolve to, and nothing of its body.
pub fn capture_relations(page: &Page, source: &[u8], relations: &RelationLinks) -> Before {
    let mut before = Before::default();
    edit_relations(page, source, relations.properties, &mut |property, site| {
        if let Some(id) = (relations.resolve)(property, site.target) {
            before
                .relations
                .insert((property.to_owned(), site.target.to_owned()), id);
        }
        None
    });
    before
}

/// The edits that make the links of `page` (the parse of `source`, now in folder `dir`) name
/// again what `before` says they named. `resolver` reads the vault as it is after the change and
/// `place` says where a target is now: the page's file (or the folder of a folder-only page) or
/// the file's path; a link whose target `place` does not know is left as it is. With `relations`,
/// the relation links of the frontmatter are rewritten too (`relink_relations`).
pub fn relink(
    page: &Page,
    source: &[u8],
    dir: &str,
    before: &Before,
    resolver: &dyn Resolver,
    relations: Option<&RelationLinks>,
    place: &dyn Fn(&Target) -> Option<String>,
) -> Result<Vec<BlockEdit>, RetargetError> {
    let mut edits = edit_spans(page, source, &|_| true, &mut |site: &Site| {
        let lookup = Lookup::of(site.kind);
        let key = (lookup, site.target.to_owned());
        let named = before.named.get(&key)?;
        if !before.pinned.contains(&key)
            && resolve(lookup, site.target, resolver).as_ref() == Some(named)
        {
            return None;
        }
        Some(render(site, lookup, named, &place(named)?, dir))
    })?;
    if let Some(relations) = relations {
        edits.extend(relink_relations(page, source, before, relations));
    }
    Ok(edits)
}

/// The edits for the relation links of the frontmatter of `page` that no longer resolve to the page they
/// named: each becomes the link `relations.link` writes for that page, with its alias as it was. A relation
/// target is the whole text (a title may hold `#`), as `relation.rs` reads it. A link that still resolves
/// to the same page is not touched, and nothing of the body is.
pub fn relink_relations(
    page: &Page,
    source: &[u8],
    before: &Before,
    relations: &RelationLinks,
) -> Vec<BlockEdit> {
    edit_relations(page, source, relations.properties, &mut |property, site| {
        let named = before
            .relations
            .get(&(property.to_owned(), site.target.to_owned()))?;
        if (relations.resolve)(property, site.target).as_ref() == Some(named) {
            return None;
        }
        (relations.link)(property, named)
    })
}

/// `bytes` with `edits` applied: each replaces the span it names.
pub fn apply_edits(bytes: &[u8], mut edits: Vec<BlockEdit>) -> Vec<u8> {
    edits.sort_by_key(|edit| std::cmp::Reverse(edit.span.start));
    let mut result = bytes.to_vec();
    for edit in edits {
        result.splice(edit.span, edit.replacement);
    }
    result
}

/// `.md` or `.canvas` at the end of `path`, in the case it was written.
fn page_extension(path: &str) -> Option<&str> {
    [".md", ".canvas"].into_iter().find_map(|ext| {
        let at = path.len().checked_sub(ext.len())?;
        path.get(at..).filter(|tail| tail.eq_ignore_ascii_case(ext))
    })
}

/// The new text of the target `site` writes, naming `target` at `to`, in the author's form: a
/// path relative to the page's folder stays relative, a path from the vault root stays rooted, a
/// bare name or title that cannot stay bare becomes a path from the root.
fn render(site: &Site, lookup: Lookup, target: &Target, to: &str, dir: &str) -> String {
    let (path, suffix) = site.target.split_at(target_end(site.target));
    let is_page = matches!(target, Target::Page(_));
    // A page is written without its extension in a wiki link and with it in a Markdown link.
    let bare = if is_page {
        page_extension(to).map_or(to, |ext| &to[..to.len() - ext.len()])
    } else {
        to
    };
    let extension = if is_page {
        page_extension(path).or(match lookup {
            Lookup::Wiki => None,
            Lookup::Path => Some(".md"),
        })
    } else {
        None
    };
    let with_extension = |name: &str| format!("{name}{}", extension.unwrap_or(""));
    let written = match lookup {
        Lookup::Wiki => {
            if path.starts_with('.') {
                let relative = relative_path(dir, bare);
                with_extension(&if relative.starts_with("..") {
                    relative
                } else {
                    format!("./{relative}")
                })
            } else {
                with_extension(bare)
            }
        }
        Lookup::Path => {
            let text = if path.starts_with('/') {
                format!("/{}", with_extension(bare))
            } else {
                relative_path(dir, &with_extension(bare))
            };
            markdown_title(&text, site.angle, site.target.contains('%'))
        }
    };
    // `[[Notes]]` shows "Notes": a path whose last part differs keeps that text as an alias.
    let label = path.rsplit('/').next().unwrap_or(path);
    let alias = if site.kind == SiteKind::Wiki
        && !site.aliased
        && written.rsplit('/').next() != Some(label)
    {
        format!("|{label}")
    } else {
        String::new()
    };
    format!("{written}{suffix}{alias}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::{LIMITS, parse_page};
    use crate::markdown::FileRef;
    use std::collections::HashMap;

    /// A vault as its links see it: lowercase page path without extension to id, name to id,
    /// attachment path to itself. `dir` is the folder of the page that is parsed.
    #[derive(Default)]
    struct Vault {
        pages: HashMap<&'static str, &'static str>,
        names: HashMap<&'static str, &'static str>,
        files: Vec<&'static str>,
        dir: &'static str,
    }

    impl Resolver for Vault {
        fn resolve_page(&self, target: &str) -> Option<String> {
            let target = target.strip_suffix(".md").unwrap_or(target);
            self.pages
                .get(target)
                .or_else(|| self.names.get(target))
                .map(|id| (*id).to_owned())
        }
        fn resolve_link(&self, href: &str) -> Option<String> {
            let path = crate::vault_paths::resolve_relative(self.dir, &href.replace("%20", " "))?;
            let path = path.strip_suffix(".md")?;
            self.pages.get(path).map(|id| (*id).to_owned())
        }
        fn resolve_file(&self, href: &str) -> Option<FileRef> {
            let path = crate::vault_paths::resolve_relative(self.dir, href)?;
            let hit = self.files.iter().find(|file| **file == path)?;
            Some(FileRef {
                file_id: (*hit).to_owned(),
                name: hit.rsplit('/').next()?.to_owned(),
                image: true,
            })
        }
    }

    fn moved(
        source: &str,
        before: &Vault,
        after: &Vault,
        place: &dyn Fn(&Target) -> Option<String>,
    ) -> String {
        let bytes = source.as_bytes();
        let old = capture(&parse_page(bytes, before, LIMITS), bytes, before, None).unwrap();
        let page = parse_page(bytes, after, LIMITS);
        let edits = relink(&page, bytes, after.dir, &old, after, None, place).unwrap();
        String::from_utf8(apply_edits(bytes, edits)).unwrap()
    }

    #[test]
    fn a_page_that_moves_to_another_folder_rewrites_the_links_it_wrote_as_paths() {
        // `Notes.md` and `Other.md` sit in `A/`; the page that links to them moves from `A/` to `B/`.
        let before = Vault {
            pages: [("A/Notes", "notes"), ("A/Other", "other")].into(),
            files: vec!["attachments/x.png"],
            dir: "A",
            ..Vault::default()
        };
        let after = Vault {
            dir: "B",
            ..Vault {
                pages: before.pages.clone(),
                files: before.files.clone(),
                ..Vault::default()
            }
        };
        let source = "[sibling](Notes.md#top) [up](../A/Other.md) [wiki](x) ![img](../attachments/x.png) [[A/Other|alias]] [[./Notes]]\n";
        let place = |target: &Target| match target {
            Target::Page(id) => Some(format!(
                "A/{}.md",
                if id == "notes" { "Notes" } else { "Other" }
            )),
            Target::File(path) => Some(path.clone()),
        };
        // Before the change `[[A/Other]]` and `./Notes` resolved by path and by the page's folder;
        // here the lookups only know the Markdown forms, so the wiki forms stay.
        assert_eq!(
            moved(source, &before, &after, &place),
            "[sibling](../A/Notes.md#top) [up](../A/Other.md) [wiki](x) ![img](../attachments/x.png) [[A/Other|alias]] [[./Notes]]\n"
        );
    }

    #[test]
    fn a_wiki_link_that_resolves_to_another_page_becomes_a_path_and_one_that_still_resolves_stays()
    {
        let before = Vault {
            names: [("Notes", "one"), ("Stay", "two")].into(),
            ..Vault::default()
        };
        let after = Vault {
            names: [("Notes", "other"), ("Stay", "two")].into(),
            pages: [("B/Notes 2", "one")].into(),
            ..Vault::default()
        };
        let place = |target: &Target| match target {
            Target::Page(id) if id == "one" => Some("B/Notes 2.md".to_owned()),
            _ => None,
        };
        assert_eq!(
            moved(
                "see [[Notes#h|label]] and [[Stay]] and [[Notes]]\n",
                &before,
                &after,
                &place
            ),
            // The label an unaliased link showed (the last part of what it named) is kept as an alias.
            "see [[B/Notes 2#h|label]] and [[Stay]] and [[B/Notes 2|Notes]]\n"
        );
    }

    #[test]
    fn code_and_links_to_nothing_are_left_alone() {
        let before = Vault {
            pages: [("A/Notes", "notes")].into(),
            dir: "A",
            ..Vault::default()
        };
        let after = Vault {
            dir: "B",
            ..Vault::default()
        };
        let place = |_: &Target| Some("B/Notes.md".to_owned());
        let source = "`[x](Notes.md)` [gone](Missing.md)\n\n```\n[x](Notes.md)\n```\n";
        assert_eq!(moved(source, &before, &after, &place), source);
    }

    #[test]
    fn a_rooted_link_and_an_angle_link_keep_their_form() {
        let before = Vault {
            pages: [("A/My Notes", "notes")].into(),
            dir: "",
            ..Vault::default()
        };
        let after = Vault {
            pages: [("B/My Notes", "notes")].into(),
            dir: "",
            ..Vault::default()
        };
        let place = |_: &Target| Some("B/My Notes.md".to_owned());
        assert_eq!(
            moved(
                "[a](</A/My Notes.md>) [b](A/My%20Notes.md#x)\n",
                &before,
                &after,
                &place
            ),
            "[a](</B/My Notes.md>) [b](B/My%20Notes.md#x)\n"
        );
    }
}

#[cfg(test)]
mod relation_tests {
    use super::*;
    use crate::envelope::{LIMITS, parse_page};
    use crate::markdown::NoResolver;
    use std::collections::HashMap;

    /// Relation links as a vault sees them: text to page id, by property name.
    struct Links {
        by_property: HashMap<(&'static str, &'static str), &'static str>,
        /// What the link builder writes for a page.
        written: HashMap<&'static str, &'static str>,
    }

    impl Links {
        fn new(
            pairs: &[(&'static str, &'static str, &'static str)],
            written: &[(&'static str, &'static str)],
        ) -> Links {
            Links {
                by_property: pairs
                    .iter()
                    .map(|(property, text, id)| ((*property, *text), *id))
                    .collect(),
                written: written.iter().copied().collect(),
            }
        }
    }

    fn relinked(source: &str, properties: &[&str], before: &Links, after: &Links) -> String {
        let bytes = source.as_bytes();
        let names: Vec<String> = properties.iter().map(|name| (*name).to_owned()).collect();
        let page = parse_page(bytes, &NoResolver, LIMITS);
        let resolve_before = |property: &str, text: &str| {
            before
                .by_property
                .get(&(property, text))
                .map(|id| (*id).to_owned())
        };
        let captured = capture(
            &page,
            bytes,
            &NoResolver,
            Some(&RelationLinks {
                properties: &names,
                resolve: &resolve_before,
                link: &|_, _| None,
            }),
        )
        .unwrap();
        let resolve_after = |property: &str, text: &str| {
            after
                .by_property
                .get(&(property, text))
                .map(|id| (*id).to_owned())
        };
        let link = |_: &str, id: &PageId| {
            after
                .written
                .get(id.as_str())
                .map(|text| (*text).to_owned())
        };
        let relations = RelationLinks {
            properties: &names,
            resolve: &resolve_after,
            link: &link,
        };
        let edits = relink(
            &page,
            bytes,
            "",
            &captured,
            &NoResolver,
            Some(&relations),
            &|_| None,
        )
        .unwrap();
        String::from_utf8(apply_edits(bytes, edits)).unwrap()
    }

    #[test]
    fn a_relation_link_that_stops_resolving_is_rewritten_and_every_other_byte_stays() {
        let source = "---\n# kept comment\nid: \"r1\"\nName:   Plain   # trailing\nRelated:\n  - \"[[Old Row]]\"   # why\n  - '[[Stay]]'\n  - \"[[Old Row#h|label]]\"\nOther: \"[[Old Row]]\"\n---\nBody [[Old Row]]\n";
        let before = Links::new(
            &[
                ("Related", "Old Row", "a"),
                ("Related", "Stay", "b"),
                ("Related", "Old Row#h", "a"),
            ],
            &[],
        );
        let after = Links::new(&[("Related", "Stay", "b")], &[("a", "New Row")]);
        assert_eq!(
            relinked(source, &["Related"], &before, &after),
            "---\n# kept comment\nid: \"r1\"\nName:   Plain   # trailing\nRelated:\n  - \"[[New Row]]\"   # why\n  - '[[Stay]]'\n  - \"[[New Row|label]]\"\nOther: \"[[Old Row]]\"\n---\nBody [[Old Row]]\n"
        );
    }

    #[test]
    fn a_link_that_resolves_to_another_page_is_rewritten_and_one_that_still_resolves_stays() {
        let source = "---\nRel: [\"[[Same]]\", \"[[Moved]]\"]\n---\n";
        let before = Links::new(&[("Rel", "Same", "a"), ("Rel", "Moved", "b")], &[]);
        // `Moved` now means another page: the builder writes the path for the page it meant
        let after = Links::new(
            &[("Rel", "Same", "a"), ("Rel", "Moved", "c")],
            &[("b", "DB/Moved")],
        );
        assert_eq!(
            relinked(source, &["Rel"], &before, &after),
            "---\nRel: [\"[[Same]]\", \"[[DB/Moved]]\"]\n---\n"
        );
    }

    #[test]
    fn the_property_name_is_matched_ignoring_case_and_text_is_escaped_for_its_quote() {
        let source = "---\nrelated:\n  - \"[[A]]\"\n  - '[[B]]'\n---\n";
        let before = Links::new(&[("Related", "A", "a"), ("Related", "B", "b")], &[]);
        let after = Links::new(&[], &[("a", "say \"hi\" \\ x"), ("b", "it's")]);
        assert_eq!(
            relinked(source, &["Related"], &before, &after),
            "---\nrelated:\n  - \"[[say \\\"hi\\\" \\\\ x]]\"\n  - '[[it''s]]'\n---\n"
        );
    }

    #[test]
    fn comments_unquoted_text_and_other_properties_hold_no_site() {
        let source = "---\nRelated:\n  # \"[[Old]]\"\n  - Pete's [[Old]]\n  - \"[[Old]]\" # \"[[Old]]\"\nCrlf: x\n---\n";
        let before = Links::new(&[("Related", "Old", "a")], &[]);
        let after = Links::new(&[], &[("a", "New")]);
        assert_eq!(
            relinked(source, &["Related"], &before, &after),
            "---\nRelated:\n  # \"[[Old]]\"\n  - Pete's [[Old]]\n  - \"[[New]]\" # \"[[Old]]\"\nCrlf: x\n---\n"
        );
    }

    #[test]
    fn a_crlf_frontmatter_and_a_byte_order_mark_keep_their_bytes() {
        let source = "\u{feff}---\r\nRelated:\r\n  - \"[[Old]]\"\r\nTitle: t\r\n---\r\nbody\r\n";
        let before = Links::new(&[("Related", "Old", "a")], &[]);
        let after = Links::new(&[], &[("a", "New")]);
        assert_eq!(
            relinked(source, &["Related"], &before, &after),
            "\u{feff}---\r\nRelated:\r\n  - \"[[New]]\"\r\nTitle: t\r\n---\r\nbody\r\n"
        );
    }

    #[test]
    fn a_comma_separated_string_holds_several_links() {
        let source = "---\nRelated: \"[[A]], [[B]]\"\n---\n";
        let before = Links::new(&[("Related", "A", "a"), ("Related", "B", "b")], &[]);
        let after = Links::new(&[("Related", "B", "b")], &[("a", "Folder/A")]);
        assert_eq!(
            relinked(source, &["Related"], &before, &after),
            "---\nRelated: \"[[Folder/A]], [[B]]\"\n---\n"
        );
    }

    #[test]
    fn remapped_points_relation_links_at_the_copies() {
        let source = "---\nRelated:\n  - \"[[B]]\"\n---\n";
        let bytes = source.as_bytes();
        let names = vec!["Related".to_owned()];
        let page = parse_page(bytes, &NoResolver, LIMITS);
        let resolve = |_: &str, text: &str| (text == "B").then(|| "b".to_owned());
        let captured = capture(
            &page,
            bytes,
            &NoResolver,
            Some(&RelationLinks {
                properties: &names,
                resolve: &resolve,
                link: &|_, _| None,
            }),
        )
        .unwrap();
        let copies: BTreeMap<PageId, PageId> = [("b".to_owned(), "b2".to_owned())].into();
        let copy = captured.remapped(&copies);
        assert_eq!(copy.pages().collect::<Vec<_>>(), vec!["b2"]);
        let link = |_: &str, id: &PageId| Some(format!("Copy/{id}"));
        let relations = RelationLinks {
            properties: &names,
            resolve: &resolve,
            link: &link,
        };
        let edits = relink_relations(&page, bytes, &copy, &relations);
        assert_eq!(
            String::from_utf8(apply_edits(bytes, edits)).unwrap(),
            "---\nRelated:\n  - \"[[Copy/b2]]\"\n---\n"
        );
    }
}
