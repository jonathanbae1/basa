---
title: "OKRs"
icon: "🧭"
kind: database
database:
  description: "Objectives say where you are going; key results say how you will know. Link each key result to its objective."
  properties:
    - {id: "type", name: "Type", type: "select", options: [{id: "objective", name: "Objective", color: "purple"}, {id: "key-result", name: "Key result", color: "blue"}]}
    - {id: "quarter", name: "Quarter", type: "select", options: [{id: "q1", name: "Q1", color: "blue"}, {id: "q2", name: "Q2", color: "green"}, {id: "q3", name: "Q3", color: "orange"}, {id: "q4", name: "Q4", color: "purple"}]}
    - {id: "objective", name: "Objective", type: "relation", description: "The objective a key result belongs to."}
    - {id: "owner", name: "Owner", type: "text"}
    - {id: "progress", name: "Progress", type: "number", display: "bar", max: 100}
    - {id: "confidence", name: "Confidence", type: "select", options: [{id: "on-track", name: "On track", color: "green"}, {id: "at-risk", name: "At risk", color: "orange"}, {id: "off-track", name: "Off track", color: "red"}]}
  views:
    - {id: "objectives", name: "Objectives", type: "table", filters: [{id: "f1", prop: "type", op: "is", value: "objective"}], sorts: [{prop: "title", dir: "asc"}], properties: ["quarter", "owner", "progress", "confidence"]}
    - {id: "results", name: "Key results", type: "table", filters: [{id: "f1", prop: "type", op: "is", value: "key-result"}], sorts: [{prop: "objective", dir: "asc"}], properties: ["objective", "owner", "progress", "confidence"], frozen: 1}
    - {id: "confidence", name: "By confidence", type: "board", groupBy: "confidence", groupOrder: ["on-track", "at-risk", "off-track"], properties: ["type", "progress"]}
    - {id: "quarter", name: "By quarter", type: "board", groupBy: "quarter", groupOrder: ["q1", "q2", "q3", "q4"], properties: ["type", "progress"]}
---
