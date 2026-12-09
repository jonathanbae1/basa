---
title: "Course tracker"
icon: "🎓"
kind: database
database:
  description: "Every course you are planning, taking or have finished. Open a course to keep its lecture notes on the same page."
  properties:
    - {id: "term", name: "Term", type: "select", options: [{id: "fall", name: "Fall", color: "orange"}, {id: "spring", name: "Spring", color: "green"}, {id: "summer", name: "Summer", color: "yellow"}]}
    - {id: "status", name: "Status", type: "select", options: [{id: "planned", name: "Planned", color: "gray"}, {id: "in-progress", name: "In progress", color: "blue"}, {id: "completed", name: "Completed", color: "green"}, {id: "dropped", name: "Dropped", color: "brown"}]}
    - {id: "instructor", name: "Instructor", type: "text"}
    - {id: "credits", name: "Credits", type: "number"}
    - {id: "schedule", name: "Schedule", type: "text"}
    - {id: "exam", name: "Final exam", type: "date", dateFormat: "MMM D"}
    - {id: "grade", name: "Grade", type: "select", options: [{id: "a", name: "A", color: "green"}, {id: "b", name: "B", color: "blue"}, {id: "c", name: "C", color: "yellow"}, {id: "pending", name: "Pending", color: "gray"}]}
  views:
    - {id: "status", name: "By status", type: "board", groupBy: "status", groupOrder: ["planned", "in-progress", "completed", "dropped"], groupHidden: ["dropped"], properties: ["term", "credits", "instructor"]}
    - {id: "all", name: "All courses", type: "table", sorts: [{prop: "term", dir: "asc"}, {prop: "title", dir: "asc"}], properties: ["term", "status", "instructor", "credits", "schedule", "grade"], frozen: 1}
    - {id: "exams", name: "Exams", type: "calendar", dateProp: "exam"}
    - {id: "current", name: "Current", type: "gallery", filters: [{id: "f1", prop: "status", op: "is", value: "in-progress"}], properties: ["instructor", "schedule"]}
---
