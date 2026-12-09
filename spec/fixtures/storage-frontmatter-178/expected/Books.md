---
kind: database
database:
  properties:
    - id: id40
      name: status
      type: select
      options:
        - id: id44
          name: Read
          color: gray
        - id: id46
          name: Reading
          color: brown
    - id: id41
      name: year
      type: number
    - id: id42
      name: genre
      type: multiSelect
      options:
        - id: id45
          name: sci-fi
          color: gray
    - id: id43
      name: url
      type: url
  views:
    - id: id47
      name: Table
      type: table
    - id: id48
      name: Board
      type: board
      groupBy: id40
---
