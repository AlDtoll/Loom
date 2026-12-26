use super::{
    frame::Writer,
    input::{list, packet, text},
};
use loom_runtime::{
    host::{LibraryCall, LibraryHost},
    model::Value,
    session::Input,
    values::{Error, Result},
};
use std::{
    collections::{BTreeSet, HashMap},
    sync::Mutex,
};

#[derive(Default)]
struct Pending {
    bytes: usize,
    keys: BTreeSet<Vec<u8>>,
}

#[derive(Default)]
pub(super) struct Library {
    answers: std::sync::RwLock<HashMap<Vec<u8>, Vec<u8>>>,
    pending: Option<Mutex<Pending>>,
}

fn input(w: &mut Writer, v: Input<'_>) -> Option<()> {
    match v {
        Input::Null => w.byte(0),
        Input::Bool(b) => w.byte(if b { 2 } else { 1 }),
        Input::Int(i) => {
            w.byte(3)?;
            w.put(&i.to_le_bytes())
        }
        Input::Double(d) => {
            w.byte(4)?;
            w.floats(&[d])
        }
        Input::Text(t) => {
            w.byte(5)?;
            w.string(t)
        }
        Input::List(items) => {
            w.byte(6)?;
            w.count(items.len())?;
            for &item in items {
                input(w, item)?;
            }
            Some(())
        }
        Input::Record(fields) => {
            w.byte(7)?;
            w.count(fields.len())?;
            for &(name, value) in fields {
                w.string(name)?;
                input(w, value)?;
            }
            Some(())
        }
    }
}

impl Library {
    pub(super) fn new(rows: &[Input<'_>], discover: bool) -> Option<Self> {
        let mut host = Self {
            pending: discover.then(Default::default),
            ..Default::default()
        };
        let mut budget: usize = 16 << 20;
        for &row in rows {
            let &[name, args, answer] = list(row)? else {
                return None;
            };
            let mut key = Writer(Vec::new());
            key.string(text(name)?)?;
            let args = list(args)?;
            key.count(args.len())?;
            for &arg in args {
                input(&mut key, arg)?;
            }
            let mut value = Writer(b"LPI1".to_vec());
            input(&mut value, answer)?;
            budget = budget.checked_sub(key.0.len() + value.0.len() + 64)?;
            if host
                .answers
                .get_mut()
                .ok()?
                .insert(key.0, value.0)
                .is_some()
            {
                return None;
            }
        }
        Some(host)
    }

    pub(super) fn replace(&self, rows: &[Input<'_>]) -> Option<()> {
        if rows.is_empty() {
            return Some(());
        }
        let updates = Self::new(rows, false)?.answers.into_inner().ok()?;
        let mut answers = self.answers.write().ok()?;
        let bytes = answers
            .iter()
            .filter(|(k, _)| !updates.contains_key(*k))
            .chain(updates.iter())
            .try_fold(0usize, |used, (k, v)| {
                used.checked_add(k.len() + v.len() + 64)
            })?;
        if bytes > 16 << 20 {
            return None;
        }
        answers.extend(updates);
        Some(())
    }

    pub(super) fn requests(&self) -> Option<Option<Vec<u8>>> {
        let Some(pending) = &self.pending else {
            return Some(None);
        };
        let pending = pending.lock().ok()?;
        if pending.keys.is_empty() {
            return Some(None);
        }
        let mut w = Writer(b"LPQ1".to_vec());
        w.count(pending.keys.len())?;
        for key in &pending.keys {
            w.put(key)?;
        }
        Some(Some(w.0))
    }
}

impl LibraryHost for Library {
    fn resolve(&self, name: &str, args: &[Value], call: &mut LibraryCall<'_, '_>) -> Result<()> {
        let limit = || Error::Limit("host library batch");
        let mut key = Writer(Vec::new());
        key.string(name).ok_or_else(limit)?;
        key.count(args.len()).ok_or_else(limit)?;
        for &arg in args {
            key.value(call.values(), arg, 0).ok_or_else(limit)?;
        }
        if let Some(answer) = self
            .answers
            .read()
            .map_err(|_| Error::PageFault)?
            .get(&key.0)
        {
            return packet(answer, |input| Some(call.answer(input)))
                .ok_or(Error::InvalidReference)?;
        }
        if let Some(pending) = &self.pending {
            let mut pending = pending.lock().map_err(|_| Error::PageFault)?;
            if !pending.keys.contains(&key.0) {
                let bytes = pending
                    .bytes
                    .checked_add(key.0.len() + 64)
                    .ok_or_else(limit)?;
                if bytes > 16 << 20 {
                    return Err(limit());
                }
                pending.bytes = bytes;
                pending.keys.insert(key.0);
            }
            call.answer(Input::Null)?;
        }
        Ok(())
    }
}
