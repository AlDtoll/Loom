use crate::{
    Record, Value,
    scenario::{Scenario, Scenarios},
};
use loom_compiler::Document;

pub const CASES: &[&str] = &[
    "default", "empty", "loading", "full", "long", "error", "small", "large", "day", "night", "rtl",
];
pub const UNAVAILABLE: &str = "no matching mock data or named case";

fn change(value: &Value, key: &str, case: &str, changed: &mut bool) -> Value {
    match value {
        Value::List(items) => Value::list(
            items
                .iter()
                .map(|v| change(v, key, case, changed))
                .collect(),
        ),
        Value::Record(fields) => Value::Record(Record::from_pairs(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), change(v, k, case, changed))),
        )),
        Value::Bool(_)
            if case == "loading"
                && matches!(
                    key.to_ascii_lowercase().as_str(),
                    "loading" | "isloading" | "pending"
                ) =>
        {
            *changed = true;
            Value::Bool(true)
        }
        Value::String(_) | Value::Bool(_)
            if case == "error"
                && matches!(
                    key.to_ascii_lowercase().as_str(),
                    "error" | "failed" | "haserror"
                ) =>
        {
            *changed = true;
            if value.as_str().is_some() {
                Value::string("Unavailable")
            } else {
                Value::Bool(true)
            }
        }
        Value::String(s)
            if case == "long"
                && !s.is_empty()
                && !s.contains("://")
                && matches!(
                    key.to_ascii_lowercase().as_str(),
                    "text"
                        | "title"
                        | "subtitle"
                        | "heading"
                        | "body"
                        | "caption"
                        | "label"
                        | "description"
                        | "placeholder"
                        | "name"
                ) =>
        {
            *changed = true;
            Value::string(&format!(
                "{s} · Additional information and preferences for this item"
            ))
        }
        _ => value.clone(),
    }
}

fn resize(v: &Value, count: usize, rng: &mut u64) -> Value {
    match v {
        Value::Record(fields) => Value::Record(Record::from_pairs(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), resize(v, count, rng))),
        )),
        Value::List(list) if !list.is_empty() && list.iter().all(|v| v.as_record().is_some()) => {
            Value::list(
                (0..count)
                    .map(|i| {
                        let row = &list[i % list.len()];
                        if i < list.len() {
                            return row.clone();
                        }
                        let fields = row.as_record().unwrap();
                        Value::Record(Record::from_pairs(fields.iter().map(|(k, v)| {
                            let value = match v {
                                Value::String(s) if &**k == "id" => {
                                    Value::string(&format!("{s}-{i}"))
                                }
                                Value::Int(_) if &**k == "id" => Value::Int(1_000_000 + i as i64),
                                Value::String(s) if s.contains(' ') => {
                                    *rng = rng
                                        .wrapping_mul(6364136223846793005)
                                        .wrapping_add(1442695040888963407);
                                    let count = 1 + ((*rng >> 33) % 3) as usize;
                                    Value::string(&vec![s.as_ref(); count].join(" "))
                                }
                                _ => v.clone(),
                            };
                            (k.clone(), value)
                        })))
                    })
                    .collect(),
            )
        }
        _ => v.clone(),
    }
}

pub fn select(cases: &Scenarios, case: &str, doc: &Document) -> Result<Scenario, String> {
    if let Ok(named) = cases.resolve(case) {
        return Ok(named.clone());
    }
    let mut base = cases.resolve("default")?.clone();
    match case {
        "small" | "large" => {
            let (w, h) = if case == "small" {
                (320., 480.)
            } else {
                (1024., 960.)
            };
            base.width = Some(w);
            base.height = Some(h);
        }
        "day" | "night" => base.theme = Some(if case == "day" { "light" } else { "dark" }.into()),
        "rtl" => base.direction = Some("rtl".into()),
        "loading" | "error" => {
            let mut changed = false;
            for (name, v) in base.state.iter_mut().chain(base.libraries.iter_mut()) {
                *v = change(v, name, case, &mut changed);
            }
            if !changed {
                return Err(UNAVAILABLE.into());
            }
        }
        "long" | "empty" | "full" => {
            let mut rng = 0x5eed;
            for slot in &doc.state {
                let name = slot.name.as_ref();
                if case == "long"
                    && let Some(v) = base.update.remove(name)
                {
                    base.state.insert(name.to_owned(), v);
                }
                let value = base.state.get(name).unwrap_or(&slot.initial);
                let new = if case == "long" {
                    change(value, name, case, &mut false)
                } else {
                    resize(value, if case == "empty" { 0 } else { 12 }, &mut rng)
                };
                if *value != new {
                    base.state.insert(name.to_owned(), new);
                }
            }
        }
        _ => return Err("no such case".into()),
    }
    Ok(base)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn variants_preserve_the_template() {
        let value = crate::json::parse(r#"{"nested":{"loading":false,"error":""}}"#).unwrap();
        use crate::protocol::Fields;
        let mut changed = false;
        assert!(
            change(&value, "", "loading", &mut changed)
                .field("nested")
                .field("loading")
                .is_truthy()
        );
        assert!(changed);
        assert!(!value.field("nested").field("loading").is_truthy());
        assert_eq!(
            change(&value, "", "error", &mut changed)
                .field("nested")
                .string("error"),
            Some("Unavailable")
        );
        let list = crate::json::parse(r#"[{"id":"x","title":"This text"}]"#).unwrap();
        assert_eq!(
            resize(&list, 12, &mut 0x5eed).as_list().unwrap()[11].string("id"),
            Some("x-11")
        );
        assert_eq!(resize(&list, 0, &mut 0x5eed).as_list().unwrap().len(), 0);
    }
}
