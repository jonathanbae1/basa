---
title: "Goal tracker"
icon: "🎯"
kind: database
database:
  description: "Goals you are working on. Set a target date, write the key results, and move the progress bar as you go."
  properties:
    - {id: "status", name: "Status", type: "select", options: [{id: "not-started", name: "Not started", color: "gray"}, {id: "in-progress", name: "In progress", color: "blue"}, {id: "at-risk", name: "At risk", color: "orange"}, {id: "achieved", name: "Achieved", color: "green"}, {id: "dropped", name: "Dropped", color: "brown"}]}
    - {id: "area", name: "Area", type: "select", options: [{id: "health", name: "Health", color: "green"}, {id: "career", name: "Career", color: "blue"}, {id: "money", name: "Money", color: "yellow"}, {id: "learning", name: "Learning", color: "purple"}, {id: "relationships", name: "Relationships", color: "pink"}]}
    - {id: "target", name: "Target date", type: "date", dateFormat: "MMM D, YYYY"}
    - {id: "progress", name: "Progress", type: "number", display: "bar", max: 100, description: "Percent of the key results that are done."}
    - {id: "daysLeft", name: "Days left", type: "formula", formula: "if(empty(prop(\"Target date\")), 0, dateBetween(prop(\"Target date\"), today(), \"days\"))", result: "number", description: "Days from today to the target date; negative once it has passed."}
    - {id: "why", name: "Why it matters", type: "text"}
  views:
    - {id: "status", name: "By status", type: "board", groupBy: "status", groupOrder: ["not-started", "in-progress", "at-risk", "achieved", "dropped"], groupHidden: ["dropped"], properties: ["area", "progress", "target"]}
    - {id: "all", name: "All goals", type: "table", sorts: [{prop: "target", dir: "asc"}], properties: ["status", "area", "target", "daysLeft", "progress"], frozen: 1}
    - {id: "active", name: "Active", type: "table", filters: [{id: "f1", prop: "status", op: "is", value: "in-progress"}], sorts: [{prop: "target", dir: "asc"}], properties: ["area", "progress", "daysLeft", "why"], wrap: true}
    - {id: "calendar", name: "Calendar", type: "calendar", dateProp: "target"}
---
