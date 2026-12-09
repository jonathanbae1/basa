//! Tests of the aggregate functions: each function type, the empty set and
//! the cells that are not numbers.

use super::*;
use crate::model::{PropDef, PropType, SelectOption};

fn n(x: f64) -> PropValue {
    PropValue::Number(x)
}
fn t(s: &str) -> PropValue {
    PropValue::Text(s.into())
}
fn l(items: &[&str]) -> PropValue {
    PropValue::List(items.iter().map(std::string::ToString::to_string).collect())
}
fn run(function: &str, kind: &str, cells: &[PropValue]) -> PropValue {
    aggregate(function, Some(kind), None, cells).unwrap()
}

#[test]
fn every_function_has_notions_name_and_a_result_kind() {
    assert_eq!(FUNCTIONS.len(), 21);
    for name in [
        "showOriginal",
        "countAll",
        "countValues",
        "countUnique",
        "countEmpty",
        "countNotEmpty",
        "percentEmpty",
        "percentNotEmpty",
        "sum",
        "average",
        "median",
        "min",
        "max",
        "range",
        "earliest",
        "latest",
        "dateRange",
        "checked",
        "unchecked",
        "percentChecked",
        "percentUnchecked",
    ] {
        assert!(is_function(name), "{name}");
    }
    assert!(!is_function("total"));
    assert_eq!(result_kind("sum"), "number");
    assert_eq!(result_kind("earliest"), "date");
    assert_eq!(result_kind("latest"), "date");
    assert_eq!(result_kind("showOriginal"), "text");
    assert_eq!(result_kind("dateRange"), "number");
}

#[test]
fn the_functions_offered_depend_on_the_type() {
    let number = functions_for("number");
    for f in [
        "sum",
        "average",
        "median",
        "min",
        "max",
        "range",
        "countAll",
        "percentEmpty",
        "showOriginal",
    ] {
        assert!(number.contains(&f), "{f}");
    }
    assert!(!number.contains(&"earliest"));
    assert!(!number.contains(&"checked"));
    for kind in ["date", "created", "edited"] {
        let date = functions_for(kind);
        assert!(
            date.contains(&"earliest") && date.contains(&"latest") && date.contains(&"dateRange"),
            "{kind}"
        );
        assert!(!date.contains(&"sum"));
    }
    let checkbox = functions_for("checkbox");
    assert_eq!(
        checkbox,
        [
            "showOriginal",
            "countAll",
            "checked",
            "unchecked",
            "percentChecked",
            "percentUnchecked"
        ]
    );
    for kind in [
        "text",
        "url",
        "select",
        "multiSelect",
        "relation",
        "title",
        "rollup",
        "formula",
    ] {
        assert_eq!(
            functions_for(kind),
            [
                "showOriginal",
                "countAll",
                "countValues",
                "countUnique",
                "countEmpty",
                "countNotEmpty",
                "percentEmpty",
                "percentNotEmpty"
            ],
            "{kind}"
        );
    }
    assert!(functions_for("button").is_empty());
    // every name offered exists
    for kind in ["number", "date", "checkbox", "text"] {
        assert!(functions_for(kind).iter().all(|f| is_function(f)));
    }
}

#[test]
fn over_an_empty_list_the_counts_are_zero_and_the_rest_is_empty() {
    for function in [
        "countAll",
        "countValues",
        "countUnique",
        "countEmpty",
        "countNotEmpty",
        "checked",
        "unchecked",
    ] {
        assert_eq!(
            aggregate(function, None, None, &[]),
            Ok(n(0.0)),
            "{function}"
        );
    }
    for function in [
        "showOriginal",
        "percentEmpty",
        "percentNotEmpty",
        "percentChecked",
        "percentUnchecked",
        "sum",
        "average",
        "median",
        "min",
        "max",
        "range",
        "earliest",
        "latest",
        "dateRange",
    ] {
        assert_eq!(
            aggregate(function, None, None, &[]),
            Ok(PropValue::Null),
            "{function}"
        );
    }
}

#[test]
fn counting_and_percentages() {
    let cells = [t("a"), PropValue::Null, t("a"), t(""), t("b")];
    assert_eq!(run("countAll", "text", &cells), n(5.0));
    assert_eq!(run("countEmpty", "text", &cells), n(2.0));
    assert_eq!(run("countNotEmpty", "text", &cells), n(3.0));
    assert_eq!(run("countValues", "text", &cells), n(3.0));
    assert_eq!(run("countUnique", "text", &cells), n(2.0));
    assert_eq!(run("percentEmpty", "text", &cells), n(40.0));
    assert_eq!(run("percentNotEmpty", "text", &cells), n(60.0));
    // a list counts each of its items; zero is a value
    let tags = [l(&["x", "y"]), l(&["y"]), PropValue::Null, l(&[])];
    assert_eq!(run("countValues", "multiSelect", &tags), n(3.0));
    assert_eq!(run("countUnique", "multiSelect", &tags), n(2.0));
    assert_eq!(run("countNotEmpty", "multiSelect", &tags), n(2.0));
    assert_eq!(
        run("countEmpty", "number", &[n(0.0), PropValue::Null]),
        n(1.0)
    );
}

#[test]
fn numbers_skip_what_is_not_a_number() {
    let cells = [n(4.0), PropValue::Null, t("x"), n(10.0), n(1.0), n(1.0)];
    assert_eq!(run("sum", "number", &cells), n(16.0));
    assert_eq!(run("average", "number", &cells), n(4.0));
    assert_eq!(run("median", "number", &cells), n(2.5));
    assert_eq!(run("min", "number", &cells), n(1.0));
    assert_eq!(run("max", "number", &cells), n(10.0));
    assert_eq!(run("range", "number", &cells), n(9.0));
    // an odd count has a middle
    assert_eq!(run("median", "number", &[n(5.0), n(1.0), n(3.0)]), n(3.0));
    // rows but no number: the sum is 0, the others are empty
    let none = [PropValue::Null, t("x")];
    assert_eq!(run("sum", "number", &none), n(0.0));
    // and it is +0: `-0` would show as `-0` once serialised
    assert!(matches!(run("sum", "number", &none), PropValue::Number(x) if x.is_sign_positive()));
    for function in ["average", "median", "min", "max", "range"] {
        assert_eq!(
            run(function, "number", &none),
            PropValue::Null,
            "{function}"
        );
    }
    // a negative minimum, and a non-finite number is not a number
    assert_eq!(
        run("min", "number", &[n(-2.0), n(3.0), n(f64::NAN)]),
        n(-2.0)
    );
}

#[test]
fn checkboxes() {
    let cells = [
        PropValue::Bool(true),
        PropValue::Bool(false),
        PropValue::Null,
        PropValue::Bool(true),
    ];
    assert_eq!(run("checked", "checkbox", &cells), n(2.0));
    assert_eq!(run("unchecked", "checkbox", &cells), n(2.0));
    assert_eq!(run("percentChecked", "checkbox", &cells), n(50.0));
    assert_eq!(run("percentUnchecked", "checkbox", &cells), n(50.0));
    assert_eq!(run("countAll", "checkbox", &cells), n(4.0));
}

#[test]
fn dates_by_start_end_and_range() {
    let cells = [
        t("2026-03-10"),
        t("2026-01-05/2026-01-20"),
        PropValue::Null,
        t("2026-02-01T09:30"),
    ];
    assert_eq!(run("earliest", "date", &cells), t("2026-01-05"));
    assert_eq!(run("latest", "date", &cells), t("2026-03-10"));
    // from the earliest start to the latest end, in days
    assert_eq!(run("dateRange", "date", &cells), n(64.0));
    // the end of a range counts for the latest
    assert_eq!(
        run(
            "latest",
            "date",
            &[t("2026-01-05/2026-04-01"), t("2026-03-10")]
        ),
        t("2026-04-01")
    );
    // a time is kept when the date has one
    assert_eq!(
        run(
            "earliest",
            "date",
            &[t("2026-02-01T09:30"), t("2026-02-01T08:15")]
        ),
        t("2026-02-01T08:15")
    );
    // no date in the cells: empty
    assert_eq!(
        run("earliest", "date", &[PropValue::Null, t("soon")]),
        PropValue::Null
    );
    // created and edited are milliseconds
    let ms = |day: f64| n(day * 86_400_000.0);
    assert_eq!(
        run("earliest", "created", &[ms(20_000.0), ms(19_000.0)]),
        t("2022-01-08T00:00")
    );
    assert_eq!(
        run("dateRange", "edited", &[ms(20_000.0), ms(19_000.0)]),
        n(1000.0)
    );
}

#[test]
fn show_original_lists_what_the_cells_show() {
    let status = PropDef {
        options: vec![
            SelectOption {
                id: "s1".into(),
                name: "Todo".into(),
                color: "gray".into(),
            },
            SelectOption {
                id: "s2".into(),
                name: "Done".into(),
                color: "green".into(),
            },
        ],
        ..PropDef {
            id: "s".into(),
            name: "S".into(),
            kind: PropType::Select,
            ..PropDef::default()
        }
    };
    let shown = aggregate(
        "showOriginal",
        Some("select"),
        Some(&status),
        &[t("s2"), PropValue::Null, t("s1")],
    );
    assert_eq!(shown, Ok(l(&["Done", "Todo"])));
    let tags = PropDef {
        kind: PropType::MultiSelect,
        options: status.options.clone(),
        ..status.clone()
    };
    let shown = aggregate(
        "showOriginal",
        Some("multiSelect"),
        Some(&tags),
        &[l(&["s1", "s2"]), l(&["s2"])],
    );
    assert_eq!(shown, Ok(l(&["Todo", "Done", "Done"])));
    // numbers show as the property formats them
    let money = PropDef {
        number_format: Some("commas".into()),
        ..PropDef {
            id: "m".into(),
            name: "M".into(),
            kind: PropType::Number,
            ..PropDef::default()
        }
    };
    assert_eq!(
        aggregate(
            "showOriginal",
            Some("number"),
            Some(&money),
            &[n(1234.0), n(5.0)]
        ),
        Ok(l(&["1,234", "5"]))
    );
    // nothing to show is empty
    assert_eq!(
        run("showOriginal", "text", &[PropValue::Null, t("")]),
        PropValue::Null
    );
}

#[test]
fn a_function_the_type_does_not_offer_or_does_not_exist_is_an_error() {
    assert_eq!(
        aggregate("sum", Some("text"), None, &[t("a")]),
        Err("sum is not available for a text property".into())
    );
    assert_eq!(
        aggregate("checked", Some("number"), None, &[n(1.0)]),
        Err("checked is not available for a number property".into())
    );
    assert_eq!(
        aggregate("total", None, None, &[]),
        Err("total is not a calculation".into())
    );
    // without a type any known function runs
    assert_eq!(aggregate("sum", None, None, &[n(1.0), n(2.0)]), Ok(n(3.0)));
}
