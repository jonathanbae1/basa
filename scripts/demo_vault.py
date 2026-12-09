"""Writes the demo vault the README's screenflows are recorded on. Every name and number in it is invented.

Usage: python3 scripts/demo_vault.py <empty folder>
"""
import json
import os
import sys

STATUS = [("Applied", "blue"), ("Screen", "purple"), ("Interview", "orange"), ("Offer", "green"), ("Rejected", "red")]
MARKET = [("Remote", "gray"), ("Seoul", "pink"), ("Europe", "yellow")]

# company, role, status, market, applied, decision, fit
ROWS = [
    ("Acme Robotics", "Product Marketing Manager", "Interview", "Seoul", "2026-11-03", "2026-11-27", 82),
    ("Northwind Labs", "Growth Marketer", "Applied", "Remote", "2026-11-10", "2026-12-05", 74),
    ("Globex", "Field Marketing Manager", "Rejected", "Europe", "2026-11-02", "2026-11-13", 61),
    ("Initech", "Lifecycle Marketing Lead", "Screen", "Remote", "2026-11-05", "2026-11-24", 69),
    ("Umbrella Analytics", "B2B Marketing Manager", "Offer", "Seoul", "2026-11-04", "2026-11-18", 88),
    ("Hooli", "Content Strategist", "Rejected", "Remote", "2026-11-06", "2026-11-16", 57),
    ("Stark Studio", "Brand Marketing Manager", "Interview", "Seoul", "2026-11-09", "2026-12-10", 79),
    ("Wayne Logistics", "Partnerships Manager", "Applied", "Europe", "2026-11-14", "2026-12-18", 66),
]


def select(pid, name, options):
    return {"id": pid, "name": name, "type": "select",
            "options": [{"id": f"{pid}-{n.lower()}", "name": n, "color": c} for n, c in options]}


DATABASE = {
    "description": "Every application, from first contact to decision.",
    "properties": [
        {"id": "role", "name": "Role", "type": "text"},
        select("status", "Status", STATUS),
        select("market", "Market", MARKET),
        {"id": "applied", "name": "Applied", "type": "date", "dateFormat": "MMM D"},
        {"id": "decision", "name": "Decision", "type": "date", "dateFormat": "MMM D"},
        {"id": "fit", "name": "Fit", "type": "number"},
    ],
    "views": [
        {"id": "all", "name": "All", "type": "table", "properties": ["status", "fit", "applied"],
         "calcs": {"fit": "average", "title": "countAll"}},
        {"id": "pipeline", "name": "Pipeline", "type": "board", "groupBy": "status"},
        {"id": "by-status", "name": "By status", "type": "chart",
         "chart": {"kind": "column", "x": "status", "y": {"function": "countAll"}, "sort": "x"}},
        {"id": "timeline", "name": "Timeline", "type": "timeline", "dateProp": "applied", "endProp": "decision",
         "zoom": "month"},
    ],
}


def page(path, body, front):
    lines = ["---"] + [f"{key}: {json.dumps(value, ensure_ascii=False)}" for key, value in front.items()] + ["---"]
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as f:
        f.write("\n".join(lines) + "\n" + body)


def sankey():
    """A three-column funnel drawn as SVG: applications, first decision, outcome."""
    # short enough that the page's Open button under the frame stays above the fold of the recorded window
    width, height = 1500, 300
    nodes = {  # name: (column, top, height)
        "Applied 48": (0, 20, 240), "Screen 15": (1, 10, 75), "No reply 21": (1, 100, 105),
        "Rejected at CV 12": (1, 220, 60), "Interview 8": (2, 5, 40), "Rejected 5": (2, 62, 25),
        "Waiting 2": (2, 104, 10), "Offer 1": (2, 132, 5),
    }
    links = [("Applied 48", "Screen 15", 75), ("Applied 48", "No reply 21", 105), ("Applied 48", "Rejected at CV 12", 60),
             ("Screen 15", "Interview 8", 40), ("Screen 15", "Rejected 5", 25), ("Screen 15", "Waiting 2", 10),
             ("Interview 8", "Offer 1", 5)]
    colors = ["#7c5cff", "#2f9e8f", "#e07a5f", "#c44d58", "#3d84d6", "#c44d58", "#a0a0a0", "#3aa655"]
    x_of = {0: 60, 1: 660, 2: 1260}
    out_used, in_used, paths, rects = {}, {}, [], []
    for source, target, size in links:
        sc, st, _ = nodes[source]
        tc, tt, _ = nodes[target]
        y0 = st + out_used.get(source, 0) + size / 2
        y1 = tt + in_used.get(target, 0) + size / 2
        out_used[source] = out_used.get(source, 0) + size
        in_used[target] = in_used.get(target, 0) + size
        x0, x1 = x_of[sc] + 24, x_of[tc]
        mid = (x0 + x1) / 2
        paths.append(f'<path d="M{x0},{y0} C{mid},{y0} {mid},{y1} {x1},{y1}" stroke="#7c5cff" stroke-opacity="0.25" '
                     f'stroke-width="{size}" fill="none"/>')
    for (name, (col, top, size)), color in zip(nodes.items(), colors):
        x, h = x_of[col], max(size, 6)
        rects.append(f'<rect x="{x}" y="{top}" width="24" height="{h}" rx="3" fill="{color}"/>'
                     f'<text x="{x + 32}" y="{top + h / 2 + 5}">{name}</text>')
    return f"""<!doctype html>
<html><head><meta charset="utf-8"><title>Application funnel</title>
<style>
  body {{ margin: 0; font: 15px -apple-system, system-ui, sans-serif; color: #222; background: #fbfaf7; }}
  header {{ padding: 20px 28px 0; }} h1 {{ font-size: 20px; margin: 0 0 4px; }} p {{ margin: 0; color: #666; }}
  .cards {{ display: flex; gap: 14px; padding: 16px 28px; }}
  .card {{ background: #fff; border: 1px solid #e6e2da; border-radius: 10px; padding: 10px 16px; min-width: 150px; }}
  .card b {{ display: block; font-size: 22px; }}
  svg {{ display: block; margin: 0 28px 24px; }} text {{ font-size: 14px; fill: #333; }}
</style></head>
<body>
<header><h1>Application funnel</h1><p>48 applications · invented data for the README</p></header>
<div class="cards"><div class="card">Screen rate<b>31%</b></div><div class="card">Interview rate<b>17%</b></div>
<div class="card">Offers<b>1</b></div><div class="card">Median reply<b>9 days</b></div></div>
<svg width="{width}" height="{height}" viewBox="0 0 {width} {height}">{''.join(paths)}{''.join(rects)}</svg>
</body></html>
"""


def main(root):
    if os.path.exists(root) and os.listdir(root):
        sys.exit(f"{root} is not empty")
    j = lambda *p: os.path.join(root, *p)
    page(j("Welcome.md"), """Basa keeps every page as a Markdown file in this folder. Open them in any editor; the app edits them as blocks.

> [!tip] Start here
> [[Job Search]] is a database with four views. [[Weekly Plan]] has this week's tasks. [[Reports/Funnel|Funnel]] shows an HTML dashboard.

![[Job Search]]

| Area | Page |
|---|---|
| Work | [[Job Search]], [[Reports]] |
| Life | [[Weekly Plan]] |
| Old | [[Archive]] |
""", {"icon": "👋", "id": "demoWelcomePage01", "tags": ["start"]})
    page(j("Weekly Plan.md"), """## This week

- [ ] Prepare the Acme Robotics interview 📅 2026-11-20 #jobs
- [ ] Send the Umbrella Analytics offer questions 📅 2026-11-21 #jobs
- [ ] Follow up with Northwind Labs 📅 2026-11-24 #jobs
- [ ] Water the plants #home
- [x] Update the [[Reports/Funnel|funnel]]

Linked: [[Job Search]], [[Welcome]]
""", {"icon": "🗓️", "id": "demoWeeklyPlan001"})
    page(j("Job Search.md"), "Applications are rows; each row is a page in `Job Search/`.\n",
         {"icon": "💼", "id": "demoJobSearch0001", "kind": "database", "database": DATABASE})
    for i, (company, role, status, market, applied, decision, fit) in enumerate(ROWS):
        page(j("Job Search", f"{company}.md"),
             f"Notes on the {role} role at {company}.\n\n- Met: recruiter call\n- Next: see [[Weekly Plan]]\n",
             {"id": f"demoRow{i:02d}", "Role": role, "Status": status, "Market": market,
              "Applied": applied, "Decision": decision, "Fit": fit})
    page(j("Reports.md"), "Dashboards an agent writes after each update.\n", {"icon": "📊", "id": "demoReports000001"})
    page(j("Reports", "Funnel.md"), """The funnel as of November 19. Data from [[Job Search]].

[funnel.html](../attachments/funnel.html)
""", {"id": "demoFunnelPage001"})
    page(j("Archive.md"), "Finished projects, kept for reference.\n", {"icon": "🗄️", "id": "demoArchive000001"})
    steps = ["Write the outline", "Record the voice-over", "Cut the first edit", "Colour grade", "Add captions",
             "Design the thumbnail", "Write the description", "Schedule the upload"]
    videos = ["Ten days without sugar", "A week like Picasso", "Learning five languages"]
    body = "".join(f"## {v}\n\n" + "".join(f"- [ ] {s}\n" for s in steps) + "\n" for v in videos)
    page(j("Archive", "2021 Video Checklists.md"), body, {"id": "demoVideoList0001"})
    os.makedirs(j("attachments"), exist_ok=True)
    with open(j("attachments", "funnel.html"), "w", encoding="utf-8") as f:
        f.write(sankey())


if __name__ == "__main__":
    main(sys.argv[1])
