---
title: "Bug tracker"
icon: "🐛"
kind: database
database:
  description: "Report, triage and fix. \"Open days\" counts from the day a bug was reported to today."
  properties:
    - {id: "status", name: "Status", type: "select", options: [{id: "new", name: "New", color: "gray"}, {id: "triaged", name: "Triaged", color: "blue"}, {id: "in-progress", name: "In progress", color: "yellow"}, {id: "in-review", name: "In review", color: "purple"}, {id: "fixed", name: "Fixed", color: "green"}, {id: "won-t-fix", name: "Won't fix", color: "brown"}]}
    - {id: "severity", name: "Severity", type: "select", options: [{id: "critical", name: "Critical", color: "red"}, {id: "high", name: "High", color: "orange"}, {id: "medium", name: "Medium", color: "yellow"}, {id: "low", name: "Low", color: "gray"}]}
    - {id: "area", name: "Area", type: "select", options: [{id: "frontend", name: "Frontend", color: "blue"}, {id: "backend", name: "Backend", color: "purple"}, {id: "mobile", name: "Mobile", color: "green"}, {id: "docs", name: "Docs", color: "gray"}]}
    - {id: "reported", name: "Reported", type: "date", dateFormat: "MMM D"}
    - {id: "assignee", name: "Assignee", type: "text"}
    - {id: "repro", name: "Reproducible", type: "checkbox"}
    - {id: "version", name: "Found in", type: "text"}
    - {id: "open", name: "Open days", type: "formula", formula: "dateBetween(today(), prop(\"Reported\"), \"days\")", result: "number", description: "Days since the bug was reported."}
  views:
    - {id: "status", name: "Board", type: "board", groupBy: "status", groupOrder: ["new", "triaged", "in-progress", "in-review", "fixed", "won-t-fix"], groupHidden: ["won-t-fix"], properties: ["severity", "area", "assignee"]}
    - {id: "open", name: "Open bugs", type: "table", filters: [{id: "f1", prop: "status", op: "isNot", value: "fixed"}, {id: "f2", prop: "status", op: "isNot", value: "won-t-fix"}], sorts: [{prop: "severity", dir: "asc"}, {prop: "reported", dir: "asc"}], properties: ["status", "severity", "area", "assignee", "open"], frozen: 1}
    - {id: "critical", name: "Critical and high", type: "table", filterMode: "or", filters: [{id: "f1", prop: "severity", op: "is", value: "critical"}, {id: "f2", prop: "severity", op: "is", value: "high"}], sorts: [{prop: "reported", dir: "asc"}], properties: ["status", "severity", "assignee", "open"]}
    - {id: "calendar", name: "Reported on", type: "calendar", dateProp: "reported"}
---
