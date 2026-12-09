//! The shape of a JSON reply: what the contract records instead of values.

use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Shape {
    Null,
    Bool,
    Int,
    Num,
    Str,
    /// Object: every key with the shape of its value.
    Obj(BTreeMap<String, Shape>),
    /// Array: the union of its elements' shapes; `None` for an array that was empty.
    Arr(Option<Box<Shape>>),
    /// Alternatives that cannot merge into one (a nullable value, mixed elements), at least two.
    Any(BTreeSet<Shape>),
}

impl Shape {
    pub fn of(value: &Value) -> Shape {
        match value {
            Value::Null => Shape::Null,
            Value::Bool(_) => Shape::Bool,
            Value::Number(n) => {
                if n.is_i64() || n.is_u64() {
                    Shape::Int
                } else {
                    Shape::Num
                }
            }
            Value::String(_) => Shape::Str,
            Value::Object(map) => {
                Shape::Obj(map.iter().map(|(k, v)| (k.clone(), Shape::of(v))).collect())
            }
            Value::Array(items) => {
                let mut union: Option<Shape> = None;
                for item in items {
                    let s = Shape::of(item);
                    union = Some(match union {
                        None => s,
                        Some(u) => u.join(s),
                    });
                }
                Shape::Arr(union.map(Box::new))
            }
        }
    }

    fn alternatives(self) -> Vec<Shape> {
        match self {
            Shape::Any(set) => set.into_iter().collect(),
            other => vec![other],
        }
    }

    /// The smallest shape that holds both: objects merge key by key, arrays merge their
    /// elements, anything else becomes alternatives.
    pub fn join(self, other: Shape) -> Shape {
        let mut obj: Option<BTreeMap<String, Shape>> = None;
        let mut arr: Option<Option<Box<Shape>>> = None;
        let mut rest: BTreeSet<Shape> = BTreeSet::new();
        for s in self.alternatives().into_iter().chain(other.alternatives()) {
            match s {
                Shape::Obj(m) => {
                    let mut merged = obj.take().unwrap_or_default();
                    for (k, v) in m {
                        let v = match merged.remove(&k) {
                            Some(old) => old.join(v),
                            None => v,
                        };
                        merged.insert(k, v);
                    }
                    obj = Some(merged);
                }
                Shape::Arr(e) => {
                    arr = Some(match (arr.take(), e) {
                        (None, e) => e,
                        (Some(None), e) => e,
                        (Some(Some(a)), None) => Some(a),
                        (Some(Some(a)), Some(b)) => Some(Box::new(a.join(*b))),
                    });
                }
                scalar => {
                    rest.insert(scalar);
                }
            }
        }
        if let Some(m) = obj {
            rest.insert(Shape::Obj(m));
        }
        if let Some(e) = arr {
            rest.insert(Shape::Arr(e));
        }
        if rest.len() == 1 {
            rest.into_iter().next().unwrap()
        } else {
            Shape::Any(rest)
        }
    }

    /// The recorded form: scalars are their JSON type names, composites are tagged objects
    /// (`object`, `array`, `any_of`), so a reply key can never be mistaken for a tag.
    pub fn to_json(&self) -> Value {
        match self {
            Shape::Null => json!("null"),
            Shape::Bool => json!("boolean"),
            Shape::Int => json!("integer"),
            Shape::Num => json!("number"),
            Shape::Str => json!("string"),
            Shape::Obj(m) => {
                let mut o = Map::new();
                for (k, v) in m {
                    o.insert(k.clone(), v.to_json());
                }
                json!({ "object": Value::Object(o) })
            }
            Shape::Arr(None) => json!({ "array": null }),
            Shape::Arr(Some(e)) => json!({ "array": e.to_json() }),
            Shape::Any(set) => {
                json!({ "any_of": set.iter().map(Shape::to_json).collect::<Vec<_>>() })
            }
        }
    }

    pub fn from_json(value: &Value) -> Result<Shape, String> {
        match value {
            Value::String(s) => match s.as_str() {
                "null" => Ok(Shape::Null),
                "boolean" => Ok(Shape::Bool),
                "integer" => Ok(Shape::Int),
                "number" => Ok(Shape::Num),
                "string" => Ok(Shape::Str),
                other => Err(format!("unknown scalar shape {other}")),
            },
            Value::Object(m) if m.len() == 1 => {
                let (tag, inner) = m.iter().next().unwrap();
                match tag.as_str() {
                    "object" => {
                        let fields = inner.as_object().ok_or("object shape without fields")?;
                        let mut out = BTreeMap::new();
                        for (k, v) in fields {
                            out.insert(k.clone(), Shape::from_json(v)?);
                        }
                        Ok(Shape::Obj(out))
                    }
                    "array" if inner.is_null() => Ok(Shape::Arr(None)),
                    "array" => Ok(Shape::Arr(Some(Box::new(Shape::from_json(inner)?)))),
                    "any_of" => {
                        let items = inner.as_array().ok_or("any_of without a list")?;
                        let mut set = BTreeSet::new();
                        for i in items {
                            set.insert(Shape::from_json(i)?);
                        }
                        Ok(Shape::Any(set))
                    }
                    other => Err(format!("unknown shape tag {other}")),
                }
            }
            other => Err(format!("not a shape: {other}")),
        }
    }

    /// Why `current` does not hold everything `self` (the recorded shape) records: one line per
    /// path. Empty when it does. New keys in `current` are allowed.
    pub fn missing_in(&self, current: &Shape) -> Vec<String> {
        let mut problems = Vec::new();
        self.check(current, "$", &mut problems);
        problems
    }

    fn describe(&self) -> String {
        match self {
            Shape::Obj(_) => "object".into(),
            Shape::Arr(_) => "array".into(),
            Shape::Any(set) => set
                .iter()
                .map(Shape::describe)
                .collect::<Vec<_>>()
                .join("|"),
            scalar => match scalar.to_json() {
                Value::String(s) => s,
                _ => String::new(),
            },
        }
    }

    fn check(&self, current: &Shape, path: &str, problems: &mut Vec<String>) {
        if let Shape::Any(members) = self {
            for m in members {
                m.check(current, path, problems);
            }
            return;
        }
        let candidates: Vec<&Shape> = match current {
            Shape::Any(set) => set.iter().collect(),
            other => vec![other],
        };
        match self {
            Shape::Obj(recorded) => {
                let Some(Shape::Obj(now)) = candidates.iter().find(|c| matches!(c, Shape::Obj(_)))
                else {
                    problems.push(format!(
                        "{path}: was an object, is now {}",
                        current.describe()
                    ));
                    return;
                };
                for (key, shape) in recorded {
                    match now.get(key) {
                        Some(n) => shape.check(n, &format!("{path}.{key}"), problems),
                        None => problems.push(format!("{path}.{key}: key removed")),
                    }
                }
            }
            Shape::Arr(recorded) => {
                let Some(Shape::Arr(now)) = candidates.iter().find(|c| matches!(c, Shape::Arr(_)))
                else {
                    problems.push(format!(
                        "{path}: was an array, is now {}",
                        current.describe()
                    ));
                    return;
                };
                if let Some(e) = recorded {
                    match now {
                        Some(n) => e.check(n, &format!("{path}[]"), problems),
                        None => problems.push(format!("{path}[]: elements removed")),
                    }
                }
            }
            scalar => {
                if !candidates.contains(&scalar) {
                    problems.push(format!(
                        "{path}: was {}, is now {}",
                        scalar.describe(),
                        current.describe()
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrays_merge_their_elements_and_nullable_values_become_alternatives() {
        let s =
            Shape::of(&json!({ "rows": [{ "a": 1, "b": null }, { "a": 2, "b": "x", "c": true }] }));
        let want = json!({ "object": { "rows": { "array": { "object": {
            "a": "integer",
            "b": { "any_of": ["null", "string"] },
            "c": "boolean"
        } } } } });
        assert_eq!(s.to_json(), want);
        assert_eq!(Shape::from_json(&want).unwrap(), s);
    }

    #[test]
    fn a_new_key_is_allowed_and_a_missing_or_retyped_one_is_not() {
        let recorded = Shape::of(&json!({ "a": 1, "b": { "c": "x" } }));
        assert!(
            recorded
                .missing_in(&Shape::of(
                    &json!({ "a": 2, "b": { "c": "y", "d": 1 }, "e": [] })
                ))
                .is_empty()
        );
        assert_eq!(
            recorded
                .missing_in(&Shape::of(&json!({ "a": 1, "b": {} })))
                .len(),
            1
        );
        assert_eq!(
            recorded
                .missing_in(&Shape::of(&json!({ "a": "1", "b": { "c": "x" } })))
                .len(),
            1
        );
    }
}
