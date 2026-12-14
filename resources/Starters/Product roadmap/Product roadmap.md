---
title: "Product roadmap"
icon: "🗺️"
kind: database
database:
  description: "What you plan to build and when. Score impact and effort from 1 to 5 and the table ranks the ideas for you."
  properties:
    - {id: "status", name: "Status", type: "select", options: [{id: "backlog", name: "Backlog", color: "gray"}, {id: "planned", name: "Planned", color: "blue"}, {id: "in-progress", name: "In progress", color: "yellow"}, {id: "shipped", name: "Shipped", color: "green"}, {id: "paused", name: "Paused", color: "brown"}]}
    - {id: "quarter", name: "Quarter", type: "select", options: [{id: "q1", name: "Q1", color: "blue"}, {id: "q2", name: "Q2", color: "green"}, {id: "q3", name: "Q3", color: "orange"}, {id: "q4", name: "Q4", color: "purple"}]}
    - {id: "area", name: "Area", type: "multiSelect", options: [{id: "core", name: "Core", color: "blue"}, {id: "mobile", name: "Mobile", color: "green"}, {id: "growth", name: "Growth", color: "orange"}, {id: "platform", name: "Platform", color: "purple"}]}
    - {id: "impact", name: "Impact", type: "number", description: "1 (small) to 5 (large)."}
    - {id: "effort", name: "Effort", type: "number", description: "1 (a few days) to 5 (a quarter or more)."}
    - {id: "score", name: "Score", type: "formula", formula: "round(prop(\"Impact\") * 10 / max(prop(\"Effort\"), 1))", result: "number", description: "Impact times ten, divided by effort. Higher is a better bet."}
    - {id: "owner", name: "Owner", type: "text"}
    - {id: "release", name: "Target release", type: "date", dateFormat: "MMM D"}
  views:
    - {id: "status", name: "By status", type: "board", groupBy: "status", groupOrder: ["backlog", "planned", "in-progress", "shipped", "paused"], groupHidden: ["paused"], properties: ["quarter", "area", "score"]}
    - {id: "ranked", name: "Ranked", type: "table", filters: [{id: "f1", prop: "status", op: "isNot", value: "shipped"}], sorts: [{prop: "score", dir: "desc"}], properties: ["status", "quarter", "impact", "effort", "score", "owner"], frozen: 1}
    - {id: "quarter", name: "By quarter", type: "board", groupBy: "quarter", groupOrder: ["q1", "q2", "q3", "q4"], properties: ["status", "owner"]}
    - {id: "calendar", name: "Release calendar", type: "calendar", dateProp: "release"}
---
