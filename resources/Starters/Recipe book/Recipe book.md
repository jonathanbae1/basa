---
title: "Recipe book"
icon: "🍳"
kind: database
database:
  description: "Times include preparation and cooking. Each recipe makes two servings."
  properties:
    - {id: "course", name: "Meal", type: "select", options: [{id: "breakfast", name: "Breakfast", color: "yellow"}, {id: "lunch", name: "Lunch", color: "green"}, {id: "dinner", name: "Dinner", color: "blue"}, {id: "side", name: "Side", color: "orange"}]}
    - {id: "time", name: "Minutes", type: "number"}
    - {id: "kit", name: "Equipment", type: "multiSelect", options: [{id: "pot", name: "Pot", color: "purple"}, {id: "pan", name: "Skillet", color: "orange"}, {id: "bowl", name: "Bowl", color: "blue"}, {id: "oven", name: "Oven", color: "red"}]}
    - {id: "again", name: "Make again", type: "checkbox"}
  views:
    - {id: "cards", name: "Recipe cards", type: "gallery", properties: ["course", "time", "kit"]}
    - {id: "quick", name: "Under 20 minutes", type: "list", properties: ["time", "kit"], sorts: [{prop: "time", dir: "asc"}], filters: [{id: "f1", prop: "time", op: "lt", value: 20}]}
    - {id: "meal", name: "By meal", type: "board", properties: ["time", "kit"], groupBy: "course", groupOrder: ["breakfast", "lunch", "dinner", "side"]}
    - {id: "favorites", name: "Favorites first", type: "table", properties: ["course", "time", "kit", "again"], sorts: [{prop: "again", dir: "desc"}]}
---
