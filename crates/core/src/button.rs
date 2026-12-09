//! Closed, data-only actions for button blocks and properties.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ButtonDef {
    pub label: String,
    pub actions: Vec<ButtonAction>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
pub enum ButtonAction {
    Add {
        into: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        template: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        values: Option<Map<String, Value>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        open: Option<bool>,
    },
    Set {
        values: Map<String, Value>,
    },
    Insert {
        markdown: String,
    },
    Open {
        page: String,
    },
}

fn link(value: &str) -> bool {
    value
        .strip_prefix("[[")
        .and_then(|s| s.strip_suffix("]]"))
        .is_some_and(|s| !s.trim().is_empty() && !s.contains(['[', ']']))
}

fn values_valid(values: &Map<String, Value>) -> bool {
    values.values().all(|value| match value {
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => true,
        Value::Array(items) => items.iter().all(Value::is_string),
        Value::Object(_) => false,
    })
}

/// Parse and validate a button definition, returning a human-readable reason on refusal.
pub fn parse_button(json: &str) -> Result<ButtonDef, String> {
    let button: ButtonDef = serde_json::from_str(json).map_err(|error| error.to_string())?;
    for (index, action) in button.actions.iter().enumerate() {
        let valid = match action {
            ButtonAction::Add {
                into,
                template,
                values,
                ..
            } => {
                link(into)
                    && template.as_deref().is_none_or(link)
                    && values.as_ref().is_none_or(values_valid)
            }
            ButtonAction::Open { page } => link(page),
            ButtonAction::Set { values } => values_valid(values),
            ButtonAction::Insert { .. } => true,
        };
        if !valid {
            return Err(format!("action {}: expected a page link", index + 1));
        }
    }
    Ok(button)
}

#[cfg(test)]
mod tests {
    use super::parse_button;
    #[test]
    fn button_closed_actions() {
        for action in [
            r#"{"do":"add","into":"[[DB]]","template":"[[T]]","values":{"A":1},"open":true}"#,
            r#"{"do":"set","values":{"A":"@today"}}"#,
            r#"{"do":"insert","markdown":"hello"}"#,
            r#"{"do":"open","page":"[[P]]"}"#,
        ] {
            assert!(parse_button(&format!(r#"{{"label":"Go","actions":[{action}]}}"#)).is_ok());
        }
        for action in [
            r#"{"do":"trash"}"#,
            r#"{"do":"open","page":"no"}"#,
            r#"{"do":"insert","markdown":"x","script":"bad"}"#,
        ] {
            assert!(parse_button(&format!(r#"{{"label":"Go","actions":[{action}]}}"#)).is_err());
        }
    }

    #[test]
    fn button_fences_preserve_bytes_when_neighbour_changes() {
        use crate::envelope::{LIMITS, parse_page};
        use crate::markdown::{NoNamer, NoResolver, writeback::write_back};
        for fence in ["```", "~~~~", "````"] {
            for newline in ["\n", "\r\n"] {
                let source = format!(
                    "{fence}button{newline}{{\"label\":\"`` `\",\"actions\":[]}}{newline}{fence}{newline}{newline}after{newline}"
                );
                let page = parse_page(source.as_bytes(), &NoResolver, LIMITS);
                let mut doc = page.doc.clone().unwrap();
                assert_eq!(doc.children()[0].kind, "button");
                assert_eq!(
                    doc.children()[0]
                        .attr("valid")
                        .and_then(serde_json::Value::as_bool),
                    Some(true)
                );
                let same =
                    write_back(source.as_bytes(), &page, &doc, &NoNamer, &NoResolver).unwrap();
                assert_eq!(same, source.as_bytes());
                doc.content.as_mut().unwrap()[1].content.as_mut().unwrap()[0].text =
                    Some("changed".into());
                let changed =
                    write_back(source.as_bytes(), &page, &doc, &NoNamer, &NoResolver).unwrap();
                let prefix = source.find("after").unwrap();
                assert!(changed.starts_with(&source.as_bytes()[..prefix]));
            }
        }
        for json in ["{", r#"{"label":"Bad","actions":[{"do":"trash"}]}"#] {
            let source = format!("```button\n{json}\n```\n");
            let page = parse_page(source.as_bytes(), &NoResolver, LIMITS);
            let doc = page.doc.as_ref().unwrap();
            assert_eq!(
                doc.children()[0]
                    .attr("valid")
                    .and_then(serde_json::Value::as_bool),
                Some(false)
            );
            assert_eq!(
                write_back(source.as_bytes(), &page, doc, &NoNamer, &NoResolver).unwrap(),
                source.as_bytes()
            );
        }
    }
}
