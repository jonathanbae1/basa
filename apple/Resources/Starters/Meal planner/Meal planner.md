---
title: "Meal planner"
icon: "🍽️"
kind: database
database:
  description: "What is for breakfast, lunch and dinner. Tick \"Shopping done\" when the ingredients are in the house."
  properties:
    - {id: "date", name: "Date", type: "date", dateFormat: "ddd, MMM D"}
    - {id: "meal", name: "Meal", type: "select", options: [{id: "breakfast", name: "Breakfast", color: "yellow"}, {id: "lunch", name: "Lunch", color: "green"}, {id: "dinner", name: "Dinner", color: "blue"}, {id: "snack", name: "Snack", color: "pink"}]}
    - {id: "prep", name: "Prep minutes", type: "number"}
    - {id: "tags", name: "Labels", type: "multiSelect", options: [{id: "vegetarian", name: "Vegetarian", color: "green"}, {id: "quick", name: "Quick", color: "yellow"}, {id: "meal-prep", name: "Meal prep", color: "blue"}, {id: "high-protein", name: "High protein", color: "red"}, {id: "comfort-food", name: "Comfort food", color: "orange"}]}
    - {id: "shopped", name: "Shopping done", type: "checkbox"}
    - {id: "recipe", name: "Recipe link", type: "url"}
  views:
    - {id: "calendar", name: "Calendar", type: "calendar", dateProp: "date"}
    - {id: "meals", name: "By meal", type: "board", groupBy: "meal", groupOrder: ["breakfast", "lunch", "dinner", "snack"], properties: ["date", "prep"]}
    - {id: "week", name: "Next seven days", type: "table", filters: [{id: "f1", prop: "date", op: "gte", relative: "today"}, {id: "f2", prop: "date", op: "lte", relative: "weekAhead"}], sorts: [{prop: "date", dir: "asc"}], properties: ["date", "meal", "prep", "tags", "shopped"]}
    - {id: "shopping", name: "Needs shopping", type: "list", filters: [{id: "f1", prop: "shopped", op: "unchecked"}], sorts: [{prop: "date", dir: "asc"}], properties: ["date", "meal"]}
---
