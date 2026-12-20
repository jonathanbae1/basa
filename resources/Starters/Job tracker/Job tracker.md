---
title: "Job tracker"
icon: "💼"
kind: database
database:
  description: "One card per opening. The next action has its own deadline, separate from the application date."
  properties:
    - {id: "status", name: "Status", type: "select", options: [{id: "saved", name: "Saved", color: "gray"}, {id: "applied", name: "Applied", color: "blue"}, {id: "interview", name: "Interview", color: "purple"}, {id: "offer", name: "Offer", color: "green"}, {id: "closed", name: "Closed", color: "brown"}]}
    - {id: "role", name: "Role", type: "text"}
    - {id: "action", name: "Next action", type: "text"}
    - {id: "target", name: "Deadline", type: "date", dateFormat: "MMM D, YYYY"}
    - {id: "days", name: "Days left", type: "formula", formula: "if(empty(prop(\"Deadline\")), 0, dateBetween(prop(\"Deadline\"), today(), \"days\"))", result: "number"}
    - {id: "sent", name: "Applied on", type: "date", dateFormat: "MMM D, YYYY"}
    - {id: "listing", name: "Listing", type: "url"}
  views:
    - {id: "pipeline", name: "Pipeline", type: "board", properties: ["role", "action", "target"], groupBy: "status", groupOrder: ["saved", "applied", "interview", "offer", "closed"]}
    - {id: "open", name: "Open roles", type: "table", properties: ["status", "role", "action", "target", "days", "sent", "listing"], sorts: [{prop: "target", dir: "asc"}], filters: [{id: "f1", prop: "status", op: "isNot", value: "closed"}]}
    - {id: "prep", name: "Interviews", type: "list", properties: ["role", "target", "action"], filters: [{id: "f1", prop: "status", op: "is", value: "interview"}], sorts: [{prop: "target", dir: "asc"}]}
    - {id: "dates", name: "Deadlines", type: "calendar", dateProp: "target"}
---
