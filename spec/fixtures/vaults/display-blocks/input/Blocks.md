> [!status|state:paused|owner:Kim|due:2026-12-24|updated:2026-12-17] Launch
> Next step: Sign-off
>
> - [ ] Approve the budget
> - [x] Draft the plan

> [!source|url:https://example.org/report|kind:article|read:2026-12-17|confidence:medium] Report

```stats
title: Release
items:
  - {label: Size, value: 33.7 MiB, good: down, delta: -1.5, note: Since May}
  - {label: Open, from: {database: db1, view: all, calc: countAll}}
```

```chart
type: calendar
scheme: green
data:
  - {date: 2026-12-14, value: 3}
  - {date: 2026-12-15, value: 1}
```

~~~~basa-chart
type: bubble
data: [{x: 1, y: 2, size: 5, label: One, link: '[[Page]]'}]
~~~~

```chart
type: column
series: ['2025', '2026']
stacked: true
from: {table: t1, label: Name, value: [A, B]}
```

```timeline
items:
  - 2026-12-14: Ship it
  - {date: 2026-12-01..2026-12-14, label: Sprint, state: at risk}
```

```compare
pick: ECharts
options:
  - name: ECharts
    facts: {Licence: Apache-2.0}
  - name: Hand-drawn SVG
    cons: [Every kind by hand]
```

```agent-run
agent: writer
result: done
changes: ['[[Page]]']
```
