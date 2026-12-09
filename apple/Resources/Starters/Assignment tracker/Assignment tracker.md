---
title: "Assignment tracker"
icon: "📝"
kind: database
database:
  description: "Everything that is due. \"Days left\" counts down to the deadline; the calendar shows the whole term at a glance."
  properties:
    - {id: "course", name: "Course", type: "select", options: [{id: "biology", name: "Biology", color: "green"}, {id: "calculus", name: "Calculus", color: "blue"}, {id: "history", name: "History", color: "orange"}, {id: "literature", name: "Literature", color: "pink"}, {id: "programming", name: "Programming", color: "purple"}]}
    - {id: "kind", name: "Type", type: "select", options: [{id: "essay", name: "Essay", color: "pink"}, {id: "exam", name: "Exam", color: "red"}, {id: "lab", name: "Lab", color: "green"}, {id: "project", name: "Project", color: "purple"}, {id: "reading", name: "Reading", color: "gray"}]}
    - {id: "status", name: "Status", type: "select", options: [{id: "not-started", name: "Not started", color: "gray"}, {id: "in-progress", name: "In progress", color: "blue"}, {id: "submitted", name: "Submitted", color: "yellow"}, {id: "graded", name: "Graded", color: "green"}]}
    - {id: "due", name: "Due", type: "date", dateFormat: "ddd, MMM D"}
    - {id: "weight", name: "Weight (%)", type: "number"}
    - {id: "grade", name: "Grade", type: "number"}
    - {id: "daysLeft", name: "Days left", type: "formula", formula: "dateBetween(prop(\"Due\"), today(), \"days\")", result: "number", description: "Negative when the deadline has passed."}
    - {id: "priority", name: "Priority", type: "select", options: [{id: "high", name: "High", color: "red"}, {id: "medium", name: "Medium", color: "yellow"}, {id: "low", name: "Low", color: "gray"}]}
  views:
    - {id: "calendar", name: "Calendar", type: "calendar", dateProp: "due"}
    - {id: "status", name: "By status", type: "board", groupBy: "status", groupOrder: ["not-started", "in-progress", "submitted", "graded"], properties: ["course", "due", "priority"]}
    - {id: "week", name: "Due in two weeks", type: "table", filters: [{id: "f1", prop: "due", op: "lte", relative: "weekAhead"}, {id: "f2", prop: "status", op: "isNot", value: "submitted"}, {id: "f3", prop: "status", op: "isNot", value: "graded"}], sorts: [{prop: "due", dir: "asc"}], properties: ["course", "kind", "due", "daysLeft", "status"]}
    - {id: "all", name: "All assignments", type: "table", sorts: [{prop: "due", dir: "asc"}], properties: ["course", "kind", "status", "due", "daysLeft", "weight", "grade"], frozen: 1}
---
