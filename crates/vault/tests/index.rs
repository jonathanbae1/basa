mod support;
use basa_core::{
    graph::{GraphOptions, build_graph},
    links::{backlinks_to, links_in_doc},
    search::search_workspace,
    tags::tags_of,
};
use serde_json::json;
use std::collections::BTreeMap;
#[test]
fn index_links_backlinks_tags_graph_search() {
    let temp = support::Temp::new("index-known");
    // Search ranks equal-score pages by update time. Git does not keep mtimes, so the test sets
    // Journal newer than Beacon and Beacon newer than Field.
    for (path, seconds) in [
        ("Atlas/Field.md", 1_000),
        ("Beacon.md", 2_000),
        ("Journal.md", 3_000),
    ] {
        let file = std::fs::File::options()
            .write(true)
            .open(temp.root.join(path))
            .unwrap();
        file.set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(seconds))
            .unwrap();
    }
    let vault = temp.open();
    let state = &vault.index().state;
    let mut links = BTreeMap::new();
    let mut backlinks = BTreeMap::new();
    let mut tags: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in state.pages.values() {
        let mut outgoing: Vec<_> = state
            .docs
            .get(&p.id)
            .map(|d| {
                links_in_doc(d)
                    .into_iter()
                    .map(|l| support::path_for(state, &l.target_id).to_owned())
                    .collect()
            })
            .unwrap_or_default();
        outgoing.sort();
        outgoing.dedup();
        links.insert(p.path.clone(), outgoing);
        let mut incoming: Vec<_> = backlinks_to(state, &p.id)
            .into_iter()
            .map(|b| b.source.path.clone())
            .collect();
        incoming.sort();
        incoming.dedup();
        backlinks.insert(p.path.clone(), incoming);
        for tag in tags_of(p, state.docs.get(&p.id)) {
            tags.entry(tag).or_default().push(p.path.clone());
        }
    }
    for paths in tags.values_mut() {
        paths.sort();
        paths.dedup();
    }
    for (name, value) in [
        ("links.json", json!(links)),
        ("backlinks.json", json!(backlinks)),
        ("tags.json", json!(tags)),
    ] {
        assert_eq!(
            value,
            support::expected("index-known", name),
            "{name} differs"
        );
    }
    let expected = support::expected("index-known", "graph.json");
    for (orphans, key) in [(true, "orphans_true"), (false, "orphans_false")] {
        let graph = build_graph(
            state,
            &GraphOptions {
                orphans,
                ..Default::default()
            },
        );
        let mut nodes: Vec<_> = graph
            .nodes
            .iter()
            .map(|n| support::path_for(state, &n.id).to_owned())
            .collect();
        nodes.sort();
        let mut edges: Vec<_> = graph
            .links
            .iter()
            .map(|l| {
                (
                    support::path_for(state, &l.source).to_owned(),
                    support::path_for(state, &l.target).to_owned(),
                )
            })
            .collect();
        edges.sort();
        let value = json!({"nodes":nodes,"links":edges.into_iter().map(|(source,target)|json!({"source":source,"target":target})).collect::<Vec<_>>()});
        assert_eq!(value, expected[key], "graph {key} differs");
    }
    let expected = support::expected("index-known", "search.json");
    for (query, result) in expected.as_object().unwrap() {
        let paths: Vec<_> = search_workspace(state, query, 100, 1, 0.0)
            .into_iter()
            .map(|r| r.page.path.clone())
            .collect();
        assert_eq!(json!(paths), *result, "search {query:?} differs");
    }
}
