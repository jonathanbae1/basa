---
title: "Content calendar"
icon: "📅"
kind: database
database:
  description: "Ideas, drafts and publish dates for everything you make. Move a piece across the board as it progresses."
  properties:
    - {id: "status", name: "Status", type: "select", options: [{id: "idea", name: "Idea", color: "gray"}, {id: "drafting", name: "Drafting", color: "blue"}, {id: "in-review", name: "In review", color: "yellow"}, {id: "scheduled", name: "Scheduled", color: "purple"}, {id: "published", name: "Published", color: "green"}]}
    - {id: "channel", name: "Channel", type: "multiSelect", options: [{id: "blog", name: "Blog", color: "blue"}, {id: "newsletter", name: "Newsletter", color: "orange"}, {id: "video", name: "Video", color: "red"}, {id: "social", name: "Social", color: "pink"}]}
    - {id: "topic", name: "Topic", type: "select", options: [{id: "tutorial", name: "Tutorial", color: "green"}, {id: "opinion", name: "Opinion", color: "orange"}, {id: "news", name: "News", color: "blue"}, {id: "case-study", name: "Case study", color: "purple"}]}
    - {id: "publish", name: "Publish date", type: "date", dateFormat: "MMM D"}
    - {id: "owner", name: "Owner", type: "text"}
    - {id: "link", name: "Link", type: "url"}
  views:
    - {id: "calendar", name: "Calendar", type: "calendar", dateProp: "publish"}
    - {id: "status", name: "Pipeline", type: "board", groupBy: "status", groupOrder: ["idea", "drafting", "in-review", "scheduled", "published"], properties: ["channel", "publish", "owner"]}
    - {id: "all", name: "All content", type: "table", sorts: [{prop: "publish", dir: "asc"}], properties: ["status", "channel", "topic", "publish", "owner", "link"], frozen: 1}
    - {id: "week", name: "This week", type: "list", filters: [{id: "f1", prop: "publish", op: "gte", relative: "today"}, {id: "f2", prop: "publish", op: "lte", relative: "weekAhead"}], sorts: [{prop: "publish", dir: "asc"}], properties: ["status", "channel"]}
---
