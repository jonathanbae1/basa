//! Page lookup, reads, writes, search, tags and graph.

use super::Door;
use super::args::{
    arg_bool, arg_int, arg_list, arg_str, check_input_size, check_markdown, conflict_of,
    is_block_id, local_date, now_ms, parse_ops, parse_page_ref, parse_resolves, random_id,
    valid_date,
};
use super::replies::{
    Extras, Failure, PageInfo, num, read_result, render_outcome, to_json, vault_failure,
    write_failure,
};
use super::rows::{computed_values, convert_properties, row_values};
use super::table::{
    GRAPH_DEPTH_DEFAULT, GRAPH_HIERARCHY_DEFAULT, GRAPH_ORPHANS_DEFAULT, GRAPH_TAGS_DEFAULT,
    OFFSET_DEFAULT, PAGE_LIMIT_DEFAULT, SEARCH_LIMIT_DEFAULT,
};
use basa_core::daily::Date;
use basa_core::doc::doc_to_plain_text;
use basa_core::envelope::{self, LIMITS, Page, SpanKind};
use basa_core::favorites::favorites;
use basa_core::formula::Formulas;
use basa_core::frontmatter::{normalize_tag, read_tags};
use basa_core::graph::{GraphOptions, build_graph};
use basa_core::markdown::NoResolver;
use basa_core::model::{DatabaseDef, DocNode, MAX_TITLE_LENGTH, PageKind, PageMeta};
use basa_core::ops::{BlockOp, Change, Outcome, RejectCode, WriterClass};
use basa_core::page_file::{read_page_text, take_properties};
use basa_core::{
    address, commands, database, meetings, order_key, rich_blocks, search, tags, tree, vault_paths,
};
use basa_vault::personal;
use basa_vault::session::{PageRead, PageRef};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// A page a write acts on.
pub(super) struct Target {
    pub(super) info: PageInfo,
    /// The path the `WriteRequest` carries; for a folder-only page, where its file would be.
    pub(super) path: String,
    pub(super) folder_only: bool,
}

impl Door {
    // ----- lookups -----

    /// The index entry a reference names; a trashed page names none (section 3.1).
    pub(super) fn lookup(&self, text: &str, argument: &str) -> Result<&PageMeta, Failure> {
        let reference = parse_page_ref(text, argument)?;
        let not_found = || {
            Failure::new(
                RejectCode::NotFound,
                "page",
                format!("no page named {text}"),
            )
            .with("argument", argument)
            .with("value", text)
        };
        let id = self.vault.resolve(&reference).ok_or_else(not_found)?;
        let meta = self
            .vault
            .index()
            .state
            .pages
            .get(&id)
            .ok_or_else(not_found)?;
        if meta.trashed_at.is_some() || vault_paths::is_in_trash(&meta.path) {
            return Err(not_found());
        }
        Ok(meta)
    }

    pub(super) fn is_folder_only(&self, id: &str) -> bool {
        self.vault.index().folder_only.contains(id)
    }

    fn page_info(&self, meta: &PageMeta) -> PageInfo {
        PageInfo {
            id: meta.id.clone(),
            id_persisted: meta.id_stored && !self.is_folder_only(&meta.id),
            title: meta.display_title().to_string(),
        }
    }

    pub(super) fn write_target(&self, text: &str, argument: &str) -> Result<Target, Failure> {
        let meta = self.lookup(text, argument)?;
        let folder_only = self.is_folder_only(&meta.id);
        let path = if folder_only {
            let folder = self
                .vault
                .index()
                .layout
                .get(&meta.id)
                .map_or(meta.path.clone(), |p| p.folder.clone());
            format!("{folder}.md")
        } else {
            meta.path.clone()
        };
        Ok(Target {
            info: self.page_info(meta),
            path,
            folder_only,
        })
    }

    /// The page fields of section 3.1.
    pub(super) fn page_fields(&self, meta: &PageMeta) -> Map<String, Value> {
        let folder_only = self.is_folder_only(&meta.id);
        let mut f = Map::new();
        f.insert("id".into(), json!(meta.id));
        f.insert("id_persisted".into(), json!(meta.id_stored && !folder_only));
        f.insert(
            "path".into(),
            if folder_only {
                Value::Null
            } else {
                json!(meta.path)
            },
        );
        f.insert("title".into(), json!(meta.display_title()));
        f.insert("kind".into(), json!(kind_str(meta.kind)));
        f
    }

    // ----- reads -----

    pub(super) fn list_pages(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        let limit = arg_int(m, "limit").unwrap_or(PAGE_LIMIT_DEFAULT) as usize;
        let offset = arg_int(m, "offset").unwrap_or(OFFSET_DEFAULT) as usize;
        let state = &self.vault.index().state;
        let show = arg_str(m, "show").unwrap_or("children");
        let parent_id = match arg_str(m, "parent") {
            Some(_) if matches!(show, "trash" | "favorites") => {
                return Err(Failure::bad_argument(
                    "parent",
                    format!("parent goes with show children or meetings, not {show}"),
                ));
            }
            Some(p) => Some(self.lookup(p, "parent")?.id.clone()),
            None => None,
        };
        let listed = match show {
            "meetings" => self.meetings_newest_first(parent_id.as_deref()),
            "trash" => tree::trashed_pages(&state.pages),
            "favorites" => favorites(&state.pages),
            _ => tree::children_of(&state.pages, parent_id.as_deref(), false),
        };
        let total = listed.len();
        let pages: Vec<Value> = listed
            .into_iter()
            .skip(offset)
            .take(limit)
            .map(|meta| {
                let mut entry = self.page_fields(meta);
                if meta.extra.get("basaFolder") == Some(&Value::Bool(true)) {
                    entry.insert("folder".into(), json!(true));
                }
                if meta.favorite {
                    entry.insert("favorite".into(), json!(true));
                }
                match show {
                    "trash" => {
                        entry.insert(
                            "trashed_at".into(),
                            meta.trashed_at.map_or(Value::Null, num),
                        );
                    }
                    "meetings" => {
                        let outline = state
                            .docs
                            .get(&meta.id)
                            .map(meetings::outline)
                            .unwrap_or_default();
                        entry.insert("started".into(), json!(meeting_started(meta).1));
                        entry.insert("length".into(), json!(outline.length));
                        entry.insert("actions".into(), json!(outline.actions));
                        entry.insert("open_actions".into(), json!(outline.open_actions));
                    }
                    _ => {}
                }
                entry.insert("modified_at".into(), num(meta.updated_at));
                entry.insert(
                    "tags".into(),
                    json!(tags::tags_of(meta, state.docs.get(&meta.id))),
                );
                entry.insert(
                    "subpage_count".into(),
                    json!(tree::children_of(&state.pages, Some(&meta.id), false).len()),
                );
                entry.insert("daily_date".into(), json!(meta.daily_date));
                entry.insert(
                    "read_only".into(),
                    reason_json(
                        self.vault
                            .index()
                            .pages
                            .get(&meta.id)
                            .and_then(|p| p.read_only),
                    ),
                );
                Value::Object(entry)
            })
            .collect();
        Ok(json!({ "total": total, "pages": pages }))
    }

    /// Every meeting, or those under the page `parent`, the latest recording first.
    fn meetings_newest_first(&self, parent: Option<&str>) -> Vec<&PageMeta> {
        let state = &self.vault.index().state;
        let mut found: Vec<(i64, &PageMeta)> = meetings::meetings(state)
            .filter(|(page, _)| {
                parent.is_none_or(|parent| {
                    tree::ancestors_of(&state.pages, &page.id)
                        .iter()
                        .any(|above| above.id == parent)
                })
            })
            .map(|(page, _)| (meeting_started(page).0, page))
            .collect();
        found.sort_by(|(one, a), (two, b)| two.cmp(one).then_with(|| a.id.cmp(&b.id)));
        found.into_iter().map(|(_, page)| page).collect()
    }

    pub(super) fn cli_read_tree(&mut self, m: &Map<String, Value>) -> Value {
        let result = (|| -> Result<Value, Failure> {
            self.read_page(m)?;
            let text = arg_str(m, "page").unwrap_or_default();
            let reference = parse_page_ref(text, "page")?;
            let read = self
                .vault
                .read_page(&reference)
                .map_err(|e| vault_failure(&e, "page", text))?;
            if let Some(revision) = arg_str(m, "revision") {
                let bytes = self.stored_version(&read.id, revision, "revision")?;
                let page = envelope::parse_page(&bytes, &NoResolver, LIMITS);
                Ok(json!({ "revision": revision, "doc": page.doc }))
            } else {
                Ok(json!({ "revision": read.revision, "doc": read.page.doc }))
            }
        })();
        read_result(result)
    }

    pub(super) fn read_page(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        let text = arg_str(m, "page").unwrap_or_default();
        let reference = parse_page_ref(text, "page")?;
        if let PageRef::Path(path) = &reference
            && vault_paths::is_hidden_path(path)
            && !vault_paths::is_conflict_copy(path)
        {
            return Err(Failure::new(
                RejectCode::NotFound,
                "page",
                format!("no page named {text}"),
            )
            .with("argument", "page")
            .with("value", text));
        }
        let read = self
            .vault
            .read_page(&reference)
            .map_err(|e| vault_failure(&e, "page", text))?;
        let blocks = arg_str(m, "format") == Some("blocks");
        if arg_bool(m, "compact") == Some(true)
            && !blocks
            && !m.contains_key("revision")
            && read.read_only.is_none()
            && read.conflict_copies.is_empty()
            && self.editable_markdown(&read.id, &read.path)
        {
            return Ok(json!({
                "content": body_text(&read.bytes, &read.page),
                "revision": read.revision,
            }));
        }
        let historical = match arg_str(m, "revision") {
            None => None,
            Some(revision) => {
                let bytes = self.stored_version(&read.id, revision, "revision")?;
                let parsed = envelope::parse_page(&bytes, &NoResolver, LIMITS);
                Some((revision.to_string(), bytes, parsed))
            }
        };
        Ok(self.render_read(&read, historical.as_ref(), blocks, None))
    }

    fn editable_markdown(&self, id: &str, path: &str) -> bool {
        let index = self.vault.index();
        vault_paths::is_page_file(path)
            && !vault_paths::is_in_trash(path)
            && index.state.pages.get(id).is_some_and(|meta| {
                meta.path == path
                    && meta.trashed_at.is_none()
                    && !meta.encrypted
                    && meta.kind != PageKind::Canvas
            })
            && index
                .pages
                .get(id)
                .is_some_and(|page| page.read_only.is_none())
    }

    /// The `read_page` reply for `read`, or for the stored version `historical` of the same page.
    fn render_read(
        &self,
        read: &PageRead,
        historical: Option<&(String, Vec<u8>, Page)>,
        blocks: bool,
        created: Option<bool>,
    ) -> Value {
        let state = &self.vault.index().state;
        let copy_of = conflict_of(&read.path);
        let meta = if copy_of.is_some() {
            None
        } else {
            state.pages.get(&read.id)
        };
        let (revision, bytes, page, current): (&str, &[u8], &Page, bool) = match historical {
            Some((rev, bytes, page)) => (rev, bytes, page, *rev == read.revision),
            None => (&read.revision, &read.bytes, &read.page, true),
        };
        let mut stored = historical.map(|(_, bytes, _)| {
            let (text, _, _) = envelope::decode(bytes);
            let frontmatter = read_page_text(&text);
            let file_base = vault_paths::strip_extension(vault_paths::basename(&read.path));
            let mut row = meta
                .cloned()
                .unwrap_or_else(|| PageMeta::new(read.id.clone(), None, read.path.clone()));
            row.properties.clear();
            frontmatter.apply_to(&mut row, file_base);
            row
        });
        let mut r = if let Some(meta) = meta {
            self.page_fields(meta)
        } else {
            let mut f = Map::new();
            f.insert("id".into(), json!(read.id));
            f.insert("id_persisted".into(), json!(false));
            f.insert("path".into(), json!(read.path));
            f.insert("title".into(), json!(read.title));
            f.insert("kind".into(), json!("page"));
            f
        };
        if let Some(created) = created {
            r.insert("created".into(), json!(created));
        }
        r.insert("revision".into(), json!(revision));
        if historical.is_none() {
            r.insert("class".into(), json!(self.read_class(read)));
        }
        r.insert("current".into(), json!(current));
        if let Some(original) = copy_of {
            r.insert("conflict_of".into(), json!(original));
        }
        r.insert("read_only".into(), reason_json(page.read_only));
        let parent = meta
            .and_then(|m| m.parent_id.as_ref())
            .and_then(|id| state.pages.get(id))
            .map_or(Value::Null, |p| {
                let mut f = self.page_fields(p);
                f.insert("kind".into(), json!(kind_str(p.kind)));
                Value::Object(f)
            });
        r.insert("parent".into(), parent);
        let properties = meta
            .and_then(|m| database::find_database_of(state, m).map(|d| (d, m)))
            .and_then(|(d, m)| {
                d.database.as_ref().map(|def| {
                    // a local day that cannot be read leaves today() and now() as errors in the cells
                    let today = local_date().unwrap_or_default();
                    let fx = Formulas::in_workspace(state, &d.id, def, &today);
                    let mut values = if let Some(row) = stored.as_mut() {
                        let mut historical_def = def.clone();
                        let mut new_id = || random_id(16).unwrap_or_default();
                        take_properties(
                            &mut historical_def,
                            &mut row.extra,
                            &mut row.properties,
                            &mut new_id,
                        );
                        row_values(&historical_def, row)
                    } else {
                        row_values(def, m)
                    };
                    computed_values(def, m, &fx, &mut values);
                    values
                })
            })
            .unwrap_or_default();
        let tags = stored.as_ref().map_or_else(
            || meta.map_or_else(Vec::new, |m| tags::tags_of(m, state.docs.get(&m.id))),
            |m| tags::tags_of(m, page.doc.as_ref()),
        );
        r.insert("tags".into(), json!(tags));
        r.insert("properties".into(), Value::Object(properties));
        r.insert(
            "extra".into(),
            Value::Object(stored.as_ref().map_or_else(
                || meta.map(|m| m.extra.clone()).unwrap_or_default(),
                |m| m.extra.clone(),
            )),
        );
        r.insert(
            "daily_date".into(),
            json!(meta.and_then(|m| m.daily_date.clone())),
        );
        r.insert("conflict_copies".into(), json!(read.conflict_copies));
        if blocks {
            r.insert("blocks".into(), blocks_json(bytes, page));
        } else {
            r.insert("content".into(), json!(body_text(bytes, page)));
        }
        Value::Object(r)
    }

    /// `coordinated` or `direct` (section 3.2): what this process observed about the revision it
    /// just read. `None` when it observed nothing; the reply then omits `class`.
    /// `class` of a read (`spec/AGENT-API.md` 3.2): `unknown` when this process observed nothing.
    fn read_class(&self, read: &PageRead) -> &'static str {
        match self.vault.class_of(&read.path, &read.revision) {
            Some(WriterClass::Coordinated) => "coordinated",
            Some(WriterClass::Direct) => "direct",
            None => "unknown",
        }
    }

    pub(super) fn search_pages(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        let query = arg_str(m, "query").unwrap_or_default();
        let limit = arg_int(m, "limit").unwrap_or(SEARCH_LIMIT_DEFAULT) as usize;
        let state = &self.vault.index().state;
        let tag = arg_str(m, "tag")
            .map(|text| {
                normalize_tag(text)
                    .ok_or_else(|| Failure::bad_argument("tag", format!("{text:?} is not a tag")))
            })
            .transpose()?;
        let parent = arg_str(m, "parent")
            .map(|text| self.lookup(text, "parent"))
            .transpose()?;
        let database = arg_str(m, "database")
            .map(|text| {
                let page = self.lookup(text, "database")?;
                if page.kind == PageKind::Database && page.database.is_some() {
                    Ok(page)
                } else {
                    Err(
                        Failure::invalid("not_a_database", format!("{text} is not a database"))
                            .with("argument", "database")
                            .with("value", text),
                    )
                }
            })
            .transpose()?;
        let after = search_date(m, "modified_after")?.map(|days| utc_midnight(days + 1));
        let before = search_date(m, "modified_before")?.map(utc_midnight);
        let terms = search::parse_query(query).terms;
        let meetings_only = arg_bool(m, "meetings").unwrap_or(false);
        let filtered = meetings_only
            || tag.is_some()
            || parent.is_some()
            || database.is_some()
            || after.is_some()
            || before.is_some();
        // Core applies its limit before returning hits. Keep its ranking, but don't discard
        // candidates until the door's metadata filters have run.
        let core_limit = if filtered { usize::MAX } else { limit };
        let results: Vec<Value> = search::search_workspace(state, query, core_limit, 3, now_ms())
            .into_iter()
            .filter(|hit| {
                let page = hit.page;
                after.is_none_or(|start| page.updated_at >= start)
                    && (!meetings_only
                        || page.kind == PageKind::Page
                            && state.docs.get(&page.id).is_some_and(meetings::is_meeting))
                    && before.is_none_or(|end| page.updated_at < end)
                    && database.is_none_or(|db| {
                        database::find_database_of(state, page)
                            .is_some_and(|owner| owner.id == db.id)
                    })
                    && parent.is_none_or(|root| {
                        root.id == page.id
                            || tree::ancestors_of(&state.pages, &page.id)
                                .iter()
                                .any(|p| p.id == root.id)
                    })
                    && tag.as_deref().is_none_or(|tag| {
                        tags::tags_of(page, state.docs.get(&page.id))
                            .iter()
                            .any(|candidate| tags::tag_matches(candidate, tag))
                    })
            })
            .take(limit)
            .map(|hit| {
                let path = if self.is_folder_only(&hit.page.id) {
                    Value::Null
                } else {
                    json!(hit.page.path)
                };
                json!({
                    "id": hit.page.id,
                    "path": path,
                    "title": hit.page.display_title(),
                    "modified_at": num(hit.page.updated_at),
                    "score": num(hit.score),
                    "title_match": hit.title_match,
                    "snippets": hit.snippets.iter().map(|s| json!({
                        "before": s.before, "match": s.r#match, "after": s.after,
                    })).collect::<Vec<_>>(),
                    "best_block": state.docs.get(&hit.page.id)
                        .and_then(|doc| best_block(doc, &hit, &terms)),
                })
            })
            .collect();
        Ok(json!({ "results": results }))
    }

    pub(super) fn list_tags(&self) -> Value {
        let tags: Vec<Value> = tags::collect_tags(&self.vault.index().state)
            .into_iter()
            .map(|t| json!({ "tag": t.tag, "count": t.pages.len() }))
            .collect();
        json!({ "tags": tags })
    }

    pub(super) fn get_graph(&self, m: &Map<String, Value>) -> Result<Value, Failure> {
        let focus = match arg_str(m, "focus") {
            Some(f) => Some(self.lookup(f, "focus")?.id.clone()),
            None => None,
        };
        let options = GraphOptions {
            orphans: arg_bool(m, "orphans").unwrap_or(GRAPH_ORPHANS_DEFAULT),
            tags: arg_bool(m, "tags").unwrap_or(GRAPH_TAGS_DEFAULT),
            hierarchy: arg_bool(m, "hierarchy").unwrap_or(GRAPH_HIERARCHY_DEFAULT),
            focus,
            depth: arg_int(m, "depth").unwrap_or(GRAPH_DEPTH_DEFAULT) as usize,
        };
        let graph = build_graph(&self.vault.index().state, &options);
        Ok(json!({
            "nodes": graph.nodes.iter().map(|n| json!({
                "id": n.id, "label": n.label, "kind": to_json(&n.kind),
                "page_id": n.page_id, "degree": n.degree, "group": n.group,
            })).collect::<Vec<_>>(),
            "links": graph.links.iter().map(|l| json!({
                "source": l.source, "target": l.target, "kind": to_json(&l.kind),
            })).collect::<Vec<_>>(),
        }))
    }

    pub(super) fn todays_note(&mut self, m: &Map<String, Value>) -> Result<Value, Failure> {
        let date = match arg_str(m, "date") {
            Some(d) if valid_date(d) => d.to_string(),
            Some(d) => {
                return Err(Failure::invalid(
                    "bad_date",
                    format!("{d} is not a real date of the form YYYY-MM-DD"),
                )
                .with("argument", "date")
                .with("value", d));
            }
            None => local_date()?,
        };
        let writer = self.writer.clone();
        let note = self
            .vault
            .today(&date, &writer)
            .map_err(|e| vault_failure(&e, "date", &date))?;
        let read = self
            .vault
            .read_page(&PageRef::Path(note.path.clone()))
            .map_err(|e| vault_failure(&e, "page", &note.path))?;
        Ok(self.render_read(&read, None, false, Some(note.created)))
    }

    // ----- writes -----

    pub(super) fn create_page(&mut self, m: &Map<String, Value>) -> Value {
        self.create_page_in(m, None)
    }

    /// `create_page`; with `row_of` (the schema of the database it creates a row in) the reply also carries the
    /// row's `properties`, as `update_row`'s does.
    pub(super) fn create_page_in(
        &mut self,
        m: &Map<String, Value>,
        row_of: Option<&basa_core::model::DatabaseDef>,
    ) -> Value {
        if arg_str(m, "kind") == Some("database")
            && let Err(failure) = self.require_schema()
        {
            return write_failure(&failure, "", None, None);
        }
        let title_raw = arg_str(m, "title").unwrap_or_default();
        let title = title_raw.trim();
        let stem = vault_paths::safe_file_name(title, 120);
        let guess = format!("{stem}.md");
        let fail = |f: Failure| write_failure(&f, &guess, None, None);
        if title.is_empty() || title.chars().count() > MAX_TITLE_LENGTH {
            return Failure::invalid(
                "bad_title",
                format!("title must be 1 to {MAX_TITLE_LENGTH} characters after trimming"),
            )
            .with("argument", "title")
            .read_reply();
        }
        let content = arg_str(m, "content").unwrap_or_default();
        let prepared = match self.prepare_create(m, content) {
            Ok(p) => p,
            Err(f) => return fail(f),
        };
        let mut tried = Vec::new();
        for n in 1..=1000usize {
            let name = if n == 1 {
                stem.clone()
            } else {
                format!("{stem} {n}")
            };
            let folder = vault_paths::join_path(&[&prepared.dir, &name]);
            let path = format!("{folder}.md");
            if prepared.used.contains(&path.to_lowercase())
                || prepared.used.contains(&folder.to_lowercase())
            {
                continue;
            }
            if (n == 1 || tried.is_empty())
                && let Err(f) = check_input_size(content, "content")
            {
                return write_failure(&f, &path, None, None);
            }
            tried.push(path.clone());
            let request = self.request(
                m,
                &path,
                None,
                Change::Replace {
                    bytes: if name == title {
                        prepared.bytes.clone()
                    } else {
                        // the file name cannot carry the title (a taken name got a number, or the title holds
                        // characters a file name drops): the `title:` key keeps it, so the page and a database row's
                        // title are what was asked, as the reply says (FORMAT: a `title:` key, else the file base)
                        let mut bytes =
                            format!("---\n{}", yaml_entry("title", &json!(title))).into_bytes();
                        bytes.extend_from_slice(&prepared.bytes["---\n".len()..]);
                        bytes
                    },
                },
                Vec::new(),
            );
            let out = self.vault.write(request);
            if out.outcome == Outcome::Rejected && out.code == Some(RejectCode::Exists) {
                continue;
            }
            let info = PageInfo {
                id: prepared.id.clone(),
                id_persisted: false,
                title: title.to_string(),
            };
            // `create_row`: the row's values after the write, as `update_row` replies
            let properties = row_of
                .filter(|_| matches!(out.outcome, Outcome::Applied | Outcome::Merged))
                .and_then(|db| self.row_values_after(db, &prepared.id));
            return render_outcome(
                &out,
                Some(&info),
                Extras {
                    results: true,
                    properties,
                    ..Extras::default()
                },
            );
        }
        let f = Failure::new(
            RejectCode::Exists,
            "file",
            format!("no free file name for {title:?} after 1000 attempts"),
        );
        fail(f)
    }

    /// Everything `create_page` decides before it names a file: the parent's folder, the bytes of
    /// the new file and the paths already taken.
    fn prepare_create(&self, m: &Map<String, Value>, content: &str) -> Result<Prepared, Failure> {
        check_input_size(content, "content")?;
        let index = self.vault.index();
        let state = &index.state;
        let parent = match arg_str(m, "parent") {
            Some(p) => Some(self.lookup(p, "parent")?),
            None => None,
        };
        let dir = match parent {
            Some(p) => index.layout.get(&p.id).map_or_else(
                || vault_paths::strip_extension(&p.path).to_string(),
                |pl| pl.folder.clone(),
            ),
            None => String::new(),
        };
        let mut tag_list = Vec::new();
        for tag in arg_list(m, "tags") {
            match normalize_tag(&tag) {
                Some(t) => {
                    if !tag_list.contains(&t) {
                        tag_list.push(t);
                    }
                }
                None => {
                    return Err(Failure::bad_argument(
                        "tags",
                        format!("{tag:?} is not a valid tag"),
                    ));
                }
            }
        }
        let mut entries: Vec<(String, Value)> = Vec::new();
        if let Some(Value::Object(props)) = m.get("properties") {
            let db = parent
                .filter(|p| p.kind == PageKind::Database)
                .and_then(|p| p.database.as_ref())
                .ok_or_else(|| {
                    Failure::invalid(
                        "not_a_database",
                        "properties are accepted only when parent is a database",
                    )
                    .with("argument", "properties")
                })?;
            for (key, value) in convert_properties(state, db, props, None)? {
                if !value.is_null() {
                    entries.push((key, value));
                }
            }
        }
        let mut id = random_id(16)?;
        while state.pages.contains_key(&id) {
            id = random_id(16)?;
        }
        if arg_str(m, "kind") == Some("database") {
            if parent.is_some_and(|p| p.kind == PageKind::Database) {
                return Err(Failure::invalid(
                    "database_row",
                    "a row of a database cannot itself be a database: create it under another page",
                )
                .with("argument", "kind"));
            }
            entries.push(("kind".into(), json!("database")));
            entries.push(("database".into(), empty_database(&id)?));
        }
        let mut front = String::new();
        if !tag_list.is_empty() {
            front.push_str(&yaml_entry("tags", &json!(tag_list)));
        }
        for (key, value) in &entries {
            front.push_str(&yaml_entry(key, value));
        }
        front.push_str(&format!("id: \"{id}\"\n"));
        let siblings = tree::children_of(&state.pages, parent.map(|p| p.id.as_str()), false);
        let greatest = siblings
            .iter()
            .filter_map(|p| p.order_key.as_deref())
            .max_by(|a, b| order_key::compare(a, b));
        let journal = parent.is_some_and(|p| p.kind == PageKind::Journal);
        if let (Some(greatest), false) = (greatest, journal)
            && let Some(key) = order_key::between(Some(greatest), None)
            && let Some(line) = order_key::yaml_order(&key)
        {
            front.push_str(&format!("{line}\n"));
        }
        let mut bytes = format!("---\n{front}---\n").into_bytes();
        bytes.extend_from_slice(content.as_bytes());
        if !content.is_empty() && !content.ends_with('\n') {
            bytes.push(b'\n');
        }
        let mut used: BTreeSet<String> = index
            .layout
            .values()
            .flat_map(|p| p.file.iter().chain(std::iter::once(&p.folder)))
            .map(|p| p.to_lowercase())
            .collect();
        used.extend(index.reserved.iter().map(|p| p.to_lowercase()));
        Ok(Prepared {
            dir,
            bytes,
            id,
            used,
        })
    }

    pub(super) fn edit_page(&mut self, m: &Map<String, Value>, append: bool) -> Value {
        let text = arg_str(m, "page").unwrap_or_default();
        let base = arg_str(m, "base_revision").map(str::to_string);
        let target = match self.write_target(text, "page") {
            Ok(t) => t,
            Err(f) => return write_failure(&f, text, base.as_deref(), None),
        };
        let fail =
            |f: Failure| write_failure(&f, &target.path, base.as_deref(), Some(&target.info));
        let change = match self.edit_change(m, append, &target, base.as_deref()) {
            Ok(c) => c,
            Err(f) => return fail(f),
        };
        let resolves = match parse_resolves(m) {
            Ok(r) => r,
            Err(f) => return fail(f),
        };
        let request = self.request(m, &target.path, base, change, resolves);
        let out = self.vault.write(request);
        render_outcome(
            &out,
            Some(&target.info),
            Extras {
                results: true,
                ..Extras::default()
            },
        )
    }

    /// Project the final reply only after the vault has committed it. Preserve all other
    /// fields, including any new safety information, by default.
    pub(super) fn compact_edit(&self, reply: &mut Value) {
        let Value::Object(fields) = reply else {
            return;
        };
        if arg_str(fields, "outcome") != Some("applied")
            || arg_str(fields, "revision").is_none()
            || arg_bool(fields, "noop").is_none()
            || !fields.iter().all(|(key, value)| match key.as_str() {
                "outcome" | "revision" | "noop" | "path" | "base" | "id" | "id_persisted"
                | "title" => true,
                "cleared" | "results" => value.as_array().is_some_and(Vec::is_empty),
                _ => false,
            })
        {
            return;
        }
        if let (Some(id), Some(path)) = (arg_str(fields, "id"), arg_str(fields, "path"))
            && self.editable_markdown(id, path)
            && self.no_conflict_copies(path)
        {
            fields.retain(|key, _| matches!(key.as_str(), "outcome" | "revision" | "noop"));
        }
    }

    /// The index omits conflict copies. Check just this directory, without reading and
    /// parsing the whole page again. If the directory cannot be checked, keep the full reply.
    fn no_conflict_copies(&self, path: &str) -> bool {
        let Ok(file) = basa_vault::paths::resolve_entry(self.vault.root(), path) else {
            return false;
        };
        let Some(dir) = file.parent() else {
            return false;
        };
        let name = vault_paths::basename(path);
        std::fs::read_dir(dir).is_ok_and(|mut entries| {
            entries.all(|entry| {
                entry.is_ok_and(|entry| {
                    entry.file_name().to_str().and_then(conflict_of).as_deref() != Some(name)
                })
            })
        })
    }

    fn edit_change(
        &self,
        m: &Map<String, Value>,
        append: bool,
        target: &Target,
        base: Option<&str>,
    ) -> Result<Change, Failure> {
        let content = arg_str(m, "content");
        if append {
            let content = content.unwrap_or_default();
            check_markdown(content, "content")?;
            return Ok(Change::BlockOps {
                ops: vec![BlockOp::Append {
                    target: None,
                    markdown: content.to_string(),
                }],
            });
        }
        match (m.get("ops"), content) {
            (Some(_), Some(_)) => Err(Failure::invalid(
                "content_and_ops",
                "give ops or content, not both",
            )),
            (None, None) => Err(Failure::bad_argument(
                "ops",
                "edit_page needs ops or content",
            )),
            (Some(ops), None) => Ok(Change::BlockOps {
                ops: parse_ops(ops)?,
            }),
            (None, Some(content)) => {
                check_input_size(content, "content")?;
                Ok(Change::Replace {
                    bytes: self.whole_body(target, base, content),
                })
            }
        }
    }

    /// The file `edit_page` with `content` asks for: the base's frontmatter, then `content` with the
    /// base's line endings (section 3.5).
    fn whole_body(&self, target: &Target, base: Option<&str>, content: &str) -> Vec<u8> {
        let mut bytes = if target.folder_only {
            format!("---\nid: \"{}\"\n---\n", target.info.id).into_bytes()
        } else {
            let source = base
                .and_then(|b| self.vault.read_revision(b))
                .or_else(|| {
                    self.vault
                        .read_page(&PageRef::Id(target.info.id.clone()))
                        .ok()
                        .map(|r| r.bytes)
                })
                .unwrap_or_default();
            let page = envelope::parse_page(&source, &NoResolver, LIMITS);
            let start = body_start(&page).min(source.len());
            let crlf = source
                .iter()
                .position(|b| *b == b'\n')
                .is_some_and(|i| i > 0 && source[i - 1] == b'\r');
            let mut prefix = source[..start].to_vec();
            prefix.extend_from_slice(with_line_ending(content, crlf).as_bytes());
            return prefix;
        };
        bytes.extend_from_slice(content.as_bytes());
        bytes
    }

    pub(super) fn trash_page(&mut self, m: &Map<String, Value>) -> Value {
        let text = arg_str(m, "page").unwrap_or_default();
        let base = arg_str(m, "base_revision").map(str::to_string);
        let target = match self.write_target(text, "page") {
            Ok(t) => t,
            Err(f) => return write_failure(&f, text, base.as_deref(), None),
        };
        if target.folder_only {
            let f = Failure::invalid(
                "folder_only_page",
                "a folder-only page has no file to trash; trash its subpages one at a time",
            );
            return write_failure(&f, &target.path, base.as_deref(), Some(&target.info));
        }
        let request = self.request(m, &target.path, base, Change::Trash, Vec::new());
        let out = self.vault.write(request);
        render_outcome(
            &out,
            Some(&target.info),
            Extras {
                trashed_from: Some(target.path.clone()),
                ..Extras::default()
            },
        )
    }

    /// `update_page_tags`: add, remove or set the page's frontmatter `tags:` (section 4.10a).
    pub(super) fn update_page_tags(&mut self, m: &Map<String, Value>) -> Value {
        let text = arg_str(m, "page").unwrap_or_default();
        let base = arg_str(m, "base_revision").map(str::to_string);
        let target = match self.write_target(text, "page") {
            Ok(t) => t,
            Err(f) => return write_failure(&f, text, base.as_deref(), None),
        };
        let fail =
            |f: Failure| write_failure(&f, &target.path, base.as_deref(), Some(&target.info));
        let set = match self.tags_patch(m, &target, base.as_deref().unwrap_or_default()) {
            Ok(set) => set,
            Err(f) => return fail(f),
        };
        let resolves = match parse_resolves(m) {
            Ok(r) => r,
            Err(f) => return fail(f),
        };
        let request = self.request(
            m,
            &target.path,
            base,
            Change::FrontmatterPatch { set },
            resolves,
        );
        let out = self.vault.write(request);
        let landed = matches!(out.outcome, Outcome::Applied | Outcome::Merged);
        let tags = if landed {
            self.vault
                .read_page(&PageRef::Id(target.info.id.clone()))
                .ok()
                .map(|r| json!(frontmatter_tags(r.page.frontmatter.as_ref())))
        } else {
            None
        };
        render_outcome(
            &out,
            Some(&target.info),
            Extras {
                tags,
                ..Extras::default()
            },
        )
    }

    /// The frontmatter patch of `update_page_tags`: the new `tags:` worked out from the tags of
    /// `base_revision` (the version the caller read), so that the three-way merge sees exactly what
    /// the caller changed. An empty patch is a change that is already in the file.
    fn tags_patch(
        &self,
        m: &Map<String, Value>,
        target: &Target,
        base: &str,
    ) -> Result<Map<String, Value>, Failure> {
        let mode = arg_str(m, "mode").unwrap_or_default();
        let mut wanted: Vec<String> = Vec::new();
        for tag in arg_list(m, "tags") {
            let Some(tag) = normalize_tag(&tag) else {
                return Err(Failure::bad_argument(
                    "tags",
                    format!("{tag:?} is not a valid tag"),
                ));
            };
            if !wanted.iter().any(|t| t.eq_ignore_ascii_case(&tag)) {
                wanted.push(tag);
            }
        }
        if mode != "set" && wanted.is_empty() {
            return Err(Failure::bad_argument(
                "tags",
                format!("mode {mode} needs at least one tag; only mode set may be given none"),
            ));
        }
        if target.folder_only {
            return Err(Failure::invalid(
                "folder_only_page",
                "this page is a folder with no file, so it has no frontmatter to tag",
            )
            .with("argument", "page"));
        }
        let bytes = self.stored_version(&target.info.id, base, "base_revision")?;
        let frontmatter = envelope::parse_page(&bytes, &NoResolver, LIMITS)
            .frontmatter
            .unwrap_or_default();
        let before = frontmatter_tags(Some(&frontmatter));
        let has = |tags: &[String], tag: &str| tags.iter().any(|t| t.eq_ignore_ascii_case(tag));
        let after: Vec<String> = match mode {
            "add" => before
                .iter()
                .cloned()
                .chain(wanted.iter().filter(|t| !has(&before, t)).cloned())
                .collect(),
            "remove" => before
                .iter()
                .filter(|t| !has(&wanted, t))
                .cloned()
                .collect(),
            _ => wanted,
        };
        let mut set = Map::new();
        if after != before {
            set.insert(
                "tags".into(),
                if after.is_empty() {
                    Value::Null
                } else {
                    json!(after)
                },
            );
            // `tag:` is read only while `tags:` is absent: it must not bring a removed tag back
            if frontmatter.contains_key("tag") {
                set.insert("tag".into(), Value::Null);
            }
        }
        Ok(set)
    }
}

/// The tags a page's frontmatter gives: `tags:`, or `tag:` while `tags:` is absent or null
/// (the rule of `page_file`).
fn frontmatter_tags(frontmatter: Option<&Map<String, Value>>) -> Vec<String> {
    let Some(frontmatter) = frontmatter else {
        return Vec::new();
    };
    match frontmatter.get("tags") {
        Some(tags) if !tags.is_null() => read_tags(tags),
        _ => read_tags(frontmatter.get("tag").unwrap_or(&Value::Null)),
    }
}

struct Prepared {
    dir: String,
    bytes: Vec<u8>,
    id: String,
    used: BTreeSet<String>,
}

/// `text` with every line ending replaced by the file's.
fn with_line_ending(text: &str, crlf: bool) -> String {
    let lf = text.replace("\r\n", "\n");
    if crlf { lf.replace('\n', "\r\n") } else { lf }
}

fn yaml_plain_ok(s: &str) -> bool {
    let first = s.chars().next();
    let lower = s.to_ascii_lowercase();
    !s.is_empty()
        && first.is_some_and(|c| c.is_ascii_alphanumeric())
        && !s.ends_with(' ')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '_' | '.' | '-' | '/'))
        && !matches!(
            lower.as_str(),
            "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "y" | "n"
        )
        && s.parse::<f64>().is_err()
}

fn yaml_string(s: &str) -> String {
    if yaml_plain_ok(s) {
        s.to_string()
    } else {
        Value::String(s.to_string()).to_string()
    }
}

/// `key: value` lines of one frontmatter entry (block sequence for arrays).
/// The schema of a new database, as the app makes one: no properties and one table view.
fn empty_database(id: &str) -> Result<Value, Failure> {
    let database: DatabaseDef = serde_json::from_value(json!({
        "properties": [],
        "views": [{ "id": random_id(16)?, "name": "Table", "type": "table" }],
    }))
    .map_err(|e| Failure::internal(format!("the empty database schema: {e}")))?;
    let page = PageMeta::new(id.to_owned(), None, String::new());
    Ok(commands::database_value(&page, &database))
}

/// When a meeting was recorded, in milliseconds since 1970 and as local `YYYY-MM-DD HH:MM`: what the
/// recording noted, else the time in its title, else when the page was made.
fn meeting_started(page: &PageMeta) -> (i64, String) {
    let recorded = meetings::started_ms(page);
    if recorded.is_none()
        && let Some(stamp) = meetings::title_stamp(page.display_title())
        && let Some(at) = personal::parse_local_time(stamp)
    {
        return (at, stamp.to_owned());
    }
    let at = recorded.unwrap_or(page.created_at as i64);
    (at, personal::local_time(at).unwrap_or_default())
}

fn yaml_entry(key: &str, value: &Value) -> String {
    let key = yaml_string(key);
    match value {
        Value::Array(items) => {
            let mut out = format!("{key}:\n");
            for item in items {
                out.push_str(&format!("  - {}\n", yaml_scalar(item)));
            }
            out
        }
        other => format!("{key}: {}\n", yaml_scalar(other)),
    }
}

fn yaml_scalar(value: &Value) -> String {
    match value {
        Value::String(s) => yaml_string(s),
        Value::Null => "null".to_string(),
        other => other.to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// Pages as JSON
// ---------------------------------------------------------------------------------------------

fn search_date(m: &Map<String, Value>, argument: &str) -> Result<Option<i64>, Failure> {
    arg_str(m, argument)
        .map(|text| {
            if !valid_date(text) {
                return Err(Failure::bad_argument(
                    argument,
                    format!("{argument} must be a YYYY-MM-DD date"),
                ));
            }
            // `parse_date_key` also accepts overflow and maps years 0–99 to 1900–1999.
            Ok(Date::new(
                text[..4].parse().unwrap(),
                text[5..7].parse().unwrap(),
                text[8..].parse().unwrap(),
            )
            .days())
        })
        .transpose()
}

fn utc_midnight(days: i64) -> f64 {
    (days * 86_400_000) as f64
}

fn best_block(doc: &DocNode, hit: &search::SearchResult<'_>, terms: &[String]) -> Option<Value> {
    if terms.is_empty() {
        return None;
    }
    let page_snippet = hit.snippets.first();
    let match_text = hit
        .first_match
        .as_deref()
        .or_else(|| page_snippet.map(|s| s.r#match.as_str()));
    let first_match = match_text.map(search::fold_text);
    let blocks = doc.children();
    let mut best = None;
    let mut best_count = 0;
    for (index, block) in blocks.iter().enumerate() {
        let text = doc_to_plain_text(block);
        let folded = search::fold_text(&text);
        if first_match
            .as_ref()
            .is_some_and(|term| folded.contains(term))
        {
            best = Some((index, text, true));
            break;
        }
        let count = terms
            .iter()
            .filter(|term| folded.contains(term.as_str()))
            .count();
        if count > best_count {
            best = Some((index, text, false));
            best_count = count;
        }
    }
    let (index, text, preferred) = best?;
    let sections = address::sections(blocks);
    let (_, location) = block_locations(&sections).nth(index)?;
    let snippet = if let Some(summary) = rich_blocks::node_summary(&blocks[index]) {
        summary
    } else if preferred
        && let Some(s) = page_snippet
        && Some(s.r#match.as_str()) == match_text
    {
        // Preserve the search excerpt's length and context when it belongs to this block.
        format!("{}{}{}", s.before, s.r#match, s.after)
    } else {
        text.lines()
            .map(str::trim)
            .find(|line| {
                let folded = search::fold_text(line);
                terms.iter().any(|term| folded.contains(term))
            })
            .unwrap_or(text.trim())
            .to_owned()
    };
    let mut reply = json!({ "address": location.to_json(), "snippet": snippet });
    if let Some(id) = address::block_id_of(&blocks[index]) {
        reply["block_id"] = json!(id);
    }
    Some(reply)
}

/// The heading address that `edit_page` resolves, shared by both read and search replies.
#[derive(Clone, Copy)]
struct BlockLocation<'a> {
    heading_path: &'a [String],
    index: Option<usize>,
    occurrence: Option<usize>,
}

impl BlockLocation<'_> {
    fn to_json(self) -> Value {
        let mut address = Map::new();
        address.insert("heading_path".into(), json!(self.heading_path));
        if let Some(index) = self.index {
            address.insert("index".into(), json!(index));
        }
        if let Some(occurrence) = self.occurrence {
            address.insert("occurrence".into(), json!(occurrence));
        }
        Value::Object(address)
    }
}

fn block_locations(
    sections: &[address::Section],
) -> impl Iterator<Item = (usize, BlockLocation<'_>)> {
    let mut counts: BTreeMap<&[String], (usize, usize)> = BTreeMap::new();
    for section in sections {
        counts.entry(&section.path).or_default().0 += 1;
    }
    sections.iter().flat_map(move |section| {
        let (total, next) = counts.get_mut(section.path.as_slice()).unwrap();
        let occurrence = (*total > 1).then_some(*next);
        *next += 1;
        let location = BlockLocation {
            heading_path: &section.path,
            index: None,
            occurrence,
        };
        section
            .heading
            .into_iter()
            .map(move |heading| (heading, location))
            .chain(section.own.iter().enumerate().map(move |(index, &block)| {
                (
                    block,
                    BlockLocation {
                        index: Some(index),
                        ..location
                    },
                )
            }))
    })
}

fn body_text<'a>(bytes: &'a [u8], page: &Page) -> std::borrow::Cow<'a, str> {
    let start = body_start(page).min(bytes.len());
    envelope::decode(&bytes[start..]).0
}

/// Byte offset where the body starts: after the byte-order mark and the frontmatter.
pub(super) fn body_start(page: &Page) -> usize {
    page.spans
        .iter()
        .take_while(|s| matches!(s.kind, SpanKind::Bom | SpanKind::Frontmatter))
        .map(|s| s.range.end)
        .last()
        .unwrap_or(0)
}

fn id_at_end(text: &str, marker_only: bool) -> Option<String> {
    let line = text.trim_end().lines().last()?;
    let line = line.trim_end();
    let candidate = if marker_only {
        line.trim_start().strip_prefix('^')?
    } else if let Some(rest) = line.strip_prefix('^') {
        rest
    } else {
        line.rsplit_once(" ^")?.1
    };
    is_block_id(candidate).then(|| candidate.to_string())
}

/// What `read_page` reports about each top-level block of a page.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct BlockView {
    pub index: usize,
    pub kind: String,
    pub block_id: Option<String>,
    pub address: Value,
    pub markdown: String,
    pub range: (usize, usize),
    pub grouped: bool,
}

/// The block list of a parsed page (`None` when the mapping refused it). Addresses are the heading
/// form of section 3.4; `occurrence` is added when several sections share a heading path.
pub(super) fn block_views(bytes: &[u8], page: &Page) -> Option<Vec<BlockView>> {
    let doc = page.doc.as_ref()?;
    let blocks = doc.children();
    let mut span_of: Vec<Option<(usize, usize, bool)>> = vec![None; blocks.len()];
    for span in &page.spans {
        match &span.kind {
            SpanKind::Block(i) if *i < blocks.len() => {
                span_of[*i] = Some((span.range.start, span.range.end, false));
            }
            SpanKind::Group(ixs) => {
                for i in ixs.iter().filter(|i| **i < blocks.len()) {
                    span_of[*i] = Some((span.range.start, span.range.end, true));
                }
            }
            _ => {}
        }
    }
    let mut views: Vec<BlockView> = Vec::with_capacity(blocks.len());
    let sections = address::sections(blocks);
    for (i, location) in block_locations(&sections) {
        let node = &blocks[i];
        let (start, end, grouped) = span_of[i].unwrap_or((0, 0, false));
        let end = end.min(bytes.len());
        let start = start.min(end);
        let raw = String::from_utf8_lossy(&bytes[start..end]);
        let markdown = raw.trim_matches(['\r', '\n']).to_string();
        let block_id = address::block_id_of(node).map(str::to_owned).or_else(|| {
            let heading_or_paragraph = matches!(node.kind.as_str(), "heading" | "paragraph");
            id_at_end(&markdown, !heading_or_paragraph)
        });
        views.push(BlockView {
            index: i,
            kind: node.kind.clone(),
            block_id,
            address: location.to_json(),
            markdown,
            range: (start, end),
            grouped,
        });
    }
    Some(views)
}

fn blocks_json(bytes: &[u8], page: &Page) -> Value {
    match block_views(bytes, page) {
        None => Value::Null,
        Some(views) => Value::Array(
            views
                .into_iter()
                .map(|v| {
                    let mut block = json!({
                        "index": v.index,
                        "type": v.kind,
                        "block_id": v.block_id,
                        "address": v.address,
                        "markdown": v.markdown,
                        "range": [v.range.0, v.range.1],
                        "grouped": v.grouped,
                    });
                    if let Some(summary) = page
                        .doc
                        .as_ref()
                        .and_then(|doc| doc.children().get(v.index))
                        .and_then(rich_blocks::node_summary)
                    {
                        block["summary"] = json!(summary);
                    }
                    block
                })
                .collect(),
        ),
    }
}

fn kind_str(kind: PageKind) -> &'static str {
    match kind {
        PageKind::Page => "page",
        PageKind::Journal => "journal",
        PageKind::Templates => "templates",
        PageKind::Database => "database",
        PageKind::Canvas => "canvas",
    }
}

fn reason_json(reason: Option<basa_core::report::ReadOnlyReason>) -> Value {
    reason
        .and_then(|r| serde_json::to_value(r).ok())
        .unwrap_or(Value::Null)
}

/// The top-level blocks of `doc` that carry the same `^id`, for `vault check` (BID-7).
pub fn duplicate_block_ids(bytes: &[u8], page: &Page) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut dup = Vec::new();
    for view in block_views(bytes, page).unwrap_or_default() {
        if let Some(id) = view.block_id
            && !seen.insert(id.clone())
            && !dup.contains(&id)
        {
            dup.push(id);
        }
    }
    dup
}

#[cfg(test)]
mod tests {
    use super::*;
    use basa_core::envelope::Span;
    use basa_core::model::DocNode;

    #[test]
    fn yaml_is_quoted_only_when_needed() {
        assert_eq!(yaml_string("project"), "project");
        assert_eq!(yaml_string("2026-10-30"), "2026-10-30");
        assert_eq!(yaml_string("Acme Corp"), "Acme Corp");
        assert_eq!(yaml_string("true"), "\"true\"");
        assert_eq!(yaml_string("12"), "\"12\"");
        assert_eq!(yaml_string("a: b"), "\"a: b\"");
        assert_eq!(yaml_string("#tag"), "\"#tag\"");
        assert_eq!(
            yaml_entry("tags", &json!(["project"])),
            "tags:\n  - project\n"
        );
        assert_eq!(
            yaml_entry("Applied", &json!("2026-10-30")),
            "Applied: 2026-10-30\n"
        );
        assert_eq!(yaml_entry("Done", &json!(true)), "Done: true\n");
    }

    #[test]
    fn line_endings_follow_the_file() {
        assert_eq!(with_line_ending("a\nb\r\nc", true), "a\r\nb\r\nc");
        assert_eq!(with_line_ending("a\r\nb", false), "a\nb");
    }

    fn block(kind: &str, text: &str) -> DocNode {
        DocNode::new(kind).with_content(vec![DocNode::text(text)])
    }

    fn heading(level: u64, text: &str) -> DocNode {
        block("heading", text).with_attrs(json!({"level": level}).as_object().unwrap().clone())
    }

    /// The `Projects/Plan.md` of section 2.3, built by hand: spans as in section 4.2.
    fn plan() -> (Vec<u8>, Page) {
        let text = "---\nid: k3f9a2\ntags:\n  - project\n---\n# Plan\n\nKickoff is on Monday. ^a1b2\n\n## Week 1\n\n- Draft the spec\n- Review the spec\n\n## Week 2\n\nShip the CLI.\n";
        let bytes = text.as_bytes().to_vec();
        let at = |needle: &str| text.find(needle).unwrap();
        let (h1, p1, h2, l1, h3, p2) = (
            at("# Plan"),
            at("Kickoff"),
            at("## Week 1"),
            at("- Draft"),
            at("## Week 2"),
            at("Ship"),
        );
        let ranges = [
            (h1, p1),
            (p1, h2),
            (h2, l1),
            (l1, h3),
            (h3, p2),
            (p2, text.len()),
        ];
        let mut spans = vec![Span {
            range: 0..h1,
            kind: SpanKind::Frontmatter,
        }];
        for (i, (s, e)) in ranges.iter().enumerate() {
            spans.push(Span {
                range: *s..*e,
                kind: SpanKind::Block(i),
            });
        }
        let mut doc = DocNode::new("doc");
        doc.content = Some(vec![
            heading(1, "Plan"),
            block("paragraph", "Kickoff is on Monday."),
            heading(2, "Week 1"),
            block("bulletList", "Draft the spec"),
            heading(2, "Week 2"),
            block("paragraph", "Ship the CLI."),
        ]);
        let page = Page {
            spans,
            doc: Some(doc),
            frontmatter: None,
            read_only: None,
            groups: vec![],
        };
        (bytes, page)
    }

    #[test]
    fn a_display_block_has_a_summary_and_another_block_has_none() {
        let text = "# Plan\n\nKickoff.\n\n```chart\ntype: bar\ntitle: Sizes\ndata: [{label: A, value: 2}, {label: B, value: 5}]\n```\n\n```chart\ntype: nonsense\n```\n";
        let bytes = text.as_bytes();
        let page = envelope::parse_page(bytes, &NoResolver, LIMITS);
        let blocks = blocks_json(bytes, &page);
        let blocks = blocks.as_array().unwrap();
        assert_eq!(blocks.len(), 4);
        assert_eq!(
            blocks[2]["summary"],
            "Bar chart: Sizes, 2 points, highest B (5)"
        );
        for plain in [0, 1, 3] {
            assert!(blocks[plain].get("summary").is_none());
        }
    }

    #[test]
    fn blocks_have_addresses_ids_and_trimmed_markdown() {
        let (bytes, page) = plan();
        let views = block_views(&bytes, &page).unwrap();
        assert_eq!(views.len(), 6);
        assert_eq!(views[0].markdown, "# Plan");
        assert_eq!(views[0].address, json!({"heading_path": ["Plan"]}));
        assert_eq!(views[1].block_id.as_deref(), Some("a1b2"));
        assert_eq!(views[1].markdown, "Kickoff is on Monday. ^a1b2");
        assert_eq!(
            views[1].address,
            json!({"heading_path": ["Plan"], "index": 0})
        );
        assert_eq!(views[3].markdown, "- Draft the spec\n- Review the spec");
        assert_eq!(
            views[3].address,
            json!({"heading_path": ["Plan", "Week 1"], "index": 0})
        );
        assert_eq!(
            views[5].address,
            json!({"heading_path": ["Plan", "Week 2"], "index": 0})
        );
        assert_eq!(views[5].block_id, None);
        assert!(views.iter().all(|v| !v.grouped));
        let start = body_start(&page);
        assert_eq!(&bytes[start..start + 6], b"# Plan");
        assert_eq!(views[0].range, (start, start + 8));
    }

    #[test]
    fn repeated_heading_paths_get_an_occurrence() {
        let text = "# A\n\none\n\n# A\n\ntwo\n";
        let mut doc = DocNode::new("doc");
        doc.content = Some(vec![
            heading(1, "A"),
            block("paragraph", "one"),
            heading(1, "A"),
            block("paragraph", "two"),
        ]);
        let spans = vec![
            Span {
                range: 0..5,
                kind: SpanKind::Block(0),
            },
            Span {
                range: 5..10,
                kind: SpanKind::Block(1),
            },
            Span {
                range: 10..15,
                kind: SpanKind::Block(2),
            },
            Span {
                range: 15..text.len(),
                kind: SpanKind::Block(3),
            },
        ];
        let page = Page {
            spans,
            doc: Some(doc),
            frontmatter: None,
            read_only: None,
            groups: vec![],
        };
        let views = block_views(text.as_bytes(), &page).unwrap();
        assert_eq!(
            views[1].address,
            json!({"heading_path":["A"],"index":0,"occurrence":0})
        );
        assert_eq!(
            views[3].address,
            json!({"heading_path":["A"],"index":0,"occurrence":1})
        );
        assert_eq!(
            views[2].address,
            json!({"heading_path":["A"],"occurrence":1})
        );
    }

    #[test]
    fn marker_line_ids_and_duplicates_are_found() {
        assert_eq!(id_at_end("Text ^ab-1", false).as_deref(), Some("ab-1"));
        assert_eq!(id_at_end("- a\n- b\n^tbl9", true).as_deref(), Some("tbl9"));
        assert_eq!(id_at_end("- a ^nope", true), None);
        assert_eq!(id_at_end("plain", false), None);
        let text = "one ^dup\n\ntwo ^dup\n";
        let mut doc = DocNode::new("doc");
        doc.content = Some(vec![block("paragraph", "one"), block("paragraph", "two")]);
        let spans = vec![
            Span {
                range: 0..10,
                kind: SpanKind::Block(0),
            },
            Span {
                range: 10..text.len(),
                kind: SpanKind::Block(1),
            },
        ];
        let page = Page {
            spans,
            doc: Some(doc),
            frontmatter: None,
            read_only: None,
            groups: vec![],
        };
        assert_eq!(
            duplicate_block_ids(text.as_bytes(), &page),
            vec!["dup".to_string()]
        );
    }

    #[test]
    fn a_page_the_mapping_refused_has_no_blocks() {
        let page = Page {
            spans: vec![],
            doc: None,
            frontmatter: None,
            read_only: None,
            groups: vec![],
        };
        assert_eq!(blocks_json(b"x", &page), Value::Null);
    }
}
