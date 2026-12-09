---
title: "Travel planner"
icon: "✈️"
kind: database
database:
  description: "Everything for a trip in one place. Give each item a date or a range of dates, a cost and a status."
  properties:
    - {id: "kind", name: "Type", type: "select", options: [{id: "transport", name: "Transport", color: "purple"}, {id: "stay", name: "Stay", color: "blue"}, {id: "activity", name: "Activity", color: "green"}, {id: "food", name: "Food", color: "orange"}]}
    - {id: "status", name: "Status", type: "select", options: [{id: "idea", name: "Idea", color: "gray"}, {id: "planned", name: "Planned", color: "yellow"}, {id: "booked", name: "Booked", color: "green"}, {id: "done", name: "Done", color: "blue"}]}
    - {id: "dates", name: "Dates", type: "date", dateFormat: "MMM D"}
    - {id: "cost", name: "Cost", type: "number"}
    - {id: "ref", name: "Booking reference", type: "text"}
    - {id: "link", name: "Link", type: "url"}
  views:
    - {id: "calendar", name: "Calendar", type: "calendar", dateProp: "dates"}
    - {id: "status", name: "By status", type: "board", groupBy: "status", groupOrder: ["idea", "planned", "booked", "done"], properties: ["kind", "dates", "cost"]}
    - {id: "itinerary", name: "Itinerary", type: "table", sorts: [{prop: "dates", dir: "asc"}], properties: ["kind", "status", "dates", "cost", "ref"], frozen: 1}
    - {id: "costs", name: "Costs", type: "table", filters: [{id: "f1", prop: "cost", op: "notEmpty", value: null}], sorts: [{prop: "cost", dir: "desc"}], properties: ["kind", "cost", "status"]}
---
