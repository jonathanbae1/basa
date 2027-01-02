use super::*;
use crate::commands::reduce;
use crate::model::{PageKind, ViewDef};
use crate::view_columns::Side;
use serde_json::json;

const NOW: f64 = 1_794_312_000_000.0;
fn prop(id: &str, name: &str, kind: PropType) -> PropDef {
    PropDef {
        id: id.into(),
        name: name.into(),
        kind,
        ..Default::default()
    }
}
fn strings(xs: &[&str]) -> Vec<String> {
    xs.iter().map(|s| (*s).into()).collect()
}
fn no_ids() -> String {
    panic!("this plan must not mint ids")
}
fn ids() -> impl FnMut() -> String {
    let mut n = 0;
    move || {
        n += 1;
        format!("a4generated{n:05}")
    }
}
fn anchor(id: &str, side: Side) -> Anchor {
    Anchor {
        id: id.into(),
        side,
    }
}
fn view(id: &str, listed: Option<&[&str]>) -> ViewDef {
    ViewDef {
        id: id.into(),
        name: id.into(),
        kind: "table".into(),
        properties: listed.map(strings),
        ..Default::default()
    }
}
fn insert_db(state: &mut WorkspaceState, id: &str, db: DatabaseDef) {
    let mut page = PageMeta::new(id.into(), None, format!("{id}.md"));
    page.kind = PageKind::Database;
    page.title = id.into();
    page.database = Some(db);
    state.pages.insert(page.id.clone(), page);
}
fn insert_page(state: &mut WorkspaceState, id: &str, title: &str, parent: Option<&str>) {
    let mut page = PageMeta::new(id.into(), parent.map(str::to_owned), format!("{id}.md"));
    page.title = title.into();
    state.pages.insert(page.id.clone(), page);
}
fn template(state: &mut WorkspaceState, id: &str, title: &str, database: &str) {
    insert_page(state, id, title, Some("templates"));
    state
        .pages
        .get_mut(id)
        .unwrap()
        .extra
        .insert("templateFor".into(), json!(database));
}
fn state() -> WorkspaceState {
    let mut state = WorkspaceState::default();
    let mut status = prop("s", "Status", PropType::Select);
    status
        .options
        .push(new_option("Open", 0, &mut || "open".into()));
    insert_db(
        &mut state,
        "db",
        DatabaseDef {
            properties: vec![
                prop("a", "Notes", PropType::Text),
                status,
                prop("t", "Tags", PropType::MultiSelect),
                prop("d", "Due", PropType::Date),
                prop("link", "Link", PropType::Url),
            ],
            views: vec![
                view("v1", Some(&["a", "s"])),
                view("v2", None),
                view("v3", Some(&[])),
            ],
            ..Default::default()
        },
    );
    insert_page(&mut state, "templates", "Templates", None);
    state.pages.get_mut("templates").unwrap().kind = PageKind::Templates;
    insert_page(&mut state, "r", "Row", Some("db"));
    state
}
fn db(state: &WorkspaceState) -> &DatabaseDef {
    database_of(state, "db").unwrap()
}
fn set(command: &Command) -> (&str, &DatabaseDef) {
    let Command::DatabaseSet { id, database, now } = command else {
        panic!("expected database.set: {command:?}")
    };
    assert_eq!(*now, NOW);
    (id, database)
}
fn changes(state: &mut WorkspaceState, commands: &[Command]) {
    for (id, page) in reduce(&state.pages, commands).unwrap() {
        if let Some(page) = page {
            state.pages.insert(id, page);
        } else {
            state.pages.remove(&id);
        }
    }
}
fn relation(id: &str, target: &str, reverse_of: Option<&str>, limit: Option<u32>) -> PropDef {
    PropDef {
        relation: Some(RelationDef {
            database: Some(target.into()),
            reverse_of: reverse_of.map(str::to_owned),
            limit,
        }),
        ..prop(id, id, PropType::Relation)
    }
}
fn values(items: &[(&str, &str)]) -> BTreeMap<String, PropValue> {
    items
        .iter()
        .map(|(id, value)| ((*id).into(), PropValue::Text((*value).into())))
        .collect()
}

#[test]
fn set_option_value_sends_option_then_row_database_first() {
    let state = state();
    let commands = plan_set_option_value(
        &state,
        "db",
        "r",
        "s",
        "\u{feff} Closed ",
        &[],
        false,
        &mut ids(),
        NOW,
    )
    .unwrap();
    assert_eq!(commands.len(), 2);
    let (_, changed) = set(&commands[0]);
    let option = &changed.properties[1].options[1];
    assert_eq!((&option.name[..], &option.color[..]), ("Closed", "brown"));
    assert_eq!(
        commands[1],
        set_properties("r", "s", PropValue::Text(option.id.clone()), NOW)
    );
    let existing =
        plan_set_option_value(&state, "db", "r", "s", "OPEN", &[], false, &mut no_ids, NOW)
            .unwrap();
    assert_eq!(
        existing,
        vec![set_properties(
            "r",
            "s",
            PropValue::Text("open".into()),
            NOW
        )]
    );
}

#[test]
fn move_view_property_writes_one_view_in_one_database_set() {
    let mut state = state();
    state
        .pages
        .get_mut("db")
        .unwrap()
        .database
        .as_mut()
        .unwrap()
        .views[1]
        .hidden = strings(&["t"]);
    let commands = plan_move_view_property(
        &state,
        "db",
        "v2",
        "a",
        &anchor("d", Side::After),
        &mut no_ids,
        NOW,
    )
    .unwrap();
    assert_eq!(commands.len(), 1);
    let (_, next) = set(&commands[0]);
    assert_eq!(next.properties, db(&state).properties);
    assert_eq!(next.views[0], db(&state).views[0]);
    assert_eq!(
        next.views[1].properties.as_ref().unwrap(),
        &["s", "d", "a", "link"]
    );
    assert!(next.views[1].hidden.is_empty());
}

#[test]
fn move_view_property_reorders_a_listed_view() {
    let state = state();
    let cmds = plan_move_view_property(
        &state,
        "db",
        "v1",
        "s",
        &anchor("a", Side::Before),
        &mut no_ids,
        NOW,
    )
    .unwrap();
    assert_eq!(
        set(&cmds[0]).1.views[0].properties.as_ref().unwrap(),
        &["s", "a"]
    );
}

#[test]
fn move_view_property_is_none_when_nothing_would_move() {
    assert!(
        plan_move_view_property(
            &state(),
            "db",
            "v1",
            "a",
            &anchor("s", Side::Before),
            &mut no_ids,
            NOW
        )
        .is_none()
    );
}

#[test]
fn insert_property_at_the_anchor_shows_it_in_that_view() {
    let state = state();
    let cmds = plan_insert_property(
        &state,
        "db",
        prop("n", "New", PropType::Number),
        &anchor("s", Side::Before),
        Some("v1"),
        &mut no_ids,
        NOW,
    )
    .unwrap();
    assert_eq!(cmds.len(), 1);
    let (_, next) = set(&cmds[0]);
    assert_eq!(
        next.properties
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        ["a", "n", "s", "t", "d", "link"]
    );
    assert_eq!(next.views[0].properties.as_ref().unwrap(), &["a", "n", "s"]);
    assert_eq!(next.views[2].properties.as_ref().unwrap(), &["n"]);
}

#[test]
fn insert_property_after_the_anchor_leaves_an_unlisted_view() {
    let state = state();
    let cmds = plan_insert_property(
        &state,
        "db",
        prop("n", "New", PropType::Number),
        &anchor("s", Side::After),
        Some("v2"),
        &mut no_ids,
        NOW,
    )
    .unwrap();
    let (_, next) = set(&cmds[0]);
    assert_eq!(next.properties[2].id, "n");
    assert!(next.views[1].properties.is_none());
    assert_eq!(next.views[0].properties.as_ref().unwrap(), &["a", "s", "n"]);
}

#[test]
fn plan_database_set_appends_new_properties_to_listing_views() {
    let state = state();
    let mut next = db(&state).clone();
    next.properties.insert(0, prop("z", "Z", PropType::Text));
    next.properties.push(prop("y", "Y", PropType::Text));
    next.properties.retain(|p| p.id != "a");
    next.views.push(view("v4", Some(&["s", "z"])));
    let cmds = plan_database_set(&state, "db", next, &[], &mut no_ids, NOW).unwrap();
    let (_, next) = set(&cmds[0]);
    assert_eq!(
        next.views[0].properties.as_ref().unwrap(),
        &["a", "s", "z", "y"]
    );
    assert!(next.views[1].properties.is_none());
    assert_eq!(next.views[2].properties.as_ref().unwrap(), &["z", "y"]);
    assert_eq!(next.views[3].properties.as_ref().unwrap(), &["s", "z", "y"]);
}

#[test]
fn plan_database_set_adopts_keys_and_rewrites_changed_rows() {
    let mut state = state();
    insert_page(&mut state, "r2", "Zulu", Some("db"));
    insert_page(&mut state, "r3", "Empty", Some("db"));
    insert_page(&mut state, "trash", "Trashed", Some("db"));
    state.pages.get_mut("trash").unwrap().trashed_at = Some(4.0);
    template(&mut state, "tpl", "Template", "db");
    for (id, value) in [
        ("r", json!("North")),
        ("r2", json!("South")),
        ("trash", json!("North")),
        ("tpl", json!("North")),
    ] {
        let page = state.pages.get_mut(id).unwrap();
        page.extra.insert("DoNotTake".into(), json!(4));
        page.extra.insert("Region".into(), value);
    }
    let cmds = plan_database_set(
        &state,
        "db",
        db(&state).clone(),
        &strings(&["Region"]),
        &mut ids(),
        NOW,
    )
    .unwrap();
    let ("db", next) = set(&cmds[0]) else {
        panic!("wrong database")
    };
    let new = next.properties.last().unwrap();
    assert_eq!(&new.name, "Region");
    assert_eq!(
        next.views[0].properties.as_ref().unwrap().last(),
        Some(&new.id)
    );
    assert_eq!(cmds.len(), 3);
    for (cmd, id, region) in [(&cmds[1], "r", "North"), (&cmds[2], "r2", "South")] {
        assert_eq!(
            json!(cmd),
            json!({"type":"page.setFields","id":id,"properties":{(&new.id):region},"extra":{"DoNotTake":4},"now":NOW})
        );
    }
}

#[test]
fn plan_database_set_adopts_a_key_named_like_a_new_property() {
    let mut state = state();
    state
        .pages
        .get_mut("r")
        .unwrap()
        .extra
        .insert("Status".into(), json!("Fresh"));
    let commands =
        plan_set_description(&state, "db", "Details", &mut || "new-option".into(), NOW).unwrap();
    let (_, changed) = set(&commands[0]);
    let option = changed.properties[1].options.last().unwrap();
    assert_eq!((&option.id[..], &option.name[..]), ("new-option", "Fresh"));
    assert_eq!(
        json!(commands[1]),
        json!({"type":"page.setFields","id":"r","properties":{"s":"new-option"},"extra":{},"now":NOW})
    );
}

#[test]
fn plan_database_set_sends_even_without_a_change() {
    let state = state();
    let old = db(&state);
    assert_eq!(
        plan_database_set(&state, "db", old.clone(), &[], &mut no_ids, NOW).unwrap(),
        [Command::DatabaseSet {
            id: "db".into(),
            database: old.clone(),
            now: NOW
        }]
    );
}

#[test]
fn plan_database_set_none_for_a_missing_database() {
    let state = state();
    for id in ["r", "nope"] {
        assert!(plan_database_set(&state, id, db(&state).clone(), &[], &mut no_ids, NOW).is_none());
    }
}

#[test]
fn set_description_writes_the_trimmed_text_and_keeps_the_rest() {
    let state = state();
    let cmds = plan_set_description(
        &state,
        "db",
        " \n\u{feff} A useful detail \t",
        &mut no_ids,
        NOW,
    )
    .unwrap();
    assert_eq!(
        set(&cmds[0]).1,
        &DatabaseDef {
            description: Some("A useful detail".into()),
            ..db(&state).clone()
        }
    );
}

#[test]
fn set_description_empty_leaves_the_key_out() {
    let mut state = state();
    state
        .pages
        .get_mut("db")
        .unwrap()
        .database
        .as_mut()
        .unwrap()
        .description = Some("Old".into());
    let cmds = plan_set_description(&state, "db", " \u{feff}\t", &mut no_ids, NOW).unwrap();
    assert!(json!(set(&cmds[0]).1).get("description").is_none());
}

#[test]
fn plan_database_set_keeps_the_description() {
    let mut state = state();
    state
        .pages
        .get_mut("db")
        .unwrap()
        .database
        .as_mut()
        .unwrap()
        .description = Some("Keep me".into());
    let commands = plan_set_default_template(&state, "db", Some("tpl"), &mut no_ids, NOW).unwrap();
    assert_eq!(set(&commands[0]).1.description.as_deref(), Some("Keep me"));
}

#[test]
fn set_default_template_writes_and_removes() {
    let mut state = state();
    let commands = plan_set_default_template(&state, "db", Some("tpl"), &mut no_ids, NOW).unwrap();
    assert_eq!(set(&commands[0]).1.default_template.as_deref(), Some("tpl"));
    changes(&mut state, &commands);
    let commands = plan_set_default_template(&state, "db", None, &mut no_ids, NOW).unwrap();
    assert!(json!(set(&commands[0]).1).get("defaultTemplate").is_none());
}

#[test]
fn templates_of_lists_only_the_databases_templates() {
    let mut state = state();
    template(&mut state, "tpl", "One", "db");
    template(&mut state, "other", "Other", "other");
    template(&mut state, "empty", "Empty", "");
    assert_eq!(
        templates_of(&state, "db")
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        ["tpl"]
    );
    assert!(templates_of(&state, "").is_empty());
}

#[test]
fn templates_of_skips_trashed_and_archived() {
    let mut state = state();
    for id in ["tpl", "trash", "archived"] {
        template(&mut state, id, id, "db");
    }
    state.pages.get_mut("trash").unwrap().trashed_at = Some(0.0);
    state.pages.get_mut("archived").unwrap().archived_at = Some(0.0);
    assert_eq!(templates_of(&state, "db"), [&state.pages["tpl"]]);
}

#[test]
fn templates_of_orders_by_sibling_position() {
    let mut state = state();
    for (id, order, path) in [
        ("z", 0.0, "B.md"),
        ("a", 0.0, "Y.md"),
        ("later", 1.0, "A.md"),
        ("b", 0.0, "B.md"),
    ] {
        template(&mut state, id, id, "db");
        let page = state.pages.get_mut(id).unwrap();
        page.order = order;
        page.path = path.into();
    }
    assert_eq!(
        templates_of(&state, "db")
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        ["b", "z", "a", "later"]
    );
}

#[test]
fn template_target_needs_a_database() {
    let mut state = state();
    template(&mut state, "bad", "Bad", "r");
    template(&mut state, "good", "Good", "db");
    state.pages.get_mut("db").unwrap().trashed_at = Some(10.0);
    assert!(template_target(&state, &state.pages["bad"]).is_none());
    assert_eq!(
        template_target(&state, &state.pages["good"]).map(|t| (t.id, t.database)),
        Some(("db", db(&state)))
    );
}

#[test]
fn template_title_is_none_for_empty_and_untitled() {
    for title in ["", "  ", "Untitled"] {
        assert_eq!(template_title(title), None);
    }
    assert_eq!(template_title("Interview"), Some("Interview"));
}

#[test]
fn template_title_trims_and_is_case_sensitive() {
    assert_eq!(template_title(" \u{feff}Untitled \n"), None);
    assert_eq!(template_title(" UNTITLED "), Some("UNTITLED"));
    assert_eq!(
        template_title("Untitled template"),
        Some("Untitled template")
    );
}

#[test]
fn create_row_from_template_uses_the_time_zone_and_lays_values_over_it() {
    let plan = plan_create_row_from_template(
        &state(),
        "db",
        "tpl",
        &values(&[("a", "changed")]),
        &mut ids(),
        NOW,
        540,
    );
    assert_eq!(
        json!(plan.commands),
        json!([
            {"type":"page.createFromTemplate","id":plan.id,"templateId":"tpl","parentId":"db","now":NOW,"tzOffsetMinutes":540},
            {"type":"page.setProperties","id":plan.id,"values":{"a":"changed"},"now":NOW}
        ])
    );
}

#[test]
fn create_row_from_template_without_values_is_one_command() {
    let plan = plan_create_row_from_template(
        &state(),
        "db",
        "tpl",
        &BTreeMap::new(),
        &mut ids(),
        NOW,
        -300,
    );
    assert!(matches!(
        &plan.commands[..],
        [Command::PageCreateFromTemplate {
            tz_offset_minutes: Some(-300),
            ..
        }]
    ));
}

#[test]
fn create_default_row_uses_the_default_template_and_falls_back() {
    let mut state = state();
    template(&mut state, "tpl", "Default", "db");
    state
        .pages
        .get_mut("db")
        .unwrap()
        .database
        .as_mut()
        .unwrap()
        .default_template = Some("tpl".into());
    let mut ids = ids();
    let mut plan = || plan_create_default_row(&state, "db", &BTreeMap::new(), &mut ids, NOW, 540);
    assert!(
        matches!(&plan().commands[..], [Command::PageCreateFromTemplate { template_id, .. }] if template_id == "tpl")
    );
    state.pages.get_mut("tpl").unwrap().archived_at = Some(1.0);
    let plan = plan_create_default_row(&state, "db", &BTreeMap::new(), &mut ids, NOW, 540);
    assert!(
        matches!(&plan.commands[..], [Command::PageCreate { title:Some(title), properties:Some(props), .. }] if title.is_empty() && props.is_empty())
    );
}

#[test]
fn create_template_has_no_title_key() {
    let plan = plan_create_template(&state(), "db", &mut ids(), NOW);
    assert_eq!(
        json!(plan.commands),
        json!([{"type":"page.createTemplate","id":plan.id,"templateFor":"db","now":NOW}])
    );
}

#[test]
fn create_commands_take_their_ids_from_new_id_and_avoid_existing_pages() {
    let state = state();
    let mut pool = ["db", "r", "new-a", "new-b", "new-c"].into_iter();
    let mut next = || pool.next().unwrap().to_owned();
    let a = plan_create_row(&state, "missing", &BTreeMap::new(), "  ", &mut next, NOW);
    let b = plan_create_row_from_template(&state, "db", "tpl", &BTreeMap::new(), &mut next, NOW, 0);
    let c = plan_create_template(&state, "db", &mut next, NOW);
    assert_eq!(
        [a.id.as_str(), b.id.as_str(), c.id.as_str()],
        ["new-a", "new-b", "new-c"]
    );
    assert_eq!(
        json!(a.commands)[0],
        json!({"type":"page.create","id":"new-a","parentId":"missing","title":"  ","properties":{},"now":NOW})
    );
}

#[test]
fn create_template_reduces_to_an_untitled_template_page() {
    let mut state = state();
    let plan = plan_create_template(&state, "db", &mut ids(), NOW);
    changes(&mut state, &plan.commands);
    let page = &state.pages[&plan.id];
    assert_eq!(page.title, "");
    assert_eq!(json!(page.extra), json!({"templateFor":"db"}));
    assert_eq!(templates_of(&state, "db"), [page]);
}

fn row_from_template(title: &str, extra: Value) -> PageMeta {
    let mut state = state();
    template(&mut state, "tpl", title, "db");
    state
        .pages
        .get_mut("tpl")
        .unwrap()
        .extra
        .extend(extra.as_object().unwrap().clone());
    let plan =
        plan_create_row_from_template(&state, "db", "tpl", &BTreeMap::new(), &mut ids(), NOW, 0);
    changes(&mut state, &plan.commands);
    state.pages.remove(&plan.id).unwrap()
}

#[test]
fn row_from_an_untitled_template_is_untitled() {
    assert_eq!(row_from_template("", json!({})).display_title(), "Untitled");
}

#[test]
fn row_from_a_titled_template_gets_the_filled_title() {
    assert_eq!(
        row_from_template("Interview {{date}}", json!({})).title,
        "Interview 2026-11-10"
    );
}

#[test]
fn row_from_a_template_gets_the_values_set_on_it() {
    let row = row_from_template("Interview", json!({"Status":"Open","Due":"2026-11-12"}));
    assert_eq!(
        row.properties,
        values(&[("s", "open"), ("d", "2026-11-12")])
    );
    assert!(!row.extra.contains_key("templateFor"));
}

#[test]
fn set_value_on_a_template_writes_frontmatter_keys_only() {
    let mut state = state();
    template(&mut state, "tpl", "Template", "db");
    state.pages.get_mut("tpl").unwrap().parent_id = Some("db".into());
    assert_eq!(
        json!(plan_set_value(
            &state,
            "tpl",
            "s",
            PropValue::Text("open".into()),
            NOW
        )),
        json!([
            {"type":"page.setFields", "id":"tpl", "extra":{"templateFor":"db", "Status":"Open"}, "now":NOW}
        ])
    );
}

#[test]
fn set_value_on_a_template_writes_each_type_like_a_row_file() {
    let mut state = state();
    template(&mut state, "tpl", "Template", "db");
    for (id, value, key, expected) in [
        ("a", "call {{date}}", "Notes", "call {{date}}"),
        ("d", "2026-12-01", "Due", "2026-12-01"),
        ("link", "https://example.com", "Link", "https://example.com"),
    ] {
        let commands = plan_set_value(&state, "tpl", id, PropValue::Text(value.into()), NOW);
        assert_eq!(json!(commands)[0]["extra"][key], expected);
        changes(&mut state, &commands);
    }
    assert_eq!(state.pages["tpl"].extra.len(), 4);
    assert!(state.pages["tpl"].properties.is_empty());
}

#[test]
fn set_value_on_a_template_clears_and_keeps_the_spelling() {
    let mut state = state();
    template(&mut state, "tpl", "One", "db");
    state
        .pages
        .get_mut("tpl")
        .unwrap()
        .extra
        .insert("status".into(), json!("Other"));
    let commands = plan_set_value(&state, "tpl", "s", PropValue::Text("open".into()), NOW);
    changes(&mut state, &commands);
    assert_eq!(state.pages["tpl"].extra["status"], "Open");
    assert!(!state.pages["tpl"].extra.contains_key("Status"));
    let commands = plan_set_value(&state, "tpl", "s", PropValue::Null, NOW);
    changes(&mut state, &commands);
    assert!(!state.pages["tpl"].extra.contains_key("status"));
}

#[test]
fn set_option_value_on_a_template_names_the_option_in_one_batch() {
    let mut state = state();
    template(&mut state, "tpl", "One", "db");
    let command = plan_set_option_value(
        &state,
        "db",
        "tpl",
        "s",
        "brand",
        &[],
        false,
        &mut ids(),
        NOW,
    )
    .unwrap();
    assert_eq!(command.len(), 2);
    assert_eq!(&set(&command[0]).1.properties[1].options[1].name, "brand");
    assert_eq!(
        json!(command[1]),
        json!({"type":"page.setFields","id":"tpl","extra":{"templateFor":"db","Status":"brand"},"now":NOW})
    );
}

#[test]
fn set_value_on_a_row_is_an_index_property() {
    for row in ["r", "missing"] {
        assert_eq!(
            json!(plan_set_value(&state(), row, "d", PropValue::Null, NOW)),
            json!([
                {"type":"page.setProperties","id":row,"values":{"d":null},"now":NOW}
            ])
        );
    }
}

#[test]
fn free_name_numbers_taken_names() {
    let db = DatabaseDef {
        properties: ["N", "N 2", "N 4"]
            .into_iter()
            .map(|s| prop(s, s, PropType::Text))
            .collect(),
        ..Default::default()
    };
    assert_eq!(free_name(&db, "N"), "N 3");
}

#[test]
fn free_name_compares_ignoring_case() {
    let db = DatabaseDef {
        properties: vec![
            prop("a", "İ", PropType::Text),
            prop("b", " name ", PropType::Text),
        ],
        ..Default::default()
    };
    assert_eq!(free_name(&db, "i\u{307}"), "i\u{307} 2");
    assert_eq!(free_name(&db, "Name"), "Name");
}

#[test]
fn picker_types_are_the_nine_plus_rollup_and_button() {
    assert_eq!(
        json!(PICKER_TYPES),
        json!([
            "text",
            "number",
            "select",
            "multiSelect",
            "date",
            "checkbox",
            "url",
            "relation",
            "id",
            "rollup",
            "button"
        ])
    );
}

#[test]
fn a_person_edits_no_computed_or_assigned_property() {
    for kind in
        PICKER_TYPES
            .into_iter()
            .chain([PropType::Formula, PropType::Created, PropType::Edited])
    {
        let p = prop("a", "A", kind);
        assert_eq!(is_computed_prop(&p), p.is_read_only(), "{kind:?}");
    }
    assert!(is_computed_prop(&relation("r", "x", Some("forward"), None)));
    assert!(!is_computed_prop(&relation("r", "x", Some(""), None)));
}

fn pair() -> WorkspaceState {
    let mut state = state();
    let source = state
        .pages
        .get_mut("db")
        .unwrap()
        .database
        .as_mut()
        .unwrap();
    source.properties = vec![
        relation("proj", "proj", None, Some(1)),
        prop("x", "X", PropType::Text),
    ];
    source.views = vec![view("v", Some(&["proj", "x"]))];
    insert_db(
        &mut state,
        "proj",
        DatabaseDef {
            properties: vec![
                prop("budget", "Budget", PropType::Number),
                relation("tasks", "db", Some("proj"), None),
            ],
            views: vec![view("pv", Some(&["budget", "tasks"]))],
            ..Default::default()
        },
    );
    for (id, title) in [("p1", "Alpha"), ("p2", "Alpha"), ("p3", "Beta")] {
        insert_page(&mut state, id, title, Some("proj"));
        state.pages.get_mut(id).unwrap().path = format!("Projects/{id}/{title}.md");
    }
    state
}
fn property_ids(db: &DatabaseDef) -> Vec<&str> {
    db.properties.iter().map(|prop| prop.id.as_str()).collect()
}

#[test]
fn remove_property_of_a_pair_plans_reverse_first_then_source() {
    let commands = plan_remove_property(&pair(), "db", "proj", &mut no_ids, NOW).unwrap();
    assert_eq!(commands.len(), 2);
    let (reverse_id, reverse) = set(&commands[0]);
    let (source_id, source) = set(&commands[1]);
    assert_eq!((reverse_id, source_id), ("proj", "db"));
    assert_eq!(property_ids(reverse), ["budget"]);
    assert_eq!(property_ids(source), ["x"]);
    assert_eq!(reverse.views[0].properties.as_ref().unwrap(), &["budget"]);
    assert_eq!(source.views[0].properties.as_ref().unwrap(), &["x"]);
}

#[test]
fn remove_property_after_a_refused_source_plans_one_command() {
    let mut state = pair();
    let commands = plan_remove_property(&state, "db", "proj", &mut no_ids, NOW).unwrap();
    changes(&mut state, &commands[..1]);
    assert!(reverse_of_prop(&state, "db", "proj").is_none());
    let commands = plan_remove_property(&state, "db", "proj", &mut no_ids, NOW).unwrap();
    assert_eq!(commands.len(), 1);
    let (id, next) = set(&commands[0]);
    assert_eq!(id, "db");
    assert_eq!(property_ids(next), ["x"]);
}

fn self_pair() -> WorkspaceState {
    let mut state = state();
    let database = state
        .pages
        .get_mut("db")
        .unwrap()
        .database
        .as_mut()
        .unwrap();
    database.properties = vec![
        relation("parent", "db", None, Some(1)),
        relation("children", "db", Some("parent"), None),
        prop("x", "X", PropType::Text),
    ];
    database.views = vec![view("v", Some(&["parent", "children", "x"]))];
    database.sub_items = Some("parent".into());
    database.dependencies = Some("parent".into());
    state
}

#[test]
fn remove_property_of_a_self_relation_is_one_database_set() {
    let cmds = plan_remove_property(&self_pair(), "db", "parent", &mut no_ids, NOW).unwrap();
    assert_eq!(cmds.len(), 1);
    assert_eq!(property_ids(set(&cmds[0]).1), ["x"]);
    assert_eq!(
        set(&cmds[0]).1.views[0].properties.as_ref().unwrap(),
        &["x"]
    );
}

#[test]
fn remove_property_clears_sub_items_and_dependencies() {
    let cmds = plan_remove_property(&self_pair(), "db", "parent", &mut no_ids, NOW).unwrap();
    let (_, db) = set(&cmds[0]);
    assert_eq!((&db.sub_items, &db.dependencies), (&None, &None));
}

#[test]
fn remove_property_scrubs_filters_sorts_group_and_date() {
    let mut state = pair();
    let view = &mut state
        .pages
        .get_mut("db")
        .unwrap()
        .database
        .as_mut()
        .unwrap()
        .views[0];
    view.filters = serde_json::from_value(
        json!([{"id":"f","prop":"proj","op":"is"},{"id":"x","prop":"x","op":"empty"}]),
    )
    .unwrap();
    view.sorts =
        serde_json::from_value(json!([{"prop":"proj","dir":"asc"},{"prop":"x","dir":"desc"}]))
            .unwrap();
    view.group_by = Some("proj".into());
    view.date_prop = Some("proj".into());
    view.hidden = strings(&["x", "proj", "proj"]);
    let cmds = plan_remove_property(&state, "db", "proj", &mut no_ids, NOW).unwrap();
    let after = &set(&cmds[1]).1.views[0];
    assert_eq!(
        after
            .filters
            .iter()
            .map(|f| f.id.as_str())
            .collect::<Vec<_>>(),
        ["x"]
    );
    assert_eq!(
        after
            .sorts
            .iter()
            .map(|s| s.prop.as_str())
            .collect::<Vec<_>>(),
        ["x"]
    );
    assert_eq!((&after.group_by, &after.date_prop), (&None, &None));
    assert_eq!(after.hidden, ["x"]);
}

#[test]
fn remove_property_leaves_calcs_and_chart() {
    let mut state = pair();
    let view = &mut state
        .pages
        .get_mut("db")
        .unwrap()
        .database
        .as_mut()
        .unwrap()
        .views[0];
    view.calcs = Some(BTreeMap::from([("proj".into(), "countAll".into())]));
    view.chart = Some(
        serde_json::from_value(json!({"kind":"bar","x":"proj","y":{"function":"countAll"}}))
            .unwrap(),
    );
    view.end_prop = Some("proj".into());
    let cmds = plan_remove_property(&state, "db", "proj", &mut no_ids, NOW).unwrap();
    let next = &set(&cmds[1]).1.views[0];
    assert_eq!(next.calcs, db(&state).views[0].calcs);
    assert_eq!(next.chart, db(&state).views[0].chart);
    assert_eq!(next.end_prop.as_deref(), Some("proj"));
}

fn copy_pair() -> WorkspaceState {
    let mut state = pair();
    let copied = db(&state).clone();
    insert_db(&mut state, "copy", copied);
    state
        .pages
        .get_mut("proj")
        .unwrap()
        .database
        .as_mut()
        .unwrap()
        .properties
        .push(relation("copyRev", "copy", Some("proj"), None));
    state
}

#[test]
fn remove_property_removes_only_the_reverse_of_this_database() {
    let state = copy_pair();
    for (id, expected) in [("db", ["budget", "copyRev"]), ("copy", ["budget", "tasks"])] {
        let cmds = plan_remove_property(&state, id, "proj", &mut no_ids, NOW).unwrap();
        assert_eq!(property_ids(set(&cmds[0]).1), expected);
        assert_eq!(set(&cmds[1]).0, id);
    }
}

#[test]
fn set_reverse_shown_off_in_a_copy_removes_only_the_copys_reverse() {
    let state = copy_pair();
    let p = &db(&state).properties[0];
    let cmds = plan_set_reverse_shown(
        &state,
        "copy",
        p,
        false,
        "Related to {title}",
        &mut no_ids,
        NOW,
    )
    .unwrap();
    assert_eq!(cmds.len(), 1);
    assert_eq!(property_ids(set(&cmds[0]).1), ["budget", "tasks"]);
}

#[test]
fn set_reverse_shown_adds_and_removes_the_reverse_property() {
    let mut state = pair();
    state.pages.get_mut("db").unwrap().title = " Tasks & More ".into();
    let p = db(&state).properties[0].clone();
    let remove = plan_set_reverse_shown(
        &state,
        "db",
        &p,
        false,
        "Related to {title}",
        &mut no_ids,
        NOW,
    )
    .unwrap();
    changes(&mut state, &remove);
    let add = plan_set_reverse_shown(
        &state,
        "db",
        &p,
        true,
        "Related to {title}",
        &mut ids(),
        NOW,
    )
    .unwrap();
    assert_eq!(add.len(), 1);
    let (_, updated) = set(&add[0]);
    let new = &updated.properties[1];
    assert_eq!(new.name, "Related to Tasks & More");
    assert_eq!(
        new.relation,
        Some(RelationDef {
            database: Some("db".into()),
            reverse_of: Some("proj".into()),
            limit: None
        })
    );
    assert_eq!(
        updated.views[0].properties.as_ref().unwrap().last(),
        Some(&new.id)
    );
    changes(&mut state, &add);
    assert_eq!(
        plan_set_reverse_shown(
            &state,
            "db",
            &p,
            true,
            "Related to {title}",
            &mut no_ids,
            NOW
        ),
        Some(vec![])
    );
}

fn links(result: Option<RelationPlan>) -> Vec<Command> {
    match result {
        Some(RelationPlan::Send(commands)) => commands,
        _ => panic!("link write unexpectedly refused"),
    }
}

fn list(xs: &[&str]) -> PropValue {
    PropValue::List(strings(xs))
}

#[test]
fn set_relation_link_writes_path_or_title_and_replaces_at_limit_one() {
    let mut state = pair();
    let p = db(&state).properties[0].clone();
    let path = links(plan_set_relation_link(
        &state, "db", "r", &p, "p1", true, NOW,
    ));
    assert_eq!(
        path,
        [set_properties(
            "r",
            "proj",
            list(&["Projects/p1/Alpha"]),
            NOW
        )]
    );
    changes(&mut state, &path);
    let title = links(plan_set_relation_link(
        &state, "db", "r", &p, "p3", true, NOW,
    ));
    assert_eq!(title, [set_properties("r", "proj", list(&["Beta"]), NOW)]);
}

#[test]
fn set_reverse_link_writes_the_forward_property_of_the_source_row() {
    let state = pair();
    let rev = &database_of(&state, "proj").unwrap().properties[1];
    let next = links(plan_set_reverse_link(&state, "p3", rev, "r", true, NOW));
    assert_eq!(next, [set_properties("r", "proj", list(&["Beta"]), NOW)]);
}

#[test]
fn set_reverse_link_off_clears_the_forward_link() {
    let mut state = pair();
    state
        .pages
        .get_mut("r")
        .unwrap()
        .properties
        .insert("proj".into(), list(&["Beta", "[[Beta|B]]"]));
    let rev = &database_of(&state, "proj").unwrap().properties[1];
    assert_eq!(
        links(plan_set_reverse_link(&state, "p3", rev, "r", false, NOW)),
        [set_properties("r", "proj", PropValue::Null, NOW)]
    );
}

#[test]
fn set_reverse_link_off_keeps_the_other_links() {
    let mut state = pair();
    state
        .pages
        .get_mut("r")
        .unwrap()
        .properties
        .insert("proj".into(), list(&["Beta", "[[Projects/p1/Alpha]]"]));
    let rev = &database_of(&state, "proj").unwrap().properties[1];
    assert_eq!(
        links(plan_set_reverse_link(&state, "p3", rev, "r", false, NOW)),
        [set_properties(
            "r",
            "proj",
            list(&["[[Projects/p1/Alpha]]"]),
            NOW
        )]
    );
}

#[test]
fn relation_link_limit_keeps_the_last_n() {
    let mut state = pair();
    let p = relation("proj", "proj", None, Some(2));
    state
        .pages
        .get_mut("r")
        .unwrap()
        .properties
        .insert("proj".into(), list(&["missing", "[[unknown]]"]));
    assert_eq!(
        links(plan_set_relation_link(
            &state, "db", "r", &p, "p3", true, NOW
        )),
        [set_properties(
            "r",
            "proj",
            list(&["[[unknown]]", "Beta"]),
            NOW
        )]
    );
}

#[test]
fn relation_link_already_linked_sends_nothing() {
    let mut state = pair();
    state
        .pages
        .get_mut("r")
        .unwrap()
        .properties
        .insert("proj".into(), PropValue::Text("[[Beta|B]]".into()));
    assert!(
        links(plan_set_relation_link(
            &state,
            "db",
            "r",
            &db(&state).properties[0],
            "p3",
            true,
            NOW
        ))
        .is_empty()
    );
}

#[test]
fn relation_link_remove_keeps_ambiguous() {
    let mut state = pair();
    state
        .pages
        .get_mut("r")
        .unwrap()
        .properties
        .insert("proj".into(), list(&["Alpha", "[[Projects/p1/Alpha|A]]"]));
    let p = &db(&state).properties[0];
    assert_eq!(
        links(plan_set_relation_link(
            &state, "db", "r", p, "p1", false, NOW
        )),
        [set_properties("r", "proj", list(&["Alpha"]), NOW)]
    );
}

#[test]
fn reverse_link_needs_the_forward_property() {
    let state = pair();
    let reverse = relation("tasks", "db", Some("missing"), None);
    assert!(plan_set_reverse_link(&state, "p3", &reverse, "r", true, NOW).is_none());
}

fn nesting() -> WorkspaceState {
    let mut state = self_pair();
    insert_page(&mut state, "child", "Child", Some("db"));
    insert_page(&mut state, "unrelated", "Other", Some("db"));
    state
        .pages
        .get_mut("child")
        .unwrap()
        .properties
        .insert("parent".into(), list(&["Row"]));
    state
}

#[test]
fn set_relation_link_refuses_a_sub_item_cycle() {
    let state = nesting();
    let p = &db(&state).properties[0];
    assert!(matches!(
        plan_set_relation_link(&state, "db", "r", p, "child", true, NOW),
        Some(RelationPlan::Refused(Refusal::SubItemCycle))
    ));
}

#[test]
fn set_relation_link_replaces_the_parent() {
    let state = nesting();
    let p = &db(&state).properties[0];
    assert_eq!(
        links(plan_set_relation_link(
            &state,
            "db",
            "child",
            p,
            "unrelated",
            true,
            NOW
        )),
        [set_properties("child", "parent", list(&["Other"]), NOW)]
    );
}

#[test]
fn set_reverse_link_refuses_a_sub_item_cycle() {
    let state = nesting();
    assert!(matches!(
        plan_set_reverse_link(&state, "child", &db(&state).properties[1], "r", true, NOW),
        Some(RelationPlan::Refused(Refusal::SubItemCycle))
    ));
}

#[test]
fn relation_link_cycle_is_refused_only_when_adding() {
    let state = nesting();
    let p = &db(&state).properties[0];
    assert!(matches!(
        plan_set_relation_link(&state, "db", "r", p, "r", true, NOW),
        Some(RelationPlan::Refused(Refusal::SubItemCycle))
    ));
    assert_eq!(
        links(plan_set_relation_link(
            &state, "db", "r", p, "child", false, NOW
        )),
        [set_properties("r", "parent", PropValue::Null, NOW)]
    );
}
