---
title: "Recipe book"
icon: "🍳"
kind: database
database:
  description: "Recipes you cook. Mark the ones you love as favorites and note when you last made them."
  properties:
    - {id: "cuisine", name: "Cuisine", type: "select", options: [{id: "italian", name: "Italian", color: "green"}, {id: "korean", name: "Korean", color: "red"}, {id: "mexican", name: "Mexican", color: "orange"}, {id: "indian", name: "Indian", color: "yellow"}, {id: "home-cooking", name: "Home cooking", color: "blue"}]}
    - {id: "difficulty", name: "Difficulty", type: "select", options: [{id: "easy", name: "Easy", color: "green"}, {id: "medium", name: "Medium", color: "yellow"}, {id: "hard", name: "Hard", color: "red"}]}
    - {id: "time", name: "Minutes", type: "number", description: "Total time, preparation and cooking."}
    - {id: "servings", name: "Servings", type: "number"}
    - {id: "diet", name: "Diet", type: "multiSelect", options: [{id: "vegetarian", name: "Vegetarian", color: "green"}, {id: "vegan", name: "Vegan", color: "blue"}, {id: "gluten-free", name: "Gluten free", color: "orange"}, {id: "dairy-free", name: "Dairy free", color: "pink"}]}
    - {id: "favorite", name: "Keeper", type: "checkbox"}
    - {id: "lastMade", name: "Last made", type: "date", dateFormat: "MMM D, YYYY"}
    - {id: "source", name: "Source", type: "url"}
  views:
    - {id: "gallery", name: "Gallery", type: "gallery", properties: ["cuisine", "difficulty", "time"]}
    - {id: "favorites", name: "Favorites", type: "table", filters: [{id: "f1", prop: "favorite", op: "checked"}], sorts: [{prop: "lastMade", dir: "desc"}], properties: ["cuisine", "time", "lastMade"]}
    - {id: "difficulty", name: "By difficulty", type: "board", groupBy: "difficulty", groupOrder: ["easy", "medium", "hard"], properties: ["cuisine", "time"]}
    - {id: "quick", name: "Quick (30 minutes or less)", type: "table", filters: [{id: "f1", prop: "time", op: "lte", value: 30}], sorts: [{prop: "time", dir: "asc"}], properties: ["cuisine", "difficulty", "time", "servings"]}
---
