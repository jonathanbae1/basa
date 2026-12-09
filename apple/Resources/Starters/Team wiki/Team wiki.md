---
title: "Team wiki"
icon: "🗂️"
kind: database
database:
  description: "Where the team writes things down. Every page has an owner and a review date; \"Needs review\" lists what is due."
  properties:
    - {id: "category", name: "Category", type: "select", options: [{id: "onboarding", name: "Onboarding", color: "green"}, {id: "engineering", name: "Engineering", color: "blue"}, {id: "design", name: "Design", color: "purple"}, {id: "people", name: "People", color: "pink"}, {id: "operations", name: "Operations", color: "orange"}]}
    - {id: "status", name: "Status", type: "select", options: [{id: "draft", name: "Draft", color: "gray"}, {id: "published", name: "Published", color: "green"}, {id: "needs-review", name: "Needs review", color: "orange"}]}
    - {id: "owner", name: "Owner", type: "text"}
    - {id: "reviewed", name: "Last reviewed", type: "date", dateFormat: "MMM D, YYYY"}
    - {id: "reviewDue", name: "Review due", type: "formula", formula: "dateAdd(prop(\"Last reviewed\"), 90, \"days\")", result: "date", dateFormat: "MMM D, YYYY", description: "Ninety days after the last review."}
    - {id: "tags", name: "Labels", type: "multiSelect", options: [{id: "how-to", name: "How-to", color: "blue"}, {id: "policy", name: "Policy", color: "red"}, {id: "reference", name: "Reference", color: "gray"}, {id: "checklist", name: "Checklist", color: "green"}]}
  views:
    - {id: "gallery", name: "Gallery", type: "gallery", properties: ["category", "status"]}
    - {id: "all", name: "All pages", type: "table", sorts: [{prop: "category", dir: "asc"}, {prop: "title", dir: "asc"}], properties: ["category", "status", "owner", "reviewed", "reviewDue", "tags"], frozen: 1}
    - {id: "category", name: "By category", type: "board", groupBy: "category", groupOrder: ["onboarding", "engineering", "design", "people", "operations"], properties: ["status", "owner"]}
    - {id: "review", name: "Needs review", type: "table", filters: [{id: "f1", prop: "status", op: "is", value: "needs-review"}], sorts: [{prop: "reviewed", dir: "asc"}], properties: ["category", "owner", "reviewed", "reviewDue"]}
---
