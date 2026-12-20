---
title: "Habit tracker"
icon: "✅"
kind: database
database:
  description: "A ten-minute walk after lunch is the goal. Shorter walks count too."
  properties:
    - {id: "day", name: "Day", type: "date", dateFormat: "MMM D, YYYY"}
    - {id: "minutes", name: "Minutes", type: "number"}
    - {id: "cue", name: "Cue", type: "select", options: [{id: "tea", name: "After tea", color: "green"}, {id: "lunch", name: "After lunch", color: "yellow"}, {id: "work", name: "After work", color: "purple"}]}
    - {id: "met", name: "Met goal", type: "formula", formula: "prop(\"Minutes\") >= 10", result: "checkbox"}
    - {id: "note", name: "What helped", type: "text"}
  views:
    - {id: "pace", name: "Walking minutes", type: "chart", chart: {kind: "calendar", x: "day", y: {function: "sum", property: "minutes"}, sort: "x", hideEmpty: true, scheme: "green"}}
    - {id: "week", name: "Recent walks", type: "table", properties: ["day", "minutes", "met", "cue", "note"], sorts: [{prop: "day", dir: "desc"}], filters: [{id: "f1", prop: "day", op: "gte", relative: "weekAgo"}, {id: "f2", prop: "day", op: "lte", relative: "today"}]}
    - {id: "log", name: "Daily notes", type: "calendar", dateProp: "day"}
    - {id: "short", name: "Short walks", type: "list", properties: ["day", "minutes", "note"], filters: [{id: "f1", prop: "minutes", op: "lt", value: 10}]}
---
