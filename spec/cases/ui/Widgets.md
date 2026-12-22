A bill split: an input of each number kind and nested arithmetic.

```ui
{"title": "Split the dinner bill",
 "catalog": "basa.basic@1",
 "components": [
  {"id": "root", "component": "Column", "children": ["total", "tip", "people", "each"]},
  {"id": "total", "component": "TextField", "label": "Total", "value": {"@path": "/total"}},
  {"id": "tip", "component": "Slider", "label": "Tip", "max": 30, "steps": 6, "value": {"@path": "/tip"}},
  {"id": "people", "component": "Slider", "label": "People", "min": 1, "max": 12, "value": {"@path": "/people"}},
  {"id": "each", "component": "Stat", "label": "Each", "unit": "won", "value": {"@call": "round", "args": {"value":
    {"@call": "divide", "args": {
      "a": {"@call": "multiply", "args": {"values": [{"@path": "/total"}, {"@call": "add", "args": {"values": [1,
        {"@call": "divide", "args": {"a": {"@path": "/tip"}, "b": 100}}]}}]}},
      "b": {"@path": "/people"}}}}}}],
 "data": {"total": 184000, "tip": 15, "people": 4}}
```

A quiz: each answer writes its own feedback and points, and the score adds the points.

```ui
{"title": "Capital quiz",
 "catalog": "basa.basic@1",
 "components": [
  {"id": "root", "component": "Column", "children": ["one", "two", "score", "again"]},
  {"id": "one", "component": "Card", "child": "one-body"},
  {"id": "one-body", "component": "Column", "children": ["one-ask", "one-answers", "one-result"]},
  {"id": "one-ask", "component": "Text", "text": "What is the capital of Australia?"},
  {"id": "one-answers", "component": "Row", "children": ["sydney", "canberra"]},
  {"id": "sydney", "component": "Button", "child": "sydney-text", "actions": [{"do": "setData", "values": {"/one/result": "Not quite: Sydney is the largest city.", "/one/points": 0}}]},
  {"id": "sydney-text", "component": "Text", "text": "Sydney"},
  {"id": "canberra", "component": "Button", "child": "canberra-text", "actions": [{"do": "setData", "values": {"/one/result": "Correct.", "/one/points": 1}}]},
  {"id": "canberra-text", "component": "Text", "text": "Canberra"},
  {"id": "one-result", "component": "Text", "text": {"@path": "/one/result"}, "variant": "caption"},
  {"id": "two", "component": "Card", "child": "two-body"},
  {"id": "two-body", "component": "Column", "children": ["two-ask", "two-answers", "two-result"]},
  {"id": "two-ask", "component": "Text", "text": "What is the capital of Canada?"},
  {"id": "two-answers", "component": "Row", "children": ["ottawa", "toronto"]},
  {"id": "ottawa", "component": "Button", "child": "ottawa-text", "actions": [{"do": "setData", "values": {"/two/result": "Correct.", "/two/points": 1}}]},
  {"id": "ottawa-text", "component": "Text", "text": "Ottawa"},
  {"id": "toronto", "component": "Button", "child": "toronto-text", "actions": [{"do": "setData", "values": {"/two/result": "Not quite: Toronto is the largest city.", "/two/points": 0}}]},
  {"id": "toronto-text", "component": "Text", "text": "Toronto"},
  {"id": "two-result", "component": "Text", "text": {"@path": "/two/result"}, "variant": "caption"},
  {"id": "score", "component": "Stat", "label": "Score", "unit": "of 2", "value": {"@call": "add", "args": {"values": [{"@path": "/one/points"}, {"@path": "/two/points"}]}}},
  {"id": "again", "component": "Button", "child": "again-text", "variant": "borderless", "actions": [{"do": "setData", "values": {"/one/result": "Pick an answer.", "/one/points": 0, "/two/result": "Pick an answer.", "/two/points": 0}}]},
  {"id": "again-text", "component": "Text", "text": "Start again"}],
 "data": {"one": {"result": "Pick an answer.", "points": 0}, "two": {"result": "Pick an answer.", "points": 0}}}
```

A form: every input, a button that adds a row and clears the form, and one for the agent.

```basa-ui
{"title": "Book a trip",
 "catalog": "basa.basic@1",
 "components": [
  {"id": "root", "component": "Column", "children": ["place", "notes", "leave", "alarm", "kind", "extras", "insured", "line", "buttons", "more"]},
  {"id": "place", "component": "TextField", "label": "Place", "placeholder": "Jeju", "value": {"@path": "/place"}},
  {"id": "notes", "component": "TextField", "label": "Notes", "variant": "longText", "value": {"@path": "/notes"}},
  {"id": "leave", "component": "DateTimeInput", "label": "Leave", "enableDate": true, "min": "2026-01-01", "value": {"@path": "/leave"}},
  {"id": "alarm", "component": "DateTimeInput", "label": "Alarm", "enableDate": true, "enableTime": true, "value": {"@path": "/alarm"}},
  {"id": "kind", "component": "ChoicePicker", "label": "Kind", "options": [{"label": "Holiday", "value": "holiday"}, {"label": "Work", "value": "work"}], "value": {"@path": "/kind"}},
  {"id": "extras", "component": "ChoicePicker", "label": "Extras", "variant": "multipleSelection", "options": [{"label": "Car", "value": "car"}, {"label": "Breakfast", "value": "breakfast"}], "value": {"@path": "/extras"}},
  {"id": "insured", "component": "CheckBox", "label": "Insured", "value": {"@path": "/insured"}},
  {"id": "line", "component": "Divider"},
  {"id": "buttons", "component": "Row", "justify": "end", "children": ["save", "plan"]},
  {"id": "save", "component": "Button", "child": "save-text", "variant": "primary", "actions": [
    {"do": "add", "into": "[[Trips]]", "values": {"Name": {"@path": "/place"}, "Leave": {"@path": "/leave"}, "Extras": {"@path": "/extras"}, "Insured": {"@path": "/insured"}}},
    {"do": "setData", "values": {"/place": "", "/notes": "", "/leave": null, "/kind": [], "/extras": [], "/insured": false}}]},
  {"id": "save-text", "component": "Text", "text": "Save"},
  {"id": "plan", "component": "Button", "child": "plan-icon", "actions": [{"do": "agent", "prompt": "Suggest three things to do there", "context": {"place": {"@path": "/place"}, "leave": {"@path": "/leave"}}}]},
  {"id": "plan-icon", "component": "Icon", "name": "send"},
  {"id": "more", "component": "Link", "page": "[[Trips]]", "text": "All trips"}],
 "data": {"place": "Busan", "notes": "", "leave": "2026-12-24", "alarm": "2026-12-24T06:30", "kind": ["holiday"], "extras": ["car", "breakfast"], "insured": true}}
```

A calculator with tabs and a chart over the same numbers.

```ui
{"title": "Monthly budget",
 "catalog": "basa.basic@1",
 "components": [
  {"id": "root", "component": "Tabs", "tabs": [{"title": "Numbers", "child": "numbers"}, {"title": "Chart", "child": "chart"}]},
  {"id": "numbers", "component": "List", "children": ["income", "rent", "food", "left"]},
  {"id": "income", "component": "TextField", "label": "Income", "variant": "number", "value": {"@path": "/income"}},
  {"id": "rent", "component": "TextField", "label": "Rent", "variant": "number", "value": {"@path": "/rent"}},
  {"id": "food", "component": "TextField", "label": "Food", "variant": "number", "value": {"@path": "/food"}},
  {"id": "left", "component": "Stat", "label": "Left", "value": {"@call": "subtract", "args": {"a": {"@path": "/income"}, "b": {"@call": "add", "args": {"values": [{"@path": "/rent"}, {"@path": "/food"}]}}}}},
  {"id": "chart", "component": "Chart", "type": "donut", "data": [{"label": "Rent", "value": {"@path": "/rent"}}, {"label": "Food", "value": {"@path": "/food"}}]}],
 "data": {"income": 3000, "rent": 1200.5, "food": null}}
```
