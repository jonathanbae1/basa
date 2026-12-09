---
title: "Project tracker"
icon: "🚀"
kind: database
database:
  description: "Projects with an owner, a due date and a status, from the first idea to done."
  properties:
    - id: status
      name: "Status"
      type: select
      options:
        - {id: not-started, name: "Not started", color: gray}
        - {id: in-progress, name: "In progress", color: blue}
        - {id: blocked, name: "Blocked", color: red}
        - {id: done, name: "Done", color: green}
    - id: priority
      name: "Priority"
      type: select
      options:
        - {id: high, name: "High", color: red}
        - {id: medium, name: "Medium", color: yellow}
        - {id: low, name: "Low", color: gray}
    - id: owner
      name: "Owner"
      type: text
    - id: due
      name: "Due"
      type: date
      dateFormat: "MMM d"
    - id: progress
      name: "Progress"
      type: number
      display: bar
      max: 100
      description: "Percent complete."
    - id: created
      name: "Created"
      type: created
      dateFormat: "MMM d"
    - id: notes
      name: "Notes"
      type: text
  views:
    - id: board
      name: "Board"
      type: board
      groupBy: status
      groupOrder: [not-started, in-progress, blocked, done]
      properties: [owner, due, priority]
    - id: all
      name: "All projects"
      type: table
      sorts:
        - {prop: due, dir: asc}
      properties: [status, priority, owner, due, progress, created]
      frozen: 1
    - id: soon
      name: "Due this week"
      type: table
      filterMode: and
      filters:
        - {id: f1, prop: due, op: notEmpty, value: null}
        - {id: f2, prop: due, op: lte, relative: weekAhead}
        - {id: f3, prop: status, op: isNot, value: done}
      sorts:
        - {prop: due, dir: asc}
      properties: [status, priority, owner, due, progress]
    - id: calendar
      name: "Calendar"
      type: calendar
      dateProp: due
---
