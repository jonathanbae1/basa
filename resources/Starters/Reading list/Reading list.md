---
title: "Reading list"
icon: "📚"
kind: database
database:
  description: "Each book has room for the passage or question worth coming back to."
  properties:
    - {id: "status", name: "Status", type: "select", options: [{id: "next", name: "Up next", color: "gray"}, {id: "reading", name: "Reading", color: "blue"}, {id: "done", name: "Finished", color: "green"}]}
    - {id: "author", name: "Author", type: "text"}
    - {id: "format", name: "Form", type: "select", options: [{id: "fiction", name: "Fiction", color: "purple"}, {id: "nonfiction", name: "Nonfiction", color: "orange"}]}
    - {id: "bookmark", name: "Bookmark", type: "text"}
    - {id: "opened", name: "Started", type: "date", dateFormat: "MMM D, YYYY"}
    - {id: "source", name: "Source", type: "url"}
    - {id: "edited", name: "Last note", type: "edited"}
  views:
    - {id: "shelf", name: "Bookshelf", type: "board", properties: ["author", "bookmark"], groupBy: "status", groupOrder: ["next", "reading", "done"]}
    - {id: "reading", name: "Open books", type: "list", properties: ["author", "bookmark"], filters: [{id: "f1", prop: "status", op: "is", value: "reading"}]}
    - {id: "catalog", name: "Catalogue", type: "table", properties: ["author", "format", "status", "opened", "source", "edited"], sorts: [{prop: "title", dir: "asc"}]}
    - {id: "notes", name: "Finished", type: "gallery", properties: ["author", "format"], filters: [{id: "f1", prop: "status", op: "is", value: "done"}]}
---
