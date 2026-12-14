---
title: "Workout log"
icon: "🏋️"
kind: database
database:
  description: "One row per session. The calendar shows how consistent the month has been."
  properties:
    - {id: "date", name: "Date", type: "date", dateFormat: "ddd, MMM D"}
    - {id: "type", name: "Type", type: "select", options: [{id: "strength", name: "Strength", color: "red"}, {id: "cardio", name: "Cardio", color: "blue"}, {id: "mobility", name: "Mobility", color: "green"}, {id: "sport", name: "Sport", color: "orange"}, {id: "rest", name: "Rest", color: "gray"}]}
    - {id: "minutes", name: "Minutes", type: "number"}
    - {id: "intensity", name: "Intensity", type: "select", options: [{id: "easy", name: "Easy", color: "green"}, {id: "moderate", name: "Moderate", color: "yellow"}, {id: "hard", name: "Hard", color: "red"}]}
    - {id: "strong", name: "Felt strong", type: "checkbox"}
    - {id: "notes", name: "Notes", type: "text"}
  views:
    - {id: "calendar", name: "Calendar", type: "calendar", dateProp: "date"}
    - {id: "log", name: "Log", type: "table", sorts: [{prop: "date", dir: "desc"}], properties: ["date", "type", "minutes", "intensity", "strong"], frozen: 1}
    - {id: "types", name: "By type", type: "board", groupBy: "type", groupOrder: ["strength", "cardio", "mobility", "sport", "rest"], properties: ["date", "minutes"]}
    - {id: "hard", name: "Hard sessions", type: "list", filters: [{id: "f1", prop: "intensity", op: "is", value: "hard"}], sorts: [{prop: "date", dir: "desc"}], properties: ["type", "minutes"]}
---
