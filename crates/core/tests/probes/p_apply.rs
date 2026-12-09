include!("common_read.rs.inc");
#[allow(unused)]
fn unused() {
    let _ = (json!(1), Value::Null, 1 as usize);
}
fn main() {
    fn ap(label: &str, text: &str, base: &str, pre: impl Fn(&mut PageMeta)) {
        let r = read_page_text(text);
        let mut m = PageMeta::new("pid".into(), Some("parent".into()), "A/B.md".into());
        m.title = base.to_string();
        pre(&mut m);
        let before = serde_json::to_value(&m).unwrap();
        r.apply_to(&mut m, base);
        let after = serde_json::to_value(&m).unwrap();
        let mut diff = serde_json::Map::new();
        for (k, v) in after.as_object().unwrap() {
            if before.get(k) != Some(v) {
                diff.insert(
                    k.clone(),
                    json!({"before": before.get(k).cloned().unwrap_or(Value::Null), "after": v}),
                );
            }
        }
        println!(
            "## {label}: base={base:?}\n   changed: {}",
            serde_json::to_string(&Value::Object(diff)).unwrap()
        );
    }
    ap("empty file", "", "Note", |_| {});
    ap("title set", "---\ntitle: T\n---\n", "Note", |_| {});
    ap(
        "title none: file base",
        "---\nicon: x\n---\n",
        "Note",
        |_| {},
    );
    ap(
        "title empty falls back to base",
        "---\ntitle: \"\"\n---\n",
        "Note",
        |_| {},
    );
    ap("base empty -> Untitled?", "", "", |_| {});
    ap("base empty with fm", "---\nicon: x\n---\n", "", |_| {});
    ap(
        "base is a date and daily",
        "---\nkind: journal\n---\n",
        "2026-03-04",
        |_| {},
    );
    ap(
        "base is date, no kind",
        "---\nicon: x\n---\n",
        "2026-03-04",
        |_| {},
    );
    ap(
        "base date-like invalid",
        "---\nkind: journal\n---\n",
        "2026-13-04",
        |_| {},
    );
    ap(
        "kind journal, base 2026-02-31",
        "---\nkind: journal\n---\n",
        "2026-02-31",
        |_| {},
    );
    ap(
        "kind journal, base not a date",
        "---\nkind: journal\n---\n",
        "Weekly",
        |_| {},
    );
    ap(
        "kind journal title explicit and date base",
        "---\nkind: journal\ntitle: Mine\n---\n",
        "2026-03-04",
        |_| {},
    );
    ap(
        "kind templates",
        "---\nkind: templates\n---\n",
        "Templates",
        |_| {},
    );
    ap(
        "kind database + db",
        "---\nkind: database\ndatabase:\n  properties: []\n  views: []\n---\n",
        "DB",
        |_| {},
    );
    ap(
        "kind database no db",
        "---\nkind: database\n---\n",
        "DB",
        |_| {},
    );
    ap(
        "kind canvas preset",
        "---\nkind: journal\n---\n",
        "X",
        |m| m.kind = PageKind::Canvas,
    );
    ap(
        "kind canvas stays w/o kind",
        "---\nicon: a\n---\n",
        "X",
        |m| m.kind = PageKind::Canvas,
    );
    ap(
        "kind none keeps preset kind",
        "---\nicon: a\n---\n",
        "X",
        |m| m.kind = PageKind::Database,
    );
    ap(
        "icon cover tags",
        "---\nicon: 📚\ncover: a.png\ntags: [x, y]\n---\n",
        "N",
        |_| {},
    );
    ap(
        "icon none resets preset?",
        "---\ntitle: T\n---\n",
        "N",
        |m| {
            m.icon = Some("keep".into());
            m.cover = Some("c".into());
            m.tags = vec!["t".into()];
        },
    );
    ap(
        "id/order/fav/hide",
        "---\nid: abc\norder: i\nfavorite: j\nhideTasks: true\n---\n",
        "N",
        |_| {},
    );
    ap(
        "id does not change meta.id",
        "---\nid: abc\n---\n",
        "N",
        |_| {},
    );
    ap("fav absent resets?", "---\ntitle: T\n---\n", "N", |m| {
        m.favorite = true;
        m.favorite_key = Some("k".into());
        m.hide_tasks = true;
        m.order_key = Some("o".into());
    });
    ap("extra", "---\nfoo: 1\nbar: [a]\n---\n", "N", |_| {});
    ap("extra resets preset?", "---\ntitle: T\n---\n", "N", |m| {
        m.extra.insert("old".into(), json!(1));
    });
    ap(
        "properties untouched",
        "---\nstatus: Done\n---\n",
        "N",
        |m| {
            m.properties.insert("p".into(), PropValue::Text("v".into()));
        },
    );
    ap("error read", "---\na: [1\n---\nbody", "N", |_| {});
    ap(
        "title multi-line",
        "---\ntitle: \"a\\nb\"\n---\n",
        "N",
        |_| {},
    );
    ap(
        "daily date preset",
        "---\nkind: journal\n---\n",
        "2026-03-04",
        |m| m.daily_date = Some("zzz".into()),
    );
    ap(
        "encrypted/cover/trashed untouched",
        "---\nicon: a\n---\n",
        "N",
        |m| {
            m.encrypted = true;
            m.trashed_at = Some(5.0);
            m.archived_at = Some(6.0);
            m.last_opened_at = Some(7.0);
            m.created_at = 8.0;
            m.updated_at = 9.0;
            m.order = 3.0;
            m.parent_id = Some("pp".into());
            m.path = "Z.md".into();
        },
    );
    println!("## implied_title");
    for (b, d) in [
        ("Note", None),
        ("", None),
        ("  x  ", None),
        ("2026-03-04", Some("2026-03-04")),
        ("2026-03-04", None),
        ("Weekly", Some("2026-03-04")),
        ("", Some("2026-03-04")),
        ("a\nb", None),
        ("Note", Some("not a date")),
    ] {
        println!("implied_title({b:?}, {d:?}) = {:?}", implied_title(b, d));
    }
}
