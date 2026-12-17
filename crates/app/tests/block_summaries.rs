//! Display blocks read as one-line summaries: in `read_page` blocks and in search excerpts.
mod support;

use serde_json::json;
use support::TestVault;

const PAGE: &[u8] = b"---\nid: aaaa\n---\n# Report\n\nSizes in megabytes.\n\n```chart\ntype: bar\ntitle: Installed size\ndata: [{label: Linear, value: 66}, {label: Notion, value: 259.1}]\n```\n";
const CHART: &str = "Bar chart: Installed size, 2 points, highest Notion (259.1)";

fn vault(label: &str) -> TestVault {
    TestVault::with_files(label, &[("Report.md", PAGE)])
}

#[test]
fn read_page_gives_a_summary_to_a_display_block_only() {
    let v = vault("summary-read");
    let from_cli = v.cli().read_blocks("Report.md");
    let from_mcp = v.mcp("claude").call(
        "read_page",
        json!({"page": "Report.md", "format": "blocks"}),
    );
    for reply in [&from_cli, &from_mcp] {
        let blocks = reply.get("/blocks").as_array().unwrap();
        let summaries: Vec<_> = blocks.iter().map(|b| b.get("summary")).collect();
        assert_eq!(summaries.len(), 3);
        assert_eq!(&summaries[..2], [None, None]);
        assert_eq!(summaries[2], Some(&json!(CHART)));
    }
}

#[test]
fn a_search_hit_inside_a_chart_shows_the_summary() {
    let v = vault("summary-search");
    let from_cli = v.cli().run(&["search", "linear"]);
    let from_mcp = v
        .mcp("claude")
        .call("search_pages", json!({"query": "linear"}));
    for reply in [&from_cli, &from_mcp] {
        assert_eq!(
            reply.get("/results/0/snippets"),
            &json!([{"before": CHART, "match": "", "after": ""}])
        );
        assert_eq!(reply.get("/results/0/best_block/snippet"), CHART);
    }
}
