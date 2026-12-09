---
kind: database
database:
  properties:
    - id: status
      name: Status
      type: select
      options:
        - id: o1
          name: Reading
          color: blue
    - id: pages
      name: Pages
      type: number
  views:
    - id: v
      name: All
      type: table
---
