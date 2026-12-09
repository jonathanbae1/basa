use crate::{
    links::links_in_doc,
    model::WorkspaceState,
    tags::tags_of,
    tree::{active_pages, ancestry, effective_parent},
    vault_paths::is_page_file,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GraphNodeKind {
    Page,
    Tag,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GraphLinkKind {
    Link,
    Child,
    Tag,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphNode {
    pub id: String,
    pub label: String,
    pub kind: GraphNodeKind,
    pub page_id: Option<String>,
    pub degree: usize,
    pub group: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphLink {
    pub source: String,
    pub target: String,
    pub kind: GraphLinkKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphOptions {
    pub orphans: bool,
    pub tags: bool,
    pub hierarchy: bool,
    pub focus: Option<String>,
    pub depth: usize,
}

/// The initial graph shows every page, without supplemental edges or a local focus.
impl Default for GraphOptions {
    fn default() -> Self {
        Self {
            depth: 1,
            focus: None,
            hierarchy: false,
            tags: false,
            orphans: true,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Graph {
    pub nodes: Vec<GraphNode>,
    pub links: Vec<GraphLink>,
}

#[derive(Default)]
struct Edges {
    visited: HashSet<(usize, usize)>,
    ordered: Vec<(usize, usize, GraphLinkKind)>,
}

impl Edges {
    fn add(&mut self, nodes: &mut [GraphNode], source: usize, target: usize, kind: GraphLinkKind) {
        if source != target
            && self
                .visited
                .insert((source.min(target), source.max(target)))
        {
            nodes[source].degree += 1;
            nodes[target].degree += 1;
            self.ordered.push((source, target, kind));
        }
    }

    fn neighborhood(&self, count: usize, start: usize, depth: usize) -> Vec<bool> {
        let mut visible = vec![false; count];
        visible[start] = true;
        for _ in 0..depth.max(1) {
            let mut changed = false;
            // Later edges in the same pass can extend from nodes reached by earlier edges.
            for &(a, b, _) in &self.ordered {
                if visible[a] != visible[b] {
                    visible[a] = true;
                    visible[b] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        visible
    }
}

pub fn build_graph(state: &WorkspaceState, options: &GraphOptions) -> Graph {
    let pages = active_pages(&state.pages);
    let page_indices: HashMap<_, _> = pages
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id.as_str(), i))
        .collect();
    let mut nodes: Vec<_> = pages
        .iter()
        .map(|page| GraphNode {
            id: page.id.clone(),
            label: page.display_title().to_owned(),
            kind: GraphNodeKind::Page,
            page_id: Some(page.id.clone()),
            degree: 0,
            group: ancestry(&state.pages, &page.id)
                .last()
                .unwrap_or(page)
                .id
                .clone(),
        })
        .collect();
    let mut tag_indices = HashMap::new();
    let mut edges = Edges::default();
    for (i, page) in pages.into_iter().enumerate() {
        let doc = state.docs.get(&page.id);
        if let Some(doc) = doc {
            for link in links_in_doc(doc) {
                if let Some(&target) = page_indices.get(link.target_id.as_str()) {
                    edges.add(&mut nodes, i, target, GraphLinkKind::Link);
                }
            }
        }
        if options.hierarchy
            && is_page_file(&page.path)
            && let Some(&parent) =
                effective_parent(&state.pages, page).and_then(|id| page_indices.get(id.as_str()))
        {
            edges.add(&mut nodes, parent, i, GraphLinkKind::Child);
        }
        if options.tags {
            for tag in tags_of(page, doc) {
                let id = format!("#{}", tag.to_lowercase());
                let target = if let Some(&index) = page_indices.get(id.as_str()) {
                    index
                } else {
                    *tag_indices.entry(id.clone()).or_insert_with(|| {
                        let index = nodes.len();
                        nodes.push(GraphNode {
                            group: id.clone(),
                            id,
                            label: format!("#{tag}"),
                            kind: GraphNodeKind::Tag,
                            page_id: None,
                            degree: 0,
                        });
                        index
                    })
                };
                edges.add(&mut nodes, i, target, GraphLinkKind::Tag);
            }
        }
    }
    let focus = options
        .focus
        .as_deref()
        .and_then(|id| page_indices.get(id).or_else(|| tag_indices.get(id)))
        .copied();
    let keep: Vec<_> = match focus {
        Some(start) => edges.neighborhood(nodes.len(), start, options.depth),
        None => nodes
            .iter()
            .map(|node| options.orphans || node.degree != 0)
            .collect(),
    };
    let links = edges
        .ordered
        .into_iter()
        .filter(|(source, target, _)| keep[*source] && keep[*target])
        .map(|(source, target, kind)| GraphLink {
            source: nodes[source].id.clone(),
            target: nodes[target].id.clone(),
            kind,
        })
        .collect();
    let nodes = nodes
        .into_iter()
        .zip(keep)
        .filter_map(|(node, keep)| keep.then_some(node))
        .collect();
    Graph { nodes, links }
}
