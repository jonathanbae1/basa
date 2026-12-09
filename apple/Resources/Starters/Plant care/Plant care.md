---
title: "Plant care"
icon: "🪴"
kind: database
database:
  description: "One row per plant. The next watering is worked out from the last one, and \"Needs water\" turns on when it is due."
  properties:
    - {id: "light", name: "Light", type: "select", options: [{id: "low", name: "Low", color: "gray"}, {id: "medium", name: "Medium", color: "yellow"}, {id: "bright", name: "Bright", color: "orange"}, {id: "direct-sun", name: "Direct sun", color: "red"}]}
    - {id: "place", name: "Location", type: "select", options: [{id: "living-room", name: "Living room", color: "blue"}, {id: "bedroom", name: "Bedroom", color: "purple"}, {id: "kitchen", name: "Kitchen", color: "green"}, {id: "balcony", name: "Balcony", color: "orange"}]}
    - {id: "every", name: "Water every (days)", type: "number"}
    - {id: "last", name: "Last watered", type: "date", dateFormat: "MMM D"}
    - {id: "next", name: "Next watering", type: "formula", formula: "dateAdd(prop(\"Last watered\"), prop(\"Water every (days)\"), \"days\")", result: "date", dateFormat: "MMM D"}
    - {id: "needs", name: "Needs water", type: "formula", formula: "dateStart(prop(\"Next watering\")) <= today()", result: "checkbox"}
    - {id: "care", name: "Care notes", type: "text"}
  views:
    - {id: "gallery", name: "Gallery", type: "gallery", properties: ["place", "light", "next"]}
    - {id: "needs", name: "Needs water", type: "table", filters: [{id: "f1", prop: "needs", op: "checked"}], sorts: [{prop: "next", dir: "asc"}], properties: ["place", "last", "next"]}
    - {id: "place", name: "By location", type: "board", groupBy: "place", groupOrder: ["living-room", "bedroom", "kitchen", "balcony"], properties: ["light", "next"]}
    - {id: "all", name: "All plants", type: "table", sorts: [{prop: "title", dir: "asc"}], properties: ["place", "light", "every", "last", "next", "needs", "care"], frozen: 1}
---
