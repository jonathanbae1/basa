---
title: "CRM"
icon: "🤝"
kind: database
database:
  description: "People and companies you are talking to. Set a follow-up date and the \"Follow-up due\" box turns on when it arrives."
  properties:
    - {id: "company", name: "Company", type: "text"}
    - {id: "role", name: "Role", type: "text"}
    - {id: "stage", name: "Stage", type: "select", options: [{id: "lead", name: "Lead", color: "gray"}, {id: "contacted", name: "Contacted", color: "blue"}, {id: "meeting", name: "Meeting", color: "yellow"}, {id: "proposal", name: "Proposal", color: "orange"}, {id: "won", name: "Won", color: "green"}, {id: "lost", name: "Lost", color: "brown"}]}
    - {id: "source", name: "Source", type: "select", options: [{id: "referral", name: "Referral", color: "green"}, {id: "event", name: "Event", color: "purple"}, {id: "website", name: "Website", color: "blue"}, {id: "cold-outreach", name: "Cold outreach", color: "gray"}]}
    - {id: "email", name: "Email", type: "text"}
    - {id: "last", name: "Last contact", type: "date", dateFormat: "MMM D"}
    - {id: "follow", name: "Follow up", type: "date", dateFormat: "MMM D"}
    - {id: "value", name: "Deal value", type: "number"}
    - {id: "due", name: "Follow-up due", type: "formula", formula: "and(not(empty(prop(\"Follow up\"))), dateStart(prop(\"Follow up\")) <= today(), prop(\"Stage\") != \"Won\", prop(\"Stage\") != \"Lost\")", result: "checkbox", description: "A follow-up date that has arrived for a deal that is still open."}
  views:
    - {id: "pipeline", name: "Pipeline", type: "board", groupBy: "stage", groupOrder: ["lead", "contacted", "meeting", "proposal", "won", "lost"], groupHidden: ["lost"], properties: ["company", "value", "follow"]}
    - {id: "followups", name: "Follow-ups", type: "table", filters: [{id: "f1", prop: "due", op: "checked"}], sorts: [{prop: "follow", dir: "asc"}], properties: ["company", "stage", "follow", "last", "email"]}
    - {id: "all", name: "All contacts", type: "table", sorts: [{prop: "title", dir: "asc"}], properties: ["company", "role", "stage", "source", "last", "value"], frozen: 1}
    - {id: "won", name: "Won deals", type: "gallery", filters: [{id: "f1", prop: "stage", op: "is", value: "won"}], sorts: [{prop: "value", dir: "desc"}], properties: ["company", "value"]}
---
