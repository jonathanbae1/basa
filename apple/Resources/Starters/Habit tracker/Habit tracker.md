---
title: "Habit tracker"
icon: "✅"
kind: database
database:
  description: "One row for each habit; tick the days you kept it. The week's count is worked out for you."
  properties:
    - id: goal
      name: "Goal"
      type: select
      options:
        - {id: daily, name: "Every day", color: green}
        - {id: weekdays, name: "Weekdays", color: blue}
        - {id: weekly, name: "Once a week", color: purple}
    - id: mon
      name: "Mon"
      type: checkbox
    - id: tue
      name: "Tue"
      type: checkbox
    - id: wed
      name: "Wed"
      type: checkbox
    - id: thu
      name: "Thu"
      type: checkbox
    - id: fri
      name: "Fri"
      type: checkbox
    - id: sat
      name: "Sat"
      type: checkbox
    - id: sun
      name: "Sun"
      type: checkbox
    - id: days
      name: "Days done"
      type: formula
      formula: 'if(prop("Mon"), 1, 0) + if(prop("Tue"), 1, 0) + if(prop("Wed"), 1, 0) + if(prop("Thu"), 1, 0) + if(prop("Fri"), 1, 0) + if(prop("Sat"), 1, 0) + if(prop("Sun"), 1, 0)'
      result: number
      description: "How many days of the week you ticked."
    - id: notes
      name: "Notes"
      type: text
  views:
    - id: week
      name: "This week"
      type: table
      sorts:
        - {prop: title, dir: asc}
      properties: [goal, mon, tue, wed, thu, fri, sat, sun, days]
      frozen: 1
    - id: goals
      name: "By goal"
      type: board
      groupBy: goal
      groupOrder: [daily, weekdays, weekly]
      properties: [days]
    - id: daily
      name: "Every day"
      type: table
      filterMode: and
      filters:
        - {id: f1, prop: goal, op: is, value: daily}
      properties: [mon, tue, wed, thu, fri, sat, sun, days]
---
