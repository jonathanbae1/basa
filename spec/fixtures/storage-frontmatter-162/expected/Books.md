---
kind: database
database:
  properties:
    - id: id27
      name: Status
      type: select
      options:
        - id: id28
          name: To do
          color: gray
        - id: id29
          name: Doing
          color: blue
        - id: id30
          name: Done
          color: green
        - id: id35
          name: Finished
          color: yellow
    - id: id31
      name: Date
      type: date
  views:
    - id: id32
      name: Table
      type: table
    - id: id33
      name: Board
      type: board
      groupBy: id27
    - id: id34
      name: Calendar
      type: calendar
      dateProp: id31
---
