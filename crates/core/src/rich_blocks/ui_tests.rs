use super::super::{canonical, node_summary, parse, schema, summary, warnings};
use super::EXAMPLE;
use crate::button::parse_button;
use crate::envelope::{LIMITS, parse_page};
use crate::markdown::{NoNamer, NoResolver, writeback::write_back};
use serde_json::{Value, json};

const PAGE: &str = include_str!("../../../../spec/cases/ui/Widgets.md");

fn fences(page: &str) -> Vec<&str> {
    page.split("```")
        .filter_map(|part| {
            part.strip_prefix("basa-")
                .unwrap_or(part)
                .strip_prefix("ui\n")
        })
        .collect()
}

fn widget(at: usize) -> Value {
    parse("ui", fences(PAGE)[at], "", "").unwrap()
}

/// The widget after a person changed its data, as the page would then hold it.
fn edited(mut block: Value, changes: &[(&str, Value)]) -> Value {
    for (pointer, value) in changes {
        *block["data"].pointer_mut(pointer).unwrap() = value.clone();
    }
    parse("ui", &canonical(&block).unwrap(), "", "").unwrap()
}

fn pressed(block: Value, button: &str) -> Value {
    let actions = block["values"][button]["actions"].clone();
    let changes: Vec<(String, Value)> = actions
        .as_array()
        .unwrap()
        .iter()
        .filter(|action| action["do"] == "setData")
        .flat_map(|action| action["values"].as_object().unwrap().clone())
        .collect();
    let changes: Vec<(&str, Value)> = changes
        .iter()
        .map(|(pointer, value)| (pointer.as_str(), value.clone()))
        .collect();
    edited(block, &changes)
}

/// A one-component widget under a column, with this data.
fn single(component: &str, data: &str) -> Result<Value, String> {
    let body = format!(
        r#"{{"title":"T","catalog":"basa.basic@1","components":[{{"id":"root","component":"Column","children":["x"]}},{component}],"data":{data}}}"#
    );
    parse("ui", &body, "", "")
}

fn stat(value: &str, data: &str) -> Value {
    let component = format!(r#"{{"id":"x","component":"Stat","label":"S","value":{value}}}"#);
    single(&component, data).unwrap_or_else(|error| panic!("{value}: {error}"))["values"]["x"]
        ["value"]
        .clone()
}

#[test]
fn the_example_is_valid_and_canonical() {
    let block = parse("ui", EXAMPLE, "", "").unwrap();
    assert_eq!(canonical(&block).unwrap(), EXAMPLE);
    assert_eq!(schema()["blocks"]["ui"]["example"]["title"], block["title"]);
}

#[test]
fn the_widgets_of_the_format_document_are_valid() {
    let format = include_str!("../../../../spec/FORMAT.md");
    let found = fences(format);
    assert!(!found.is_empty());
    for body in found {
        parse("ui", body, "", "").unwrap_or_else(|error| panic!("{error}\n{body}"));
    }
}

#[test]
fn a_calculator_follows_its_data() {
    let bill = widget(0);
    assert_eq!(bill["values"]["each"]["value"], 52900);
    assert_eq!(bill["values"]["tip"]["step"], 5);
    assert_eq!(bill["components"][1]["variant"], "number");
    assert_eq!(
        summary(&bill),
        "Split the dinner bill: Each 52900 won · Total 184000 · Tip 15 · People 4"
    );
    let bill = edited(bill, &[("/people", json!(3)), ("/tip", json!(0))]);
    assert_eq!(bill["values"]["each"]["value"], 61333);
    assert_eq!(
        bill["summary"],
        "Split the dinner bill: Each 61333 won · Total 184000 · Tip 0 · People 3"
    );
    // An emptied field and a division by zero leave the widget usable, without a number.
    for change in [("/total", Value::Null), ("/people", json!(0))] {
        let bill = edited(bill.clone(), &[change]);
        assert_eq!(bill["values"]["each"]["value"], Value::Null);
        assert!(summary(&bill).contains("Each – won"), "{}", summary(&bill));
    }
}

#[test]
fn a_quiz_scores_answers_and_starts_again() {
    let quiz = widget(1);
    let start = quiz["data"].clone();
    let quiz = pressed(pressed(quiz, "canberra"), "ottawa");
    assert_eq!(quiz["values"]["score"]["value"], 2);
    assert_eq!(quiz["values"]["one-result"]["text"], "Correct.");
    let quiz = pressed(quiz, "sydney");
    assert_eq!(summary(&quiz), "Capital quiz: Score 1 of 2");
    assert_eq!(pressed(quiz, "again")["data"], start);
}

#[test]
fn a_form_hands_literals_to_its_actions() {
    let form = widget(2);
    let actions = &form["values"]["save"]["actions"];
    assert_eq!(
        actions[0],
        json!({"do":"add","into":"[[Trips]]","values":{"Name":"Busan","Leave":"2026-12-24",
            "Extras":["car","breakfast"],"Insured":true}})
    );
    // What reaches the page actions is what the button block accepts.
    parse_button(&json!({"label":"Save","actions":[actions[0]]}).to_string()).unwrap();
    assert_eq!(
        form["values"]["plan"]["actions"][0]["context"],
        json!({"place":"Busan","leave":"2026-12-24"})
    );
    assert_eq!(
        summary(&form),
        "Book a trip: Place Busan · Leave 2026-12-24 · Alarm 2026-12-24T06:30 · Kind Holiday · Extras Car, Breakfast · Insured ✓"
    );
    let form = pressed(form, "save");
    assert_eq!(summary(&form), "Book a trip: Alarm 2026-12-24T06:30");
}

#[test]
fn every_page_action_with_bound_values_is_a_button_action() {
    let body = r#"{"title":"T","catalog":"basa.basic@1","components":[
        {"id":"root","component":"Button","child":"t","actions":[
            {"do":"setData","values":{"/n":{"@call":"add","args":{"values":[{"@path":"/n"},1]}}}},
            {"do":"set","values":{"Count":{"@path":"/n"},"Done":null}},
            {"do":"insert","markdown":{"@path":"/n"}},
            {"do":"add","into":"[[Log]]","template":"[[Entry]]","open":false},
            {"do":"open","page":"[[Log|log]]"}]},
        {"id":"t","component":"Text","text":"Go"}],"data":{"n":1}}"#;
    let block = parse("ui", body, "", "").unwrap();
    let actions = block["values"]["root"]["actions"].as_array().unwrap();
    assert_eq!(actions[0]["values"]["/n"], 2);
    assert_eq!(actions[1]["values"]["Count"], 2);
    assert_eq!(actions[2]["markdown"], "2");
    parse_button(&json!({"label":"Go","actions":actions[1..]}).to_string()).unwrap();
}

#[test]
fn a_chart_is_a_chart_block_of_the_present_data() {
    let budget = widget(3);
    let chart = &budget["values"]["chart"]["chart"];
    assert_eq!(
        *chart,
        json!({"type":"donut","data":[{"label":"Rent","value":1200.5}],"kind":"chart"})
    );
    let budget = edited(budget, &[("/food", json!(450)), ("/rent", json!(1200))]);
    assert_eq!(budget["values"]["left"]["value"], 1350);
    assert_eq!(budget["values"]["chart"]["chart"]["data"][1]["value"], 450);
    // No positive total: nothing to draw, but still a valid widget.
    let budget = edited(budget, &[("/food", json!(0)), ("/rent", json!(0))]);
    assert_eq!(budget["values"]["chart"]["chart"], Value::Null);
}

#[test]
fn arithmetic() {
    let data =
        r#"{"a":0.1,"b":0.2,"yes":true,"none":null,"big":9007199254740991,"list":{"0/x~":7}}"#;
    for (value, expected) in [
        (
            r#"{"@call":"add","args":{"values":[{"@path":"/a"},{"@path":"/b"}]}}"#,
            json!(0.3),
        ),
        (
            r#"{"@call":"add","args":{"values":[{"@path":"/yes"},true_]}}"#,
            json!(2),
        ),
        (
            r#"{"@call":"round","args":{"value":2.675,"digits":2}}"#,
            json!(2.68),
        ),
        (r#"{"@call":"round","args":{"value":-2.5}}"#, json!(-3)),
        (
            r#"{"@call":"min","args":{"values":[3,{"@path":"/a"}]}}"#,
            json!(0.1),
        ),
        (
            r#"{"@call":"max","args":{"values":[3,{"@path":"/a"}]}}"#,
            json!(3),
        ),
        (r#"{"@call":"divide","args":{"a":0,"b":0}}"#, Value::Null),
        (
            r#"{"@call":"add","args":{"values":[1,{"@path":"/none"}]}}"#,
            Value::Null,
        ),
        (
            r#"{"@call":"multiply","args":{"values":[{"@path":"/big"},2]}}"#,
            Value::Null,
        ),
        (r#"{"@path":"/list/0~1x~0"}"#, json!(7)),
    ] {
        let value = value.replace("true_", r#"{"@path":"/yes"}"#);
        assert_eq!(stat(&value, data), expected, "{value}");
    }
}

#[test]
fn refuses_what_the_catalog_does_not_have() {
    for (component, data, needle) in [
        (
            r#"{"id":"x","component":"Video","url":"https://example.org"}"#,
            "{}",
            "component must be one of",
        ),
        (
            r#"{"id":"x","component":"Image","url":"https://example.org"}"#,
            "{}",
            "component must be one of",
        ),
        (
            r#"{"id":"x","component":"Text","text":"a","html":"<b>"}"#,
            "{}",
            "unsupported field html",
        ),
        (
            r#"{"id":"x","component":"Text","text":{"@path":"/no"}}"#,
            "{}",
            "no value at /no",
        ),
        (
            r#"{"id":"x","component":"Text","text":{"@path":"no"}}"#,
            r#"{"no":1}"#,
            "pointer",
        ),
        (
            r#"{"id":"x","component":"Text","text":{"@path":"/o"}}"#,
            r#"{"o":{}}"#,
            "holds an object",
        ),
        (
            r#"{"id":"x","component":"Text","text":{"@path":"/a","or":1}}"#,
            r#"{"a":1}"#,
            "unsupported field or",
        ),
        (
            r#"{"id":"x","component":"Text","text":{"@call":"fetch","args":{}}}"#,
            "{}",
            "@call must be one of",
        ),
        (
            r#"{"id":"x","component":"Stat","label":"a","value":{"@call":"divide","args":{"a":1}}}"#,
            "{}",
            "missing b",
        ),
        (
            r#"{"id":"x","component":"Stat","label":"a","value":{"@call":"add","args":{"values":["1"]}}}"#,
            "{}",
            "expected a number",
        ),
        (
            r#"{"id":"x","component":"Stat","label":"a","value":{"@call":"round","args":{"value":1,"digits":1.5}}}"#,
            "{}",
            "integer",
        ),
        (
            r#"{"id":"x","component":"TextField","label":"a","value":"typed"}"#,
            "{}",
            "@path",
        ),
        (
            r#"{"id":"x","component":"TextField","label":"a","value":{"@path":"/a"},"variant":"obscured"}"#,
            r#"{"a":""}"#,
            "variant",
        ),
        (
            r#"{"id":"x","component":"TextField","label":"a","value":{"@path":"/a"},"variant":"number"}"#,
            r#"{"a":"1"}"#,
            "a number or null",
        ),
        (
            r#"{"id":"x","component":"CheckBox","label":"a","value":{"@path":"/a"}}"#,
            r#"{"a":1}"#,
            "true or false",
        ),
        (
            r#"{"id":"x","component":"Slider","min":5,"max":5,"value":{"@path":"/a"}}"#,
            r#"{"a":1}"#,
            "greater than min",
        ),
        (
            r#"{"id":"x","component":"ChoicePicker","options":[{"label":"A","value":"a"}],"value":{"@path":"/a"}}"#,
            r#"{"a":["b"]}"#,
            "option values",
        ),
        (
            r#"{"id":"x","component":"ChoicePicker","options":[{"label":"A","value":"a"},{"label":"B","value":"b"}],"value":{"@path":"/a"}}"#,
            r#"{"a":["a","b"]}"#,
            "option values",
        ),
        (
            r#"{"id":"x","component":"ChoicePicker","options":[{"label":"A","value":"a"},{"label":"B","value":"a"}],"value":{"@path":"/a"}}"#,
            r#"{"a":[]}"#,
            "unique",
        ),
        (
            r#"{"id":"x","component":"DateTimeInput","value":{"@path":"/a"}}"#,
            r#"{"a":""}"#,
            "enableDate",
        ),
        (
            r#"{"id":"x","component":"DateTimeInput","enableDate":true,"value":{"@path":"/a"}}"#,
            r#"{"a":"2026-02-30"}"#,
            "format of the input",
        ),
        (
            r#"{"id":"x","component":"DateTimeInput","enableTime":true,"value":{"@path":"/a"}}"#,
            r#"{"a":"24:00"}"#,
            "format of the input",
        ),
        (
            r#"{"id":"x","component":"Link","page":"https://example.org"}"#,
            "{}",
            "wiki-link",
        ),
        (
            r#"{"id":"x","component":"Chart","type":"bar","data":[{"x":1,"y":{"@path":"/a"}}]}"#,
            r#"{"a":1}"#,
            "data[0]",
        ),
        (
            r#"{"id":"x","component":"Text","text":"a"}"#,
            r#"{"@path":1}"#,
            "may not start with @",
        ),
        (
            r#"{"id":"x","component":"Text","text":"a"}"#,
            r#"{"a":1e300}"#,
            "out of range",
        ),
        (
            r#"{"id":"x","component":"Text","text":"a"}"#,
            r#"{"a":1,"a":2}"#,
            "repeated key a",
        ),
        (
            r#"{"id":"x","component":"Text","text":"a"}"#,
            "[1]",
            "expected an object",
        ),
    ] {
        let error = single(component, data).expect_err(component);
        assert!(error.contains(needle), "{component} {data}: {error}");
        assert!(error.starts_with("ui"), "{error}");
    }
}

#[test]
fn components_are_one_tree() {
    let text = r#"{"id":"x","component":"Text","text":"a"}"#;
    for (components, needle) in [
        (text.to_owned(), "id root"),
        (r#"{"id":"root","component":"Card","child":"x"}"#.into(), "does not exist"),
        (format!(r#"{{"id":"root","component":"Column","children":["x","x"]}},{text}"#), "exactly one parent"),
        (r#"{"id":"root","component":"Card","child":"root"}"#.into(), "exactly one parent"),
        (format!(r#"{{"id":"root","component":"Divider"}},{text}"#), "x is not reachable"),
        (r#"{"id":"root","component":"Divider"},{"id":"a","component":"Card","child":"b"},{"id":"b","component":"Card","child":"a"}"#.into(), "not reachable"),
        (format!(r#"{{"id":"root","component":"Card","child":"x"}},{text},{text}"#), "two components"),
        (r#"{"id":"root","component":"Button","child":"b","actions":[{"do":"open","page":"[[A]]"}]},{"id":"b","component":"Divider"}"#.into(), "must be a Text or an Icon"),
        (r#"{"id":"__proto__","component":"Divider"}"#.into(), "component-id"),
    ] {
        let body = format!(r#"{{"title":"T","catalog":"basa.basic@1","components":[{components}],"data":{{}}}}"#);
        let error = parse("ui", &body, "", "").expect_err(&components);
        assert!(error.contains(needle), "{components}: {error}");
    }
    let nested = |depth: usize| {
        let cards: Vec<String> = (1..depth)
            .map(|i| {
                let id = if i == 1 {
                    "root".into()
                } else {
                    format!("c{i}")
                };
                format!(r#"{{"id":"{id}","component":"Card","child":"c{}"}}"#, i + 1)
            })
            .collect();
        let body = format!(
            r#"{{"title":"T","catalog":"basa.basic@1","components":[{},{{"id":"c{depth}","component":"Divider"}}],"data":{{}}}}"#,
            cards.join(",")
        );
        parse("ui", &body, "", "")
    };
    assert!(nested(16).is_ok());
    assert!(nested(17).unwrap_err().contains("nest deeper"));
}

#[test]
fn a_button_does_only_what_the_closed_actions_do() {
    for (actions, needle) in [
        (r#"{"do":"trash"}"#, "do must be one of"),
        (r#"{"do":"setData","values":{"n":1}}"#, "pointer"),
        (r#"{"do":"setData","values":{"/n":{"nested":1}}}"#, "values"),
        (r#"{"do":"open","page":"https://example.org"}"#, "wiki-link"),
        (
            r#"{"do":"agent","prompt":"a"},{"do":"open","page":"[[A]]"}"#,
            "only action",
        ),
        (
            r#"{"do":"agent","prompt":"a","tool":"shell"}"#,
            "unsupported field tool",
        ),
    ] {
        let body = format!(
            r#"{{"title":"T","catalog":"basa.basic@1","components":[{{"id":"root","component":"Row","children":["n","b"]}},{{"id":"n","component":"Slider","max":9,"value":{{"@path":"/n"}}}},{{"id":"b","component":"Button","child":"t","actions":[{actions}]}},{{"id":"t","component":"Text","text":"Go"}}],"data":{{"n":1}}}}"#
        );
        let error = parse("ui", &body, "", "").expect_err(actions);
        assert!(error.contains(needle), "{actions}: {error}");
    }
}

/// A widget with these components beside its buttons; each button is `(id, actions)`.
fn with_buttons(components: &[&str], buttons: &[(String, String)], data: &Value) -> String {
    let mut all: Vec<String> = components.iter().map(|text| (*text).to_owned()).collect();
    let mut children: Vec<String> = all
        .iter()
        .map(|text| {
            let component: Value = serde_json::from_str(text).unwrap();
            component["id"].as_str().unwrap().to_owned()
        })
        .collect();
    for (id, actions) in buttons {
        children.push(id.clone());
        all.push(format!(
            r#"{{"id":"{id}","component":"Button","child":"{id}-t","actions":[{actions}]}}"#
        ));
        all.push(format!(
            r#"{{"id":"{id}-t","component":"Text","text":"Go"}}"#
        ));
    }
    all.push(json!({"id":"root","component":"Row","children":children}).to_string());
    format!(
        r#"{{"title":"T","catalog":"basa.basic@1","components":[{}],"data":{data}}}"#,
        all.join(",")
    )
}

fn button(id: &str, actions: &str) -> (String, String) {
    (id.into(), actions.into())
}

#[test]
fn a_press_that_cannot_work_disables_only_its_button() {
    let long = "x".repeat(9000);
    let body = with_buttons(
        &[
            r#"{"id":"n","component":"Slider","max":9,"value":{"@path":"/n"}}"#,
            r#"{"id":"long","component":"TextField","label":"L","value":{"@path":"/long"}}"#,
        ],
        &[
            button("lost", r#"{"do":"setData","values":{"/new":1}}"#),
            button("wrong", r#"{"do":"setData","values":{"/n":"text"}}"#),
            button(
                "big",
                r#"{"do":"setData","values":{"/copy":{"@path":"/long"}}}"#,
            ),
            button("fine", r#"{"do":"setData","values":{"/n":2,"/long":""}}"#),
        ],
        &json!({"n":1,"long":long,"copy":""}),
    );
    let block = parse("ui", &body, "", "").unwrap();
    for (id, needle) in [
        ("lost", "no value at /new"),
        ("wrong", "component n: expected a number"),
        ("big", "would exceed 16384 bytes"),
    ] {
        let values = &block["values"][id];
        assert_eq!(values["actions"], Value::Null, "{id}");
        let reason = values["unavailable"].as_str().unwrap();
        assert!(reason.contains(needle), "{id}: {reason}");
    }
    let page = parse_page(
        format!("```ui\n{body}\n```\n").as_bytes(),
        &NoResolver,
        LIMITS,
    );
    let found = warnings(page.doc.as_ref().unwrap());
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(
        found[0].starts_with("ui: button lost cannot run"),
        "{found:?}"
    );
    // The failed presses left no trace in the data, and the working one makes room for the copy.
    assert_eq!(block["data"]["n"], 1);
    let block = pressed(block, "fine");
    assert_eq!(block["data"], json!({"n":2,"long":"","copy":""}));
    assert!(block["values"]["big"]["actions"].is_array());
}

#[test]
fn a_state_is_saved_whatever_the_next_press_would_do() {
    let options = r#""options":[{"label":"A","value":"a"},{"label":"B","value":"b"}]"#;
    let many = format!(
        r#"{{"id":"many","component":"ChoicePicker","variant":"multipleSelection",{options},"value":{{"@path":"/many"}}}}"#
    );
    let one = format!(
        r#"{{"id":"one","component":"ChoicePicker",{options},"value":{{"@path":"/one"}}}}"#
    );
    let body = with_buttons(
        &[&many, &one],
        &[
            button("both", r#"{"do":"setData","values":{"/many":["a","b"]}}"#),
            button(
                "copy",
                r#"{"do":"setData","values":{"/one":{"@path":"/many"}}}"#,
            ),
        ],
        &json!({"many":["a"],"one":[]}),
    );
    let block = parse("ui", &body, "", "").unwrap();
    assert!(block["values"]["copy"]["actions"].is_array());
    let block = pressed(block, "both");
    assert_eq!(block["data"]["many"], json!(["a", "b"]));
    assert_eq!(block["values"]["copy"]["actions"], Value::Null);
    let block = edited(block, &[("/many", json!(["b"]))]);
    assert_eq!(pressed(block, "copy")["data"]["one"], json!(["b"]));
}

#[test]
fn copies_of_the_data_are_bounded() {
    let buttons: Vec<(String, String)> = (0..24)
        .map(|i| {
            let values: Vec<String> = (0..12)
                .map(|key| format!(r#""/k{key}":{{"@path":"/l"}}"#))
                .collect();
            let values = values.join(",");
            (
                format!("b{i}"),
                format!(r#"{{"do":"setData","values":{{{values}}}}}"#),
            )
        })
        .collect();
    let mut data = json!({"l":vec!["a"; 1000]});
    for key in 0..12 {
        data[format!("k{key}")] = json!(0);
    }
    let note = r#"{"id":"n","component":"Text","text":"T"}"#;
    let body = with_buttons(&[note], &buttons, &data);
    assert!(body.len() <= 16 * 1024, "{}", body.len());
    let block = parse("ui", &body, "", "").unwrap();
    assert!(block["values"].to_string().len() < 128 * 1024);
    let reason = block["values"]["b0"]["unavailable"].as_str().unwrap();
    assert!(reason.contains("128 KiB"), "{reason}");

    let texts: Vec<String> = (0..20)
        .map(|i| format!(r#"{{"id":"t{i}","component":"Text","text":{{"@path":"/a"}}}}"#))
        .collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let body = with_buttons(&texts, &[], &json!({"a":"x".repeat(9000)}));
    let error = parse("ui", &body, "", "").unwrap_err();
    assert!(error.contains("128 KiB"), "{error}");
}

#[test]
fn whole_numbers_keep_all_their_digits() {
    let data = r#"{"n":1234567890123457,"most":9007199254740990}"#;
    for (value, expected) in [
        (
            r#"{"@call":"add","args":{"values":[{"@path":"/n"},1]}}"#,
            1_234_567_890_123_458_i64,
        ),
        (
            r#"{"@call":"round","args":{"value":{"@path":"/n"},"digits":6}}"#,
            1_234_567_890_123_457,
        ),
        (
            r#"{"@call":"add","args":{"values":[{"@path":"/most"},1]}}"#,
            9_007_199_254_740_991,
        ),
        (
            r#"{"@call":"multiply","args":{"values":[3,{"@call":"divide","args":{"a":1,"b":3}}]}}"#,
            1,
        ),
    ] {
        assert_eq!(stat(value, data), json!(expected), "{value}");
    }
}

#[test]
fn other_versions_and_oversized_widgets_are_not_read() {
    let newer = EXAMPLE.replace("basa.basic@1", "basa.basic@2");
    assert!(
        parse("ui", &newer, "", "")
            .unwrap_err()
            .starts_with("ui.catalog")
    );
    let mut block = parse("ui", EXAMPLE, "", "").unwrap();
    block["title"] = json!("x".repeat(17 * 1024));
    assert_eq!(canonical(&block), None);
    let mut block = parse("ui", EXAMPLE, "", "").unwrap();
    block["data"]["people"] = json!("four");
    assert_eq!(canonical(&block), None);
}

#[test]
fn canonical_text_is_stable_and_reads_back() {
    for body in fences(PAGE) {
        let block = parse("ui", body, "", "").unwrap();
        let text = canonical(&block).unwrap();
        let again = parse("ui", &text, "", "").unwrap();
        for key in ["title", "components", "data", "values"] {
            assert_eq!(again[key], block[key], "{key}\n{text}");
        }
        assert_eq!(again["summary"], summary(&block).as_str());
        assert_eq!(canonical(&again).unwrap(), text);
    }
}

#[test]
fn a_page_keeps_the_source_of_its_widgets() {
    let source = format!("{PAGE}\nNeighbour\n").replace('\n', "\r\n");
    let page = parse_page(source.as_bytes(), &NoResolver, LIMITS);
    let mut doc = page.doc.clone().unwrap();
    assert!(warnings(&doc).is_empty(), "{:?}", warnings(&doc));
    assert_eq!(doc.children().iter().filter_map(node_summary).count(), 4);
    let last = doc.content.as_mut().unwrap().last_mut().unwrap();
    last.content.as_mut().unwrap()[0].text = Some("Changed".into());
    let written = write_back(source.as_bytes(), &page, &doc, &NoNamer, &NoResolver).unwrap();
    assert_eq!(written, source.replace("Neighbour", "Changed").as_bytes());
}
