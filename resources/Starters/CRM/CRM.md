---
title: "CRM"
icon: "🤝"
kind: database
database:
  description: "Follow-ups for a small print studio. Open a contact for the conversation behind the next step."
  properties:
    - {id: "stage", name: "Stage", type: "select", options: [{id: "intro", name: "Introduction", color: "gray"}, {id: "brief", name: "Brief received", color: "blue"}, {id: "quote", name: "Quoted", color: "orange"}, {id: "active", name: "Active", color: "green"}]}
    - {id: "company", name: "Organization", type: "text"}
    - {id: "topic", name: "Next step", type: "text"}
    - {id: "last", name: "Last contact", type: "date", dateFormat: "MMM D, YYYY"}
    - {id: "next", name: "Follow up", type: "date", dateFormat: "MMM D, YYYY"}
    - {id: "related", name: "Introduced by", type: "relation", description: "Link the person who made this introduction."}
    - {id: "due", name: "Due", type: "formula", formula: "and(not(empty(prop(\"Follow up\"))), dateStart(prop(\"Follow up\")) <= today())", result: "checkbox"}
  views:
    - {id: "today", name: "Due now", type: "list", properties: ["company", "topic", "next"], filters: [{id: "f1", prop: "next", op: "lte", relative: "today"}], sorts: [{prop: "next", dir: "asc"}]}
    - {id: "stages", name: "Pipeline", type: "board", properties: ["company", "topic", "next"], groupBy: "stage", groupOrder: ["intro", "brief", "quote", "active"]}
    - {id: "contacts", name: "Contacts", type: "table", properties: ["company", "stage", "last", "next", "due", "topic", "related"], sorts: [{prop: "title", dir: "asc"}]}
    - {id: "calls", name: "Follow-ups", type: "calendar", dateProp: "next"}
---
