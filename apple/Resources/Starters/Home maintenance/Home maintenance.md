---
title: "Home maintenance"
icon: "🏠"
kind: database
database:
  description: "Jobs that come back on a schedule. Write the date you last did one and the next due date is worked out."
  properties:
    - {id: "area", name: "Area", type: "select", options: [{id: "kitchen", name: "Kitchen", color: "orange"}, {id: "bathroom", name: "Bathroom", color: "blue"}, {id: "garage", name: "Garage", color: "gray"}, {id: "garden", name: "Garden", color: "green"}, {id: "whole-house", name: "Whole house", color: "purple"}]}
    - {id: "frequency", name: "Frequency", type: "select", options: [{id: "weekly", name: "Weekly", color: "red"}, {id: "monthly", name: "Monthly", color: "orange"}, {id: "quarterly", name: "Quarterly", color: "yellow"}, {id: "yearly", name: "Yearly", color: "green"}]}
    - {id: "last", name: "Last done", type: "date", dateFormat: "MMM D, YYYY"}
    - {id: "next", name: "Next due", type: "formula", formula: "ifs(prop(\"Frequency\") == \"Weekly\", dateAdd(prop(\"Last done\"), 7, \"days\"), prop(\"Frequency\") == \"Monthly\", dateAdd(prop(\"Last done\"), 1, \"months\"), prop(\"Frequency\") == \"Quarterly\", dateAdd(prop(\"Last done\"), 3, \"months\"), dateAdd(prop(\"Last done\"), 1, \"years\"))", result: "date", dateFormat: "MMM D, YYYY"}
    - {id: "overdue", name: "Overdue", type: "formula", formula: "dateStart(prop(\"Next due\")) < today()", result: "checkbox", description: "The next due date has already passed."}
    - {id: "cost", name: "Estimated cost", type: "number"}
    - {id: "notes", name: "Notes", type: "text"}
  views:
    - {id: "due", name: "Due soon", type: "table", sorts: [{prop: "next", dir: "asc"}], properties: ["area", "frequency", "last", "next", "overdue"], frozen: 1}
    - {id: "overdue", name: "Overdue", type: "table", filters: [{id: "f1", prop: "overdue", op: "checked"}], sorts: [{prop: "next", dir: "asc"}], properties: ["area", "next", "notes"]}
    - {id: "area", name: "By area", type: "board", groupBy: "area", groupOrder: ["kitchen", "bathroom", "garage", "garden", "whole-house"], properties: ["frequency", "next"]}
    - {id: "frequency", name: "By frequency", type: "board", groupBy: "frequency", groupOrder: ["weekly", "monthly", "quarterly", "yearly"], properties: ["area", "next"]}
---
