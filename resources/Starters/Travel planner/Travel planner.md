---
title: "Travel planner"
icon: "✈️"
kind: database
database:
  description: "Three days in York. Costs are per person in pounds, including the return train."
  properties:
    - {id: "status", name: "Status", type: "select", options: [{id: "book", name: "To book", color: "orange"}, {id: "ready", name: "Confirmed", color: "green"}, {id: "free", name: "Walk in", color: "blue"}]}
    - {id: "day", name: "Day", type: "date", dateFormat: "MMM D, YYYY"}
    - {id: "time", name: "Time", type: "text"}
    - {id: "place", name: "Meeting point", type: "text"}
    - {id: "cost", name: "Cost", type: "number"}
    - {id: "info", name: "Information", type: "url"}
  views:
    - {id: "trip", name: "Itinerary", type: "table", properties: ["day", "time", "place", "cost", "status"], sorts: [{prop: "day", dir: "asc"}, {prop: "time", dir: "asc"}]}
    - {id: "todo", name: "To book", type: "list", properties: ["day", "time", "cost"], filters: [{id: "f1", prop: "status", op: "is", value: "book"}], sorts: [{prop: "day", dir: "asc"}]}
    - {id: "calendar", name: "Dates", type: "calendar", dateProp: "day"}
    - {id: "booking", name: "Bookings", type: "board", properties: ["day", "cost"], groupBy: "status", groupOrder: ["book", "ready", "free"]}
---
