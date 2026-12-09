---
title: "Personal budget"
icon: "💰"
kind: database
database:
  description: "Log what comes in and what goes out. The signed amount is positive for income and negative for expenses."
  properties:
    - {id: "type", name: "Type", type: "select", options: [{id: "income", name: "Income", color: "green"}, {id: "expense", name: "Expense", color: "red"}]}
    - {id: "category", name: "Category", type: "select", options: [{id: "salary", name: "Salary", color: "green"}, {id: "housing", name: "Housing", color: "blue"}, {id: "food", name: "Food", color: "orange"}, {id: "transport", name: "Transport", color: "purple"}, {id: "health", name: "Health", color: "pink"}, {id: "fun", name: "Fun", color: "yellow"}, {id: "savings", name: "Savings", color: "gray"}]}
    - {id: "amount", name: "Amount", type: "number"}
    - {id: "date", name: "Date", type: "date", dateFormat: "MMM D"}
    - {id: "paid", name: "Paid", type: "checkbox"}
    - {id: "signed", name: "Signed amount", type: "formula", formula: "if(prop(\"Type\") == \"Income\", prop(\"Amount\"), 0 - prop(\"Amount\"))", result: "number", description: "Income as it is, expenses as a negative number."}
    - {id: "notes", name: "Notes", type: "text"}
  views:
    - {id: "month", name: "Last month", type: "table", filters: [{id: "f1", prop: "date", op: "gte", relative: "monthAgo"}], sorts: [{prop: "date", dir: "desc"}], properties: ["type", "category", "amount", "signed", "date", "paid"], frozen: 1}
    - {id: "categories", name: "By category", type: "board", groupBy: "category", properties: ["amount", "date"]}
    - {id: "calendar", name: "Calendar", type: "calendar", dateProp: "date"}
    - {id: "unpaid", name: "Unpaid", type: "table", filters: [{id: "f1", prop: "paid", op: "unchecked"}, {id: "f2", prop: "type", op: "is", value: "expense"}], sorts: [{prop: "date", dir: "asc"}], properties: ["category", "amount", "date"]}
---
