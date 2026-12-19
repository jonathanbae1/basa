---
title: "Daily journal"
icon: "📔"
kind: database
database:
  description: "A line worth remembering, even on an ordinary day."
  properties:
    - {id: "day", name: "Day", type: "date", dateFormat: "MMM D, YYYY"}
    - {id: "mood", name: "Mood", type: "select", options: [{id: "quiet", name: "Quiet", color: "blue"}, {id: "bright", name: "Bright", color: "yellow"}, {id: "restless", name: "Restless", color: "orange"}, {id: "steady", name: "Steady", color: "green"}]}
    - {id: "line", name: "One line", type: "text"}
    - {id: "keep", name: "Shelf", type: "select", options: [{id: "keep", name: "Revisit", color: "yellow"}, {id: "file", name: "Filed", color: "gray"}]}
    - {id: "written", name: "Written", type: "created"}
  views:
    - {id: "recent", name: "Latest", type: "list", properties: ["day", "mood", "line"], sorts: [{prop: "day", dir: "desc"}]}
    - {id: "calendar", name: "Month", type: "calendar", dateProp: "day"}
    - {id: "keep", name: "To revisit", type: "gallery", properties: ["day", "mood"], filters: [{id: "f1", prop: "keep", op: "is", value: "keep"}], sorts: [{prop: "day", dir: "desc"}]}
    - {id: "archive", name: "Archive", type: "table", properties: ["day", "mood", "line", "keep", "written"], sorts: [{prop: "day", dir: "desc"}]}
---
