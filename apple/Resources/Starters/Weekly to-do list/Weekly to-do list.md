---
title: "Weekly to-do list"
icon: "📋"
kind: database
database:
  description: "Tasks for the week. Drag a task to another day on the board, or tick it off in the list."
  properties:
    - {id: "day", name: "Day", type: "select", options: [{id: "monday", name: "Monday", color: "blue"}, {id: "tuesday", name: "Tuesday", color: "green"}, {id: "wednesday", name: "Wednesday", color: "yellow"}, {id: "thursday", name: "Thursday", color: "orange"}, {id: "friday", name: "Friday", color: "pink"}, {id: "saturday", name: "Saturday", color: "purple"}, {id: "sunday", name: "Sunday", color: "gray"}]}
    - {id: "priority", name: "Priority", type: "select", options: [{id: "high", name: "High", color: "red"}, {id: "medium", name: "Medium", color: "yellow"}, {id: "low", name: "Low", color: "gray"}]}
    - {id: "done", name: "Done", type: "checkbox"}
    - {id: "estimate", name: "Minutes", type: "number", description: "How long you expect it to take."}
    - {id: "notes", name: "Notes", type: "text"}
  views:
    - {id: "week", name: "By day", type: "board", groupBy: "day", groupOrder: ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"], properties: ["priority", "estimate"]}
    - {id: "open", name: "Still to do", type: "list", filters: [{id: "f1", prop: "done", op: "unchecked"}], sorts: [{prop: "priority", dir: "asc"}], properties: ["day", "priority"]}
    - {id: "all", name: "All tasks", type: "table", sorts: [{prop: "day", dir: "asc"}], properties: ["day", "priority", "done", "estimate", "notes"], frozen: 1}
---
