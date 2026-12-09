---
kind: database
database:
  properties:
    - id: id16
      name: Status
      type: select
      options:
        - id: id17
          name: To do
          color: gray
        - id: id18
          name: Doing
          color: blue
        - id: id19
          name: Done
          color: green
    - id: id20
      name: Date
      type: date
    - id: id24
      name: author
      type: text
    - id: id25
      name: rating
      type: number
  views:
    - id: id21
      name: Table
      type: table
    - id: id22
      name: Board
      type: board
      groupBy: id16
    - id: id23
      name: Calendar
      type: calendar
      dateProp: id20
---
