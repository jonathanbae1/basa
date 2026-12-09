---
title: "Reading list"
icon: "📚"
kind: database
database:
  description: "Books and articles you want to read, are reading, or have finished."
  properties:
    - {id: "author", name: "Author", type: "text"}
    - {id: "kind", name: "Type", type: "select", options: [{id: "fiction", name: "Fiction", color: "purple"}, {id: "non-fiction", name: "Non-Fiction", color: "orange"}]}
    - {id: "status", name: "Status", type: "select", options: [{id: "to-read", name: "To read", color: "gray"}, {id: "reading", name: "Reading", color: "blue"}, {id: "finished", name: "Finished", color: "green"}, {id: "abandoned", name: "Abandoned", color: "brown"}]}
    - {id: "rating", name: "Rating", type: "number", description: "From 1 to 5 stars, once you have finished."}
    - {id: "started", name: "Started", type: "date", dateFormat: "MMM d, YYYY"}
    - {id: "finishedOn", name: "Finished on", type: "date", dateFormat: "MMM d, YYYY"}
    - {id: "link", name: "Link", type: "url"}
    - {id: "notes", name: "Notes", type: "text"}
  views:
    - {id: "all", name: "All", type: "table", sorts: [{prop: "title", dir: "asc"}], properties: ["author", "kind", "status", "rating", "started", "finishedOn", "link"], frozen: 1}
    - {id: "now", name: "Reading now", type: "table", filters: [{id: "f1", prop: "status", op: "is", value: "reading"}], sorts: [{prop: "started", dir: "desc"}], properties: ["author", "started", "link", "notes"], wrap: true}
    - {id: "shelf", name: "By status", type: "board", groupBy: "status", groupOrder: ["reading", "to-read", "finished", "abandoned"], groupHidden: ["abandoned"], properties: ["author", "rating"]}
    - {id: "gallery", name: "Gallery", type: "gallery", properties: ["author", "kind", "rating"]}
---
