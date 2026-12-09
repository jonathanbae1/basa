---
title: "Daily journal"
icon: "📔"
kind: database
database:
  description: "A page for every day. Rate your mood and energy, then write as much or as little as you like."
  properties:
    - {id: "date", name: "Date", type: "date", dateFormat: "ddd, MMM D"}
    - {id: "mood", name: "Mood", type: "select", options: [{id: "great", name: "Great", color: "green"}, {id: "good", name: "Good", color: "blue"}, {id: "okay", name: "Okay", color: "yellow"}, {id: "low", name: "Low", color: "orange"}, {id: "rough", name: "Rough", color: "red"}]}
    - {id: "energy", name: "Energy", type: "number", max: 5, description: "From 1 (drained) to 5 (full of energy)."}
    - {id: "themes", name: "Themes", type: "multiSelect", options: [{id: "work", name: "Work", color: "blue"}, {id: "family", name: "Family", color: "pink"}, {id: "health", name: "Health", color: "green"}, {id: "learning", name: "Learning", color: "purple"}, {id: "travel", name: "Travel", color: "orange"}]}
    - {id: "highlight", name: "Highlight", type: "text"}
    - {id: "written", name: "Written", type: "created", dateFormat: "MMM D, HH:mm"}
  views:
    - {id: "calendar", name: "Calendar", type: "calendar", dateProp: "date"}
    - {id: "recent", name: "Last month", type: "list", filters: [{id: "f1", prop: "date", op: "gte", relative: "monthAgo"}], sorts: [{prop: "date", dir: "desc"}], properties: ["mood", "energy"]}
    - {id: "moods", name: "By mood", type: "board", groupBy: "mood", groupOrder: ["great", "good", "okay", "low", "rough"], properties: ["date", "energy"]}
    - {id: "all", name: "All entries", type: "table", sorts: [{prop: "date", dir: "desc"}], properties: ["date", "mood", "energy", "themes", "highlight", "written"]}
---
