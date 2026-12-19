---
title: "Personal budget"
icon: "💰"
kind: database
database:
  description: "Amounts in dollars. Mark a payment cleared when it appears on the account."
  properties:
    - {id: "flow", name: "Flow", type: "select", options: [{id: "out", name: "Expense", color: "orange"}, {id: "in", name: "Income", color: "green"}]}
    - {id: "category", name: "Category", type: "select", options: [{id: "pay", name: "Pay", color: "green"}, {id: "food", name: "Food", color: "orange"}, {id: "home", name: "Home", color: "blue"}, {id: "travel", name: "Transport", color: "purple"}, {id: "fun", name: "Leisure", color: "pink"}]}
    - {id: "amount", name: "Amount", type: "number"}
    - {id: "day", name: "Date", type: "date", dateFormat: "MMM D, YYYY"}
    - {id: "cleared", name: "Payment", type: "select", options: [{id: "pending", name: "Pending", color: "orange"}, {id: "paid", name: "Cleared", color: "green"}]}
    - {id: "net", name: "Net", type: "formula", formula: "if(prop(\"Flow\") == \"Income\", prop(\"Amount\"), 0 - prop(\"Amount\"))", result: "number"}
  views:
    - {id: "spending", name: "Paid expenses", type: "chart", chart: {kind: "donut", x: "category", y: {function: "sum", property: "amount"}, sort: "x", hideEmpty: true, scheme: "blue"}, filters: [{id: "f1", prop: "flow", op: "is", value: "out"}, {id: "f2", prop: "cleared", op: "is", value: "paid"}]}
    - {id: "ledger", name: "Ledger", type: "table", properties: ["day", "flow", "category", "amount", "cleared", "net"], sorts: [{prop: "day", dir: "desc"}]}
    - {id: "bills", name: "Due next", type: "list", properties: ["day", "amount"], filters: [{id: "f1", prop: "flow", op: "is", value: "out"}, {id: "f2", prop: "cleared", op: "is", value: "pending"}], sorts: [{prop: "day", dir: "asc"}]}
    - {id: "dates", name: "Cash calendar", type: "calendar", dateProp: "day"}
---
