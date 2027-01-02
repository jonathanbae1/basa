---
title: "Roadmap"
icon: "🗺️"
id: "roadmap"
kind: database
database:
  description: "One card per piece of work. Items keep their IDs, sit under an epic and wait for what blocks them."
  subItems: "parent"
  dependencies: "blocked"
  properties:
    - {id: "key", name: "Item ID", type: "id", prefix: "RM"}
    - {id: "status", name: "Status", type: "select", options: [{id: "backlog", name: "Backlog", color: "gray"}, {id: "next", name: "Next", color: "blue"}, {id: "doing", name: "In progress", color: "purple"}, {id: "done", name: "Done", color: "green"}]}
    - {id: "area", name: "Area", type: "select", options: [{id: "app", name: "App", color: "orange"}, {id: "sync", name: "Sync", color: "blue"}, {id: "launch", name: "Launch", color: "pink"}]}
    - {id: "priority", name: "Priority", type: "select", options: [{id: "high", name: "High", color: "red"}, {id: "medium", name: "Medium", color: "yellow"}, {id: "low", name: "Low", color: "gray"}]}
    - {id: "start", name: "Start", type: "date", dateFormat: "MMM D"}
    - {id: "due", name: "Due", type: "date", dateFormat: "MMM D"}
    - {id: "parent", name: "Parent item", type: "relation", relation: {database: "roadmap", limit: 1}}
    - {id: "children", name: "Sub-items", type: "relation", relation: {database: "roadmap", reverseOf: "parent"}}
    - {id: "blocked", name: "Blocked by", type: "relation", relation: {database: "roadmap"}}
    - {id: "blocking", name: "Blocking", type: "relation", relation: {database: "roadmap", reverseOf: "blocked"}}
  views:
    - {id: "board", name: "Board", type: "board", properties: ["key", "priority", "due"], groupBy: "status", groupOrder: ["backlog", "next", "doing", "done"], subGroupBy: "area"}
    - {id: "timeline", name: "Timeline", type: "timeline", properties: ["key", "status"], dateProp: "start", endProp: "due", zoom: "week"}
    - {id: "items", name: "All items", type: "table", properties: ["key", "status", "area", "priority", "start", "due", "blocked"], sorts: [{prop: "key", dir: "asc"}]}
    - {id: "next", name: "Next up", type: "list", properties: ["key", "priority", "due"], filters: [{id: "f1", prop: "status", op: "is", value: "next"}], sorts: [{prop: "due", dir: "asc"}]}
---
