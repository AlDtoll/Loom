use loom_runtime::environment::{Answer, FactHost, Query};
use loom_runtime::model::Value;
use loom_runtime::values::{Result, Values};
use std::collections::HashMap;
use std::sync::Mutex;

type Clusters = &'static [(u32, u32, bool)];

pub struct Letters(Mutex<HashMap<String, Clusters>>);

pub static LETTERS: std::sync::LazyLock<Letters> =
    std::sync::LazyLock::new(|| Letters(Mutex::new(HashMap::new())));

fn clusters(text: &str) -> Clusters {
    let mut found: Vec<(u32, u32, bool)> = Vec::new();
    let mut joins = false;
    for (at, c) in text.char_indices() {
        let end = (at + c.len_utf8()) as u32;
        let extends = matches!(c as u32, 0x300..=0x36f | 0x200d | 0xfe0f | 0x1f3fb..=0x1f3ff);
        match found.last_mut() {
            Some(last) if extends || joins => last.0 = end,
            _ => found.push((end, c as u32, c.is_whitespace())),
        }
        joins = c == '\u{200d}';
    }
    Vec::leak(found)
}

impl FactHost for Letters {
    fn resolve(&self, values: Values<'_>, queries: &[Query<'_>]) -> Result<Vec<Answer<'_>>> {
        let mut known = self.0.lock().unwrap();
        let mut of = |value: Option<&Value>| -> Result<Clusters> {
            let Some(&Value::String(id)) = value else { return Ok(&[]) };
            let text = values.string(id)?;
            if let Some(&found) = known.get(text) {
                return Ok(found);
            }
            let found = clusters(text);
            known.insert(text.to_owned(), found);
            Ok(found)
        };
        let answer = |q: &Query<'_>| {
            Ok(Answer::Graphemes(of(q.arguments.first())?, of(q.arguments.get(1))?))
        };
        queries.iter().map(answer).collect()
    }
}
