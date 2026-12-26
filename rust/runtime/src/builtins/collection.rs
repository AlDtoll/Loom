use super::numeric::exact_int;
use crate::binary::Constants;
use crate::model::{
    TableRange,
    Value::{self, *},
};
use crate::values::{Arena, COLLECTION_LIMIT, Error, Result, Values};
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, Hash, Hasher};

fn consume(v: Values<'_>, value: Value, left: &mut usize, depth: usize) -> Result<bool> {
    let Some(remaining) = left.checked_sub(1) else {
        return Ok(false);
    };
    *left = remaining;
    let items = match value {
        List(range) => v.list(range)?,
        Record(id) => v.record(id)?.1,
        _ => return Ok(true),
    };
    if items.is_empty() {
        return Ok(true);
    }
    if depth == 0 || items.len() > *left {
        return Ok(false);
    }
    for &item in items {
        if !consume(v, item, left, depth - 1)? {
            return Ok(false);
        }
    }
    Ok(true)
}
pub(crate) fn admit(v: Values<'_>, value: Value) -> Result<Value> {
    Ok(if consume(v, value, &mut (1 << 20), 32)? {
        value
    } else {
        Null
    })
}

fn hash(
    forms: &super::canonical::Forms,
    v: Values<'_>,
    value: Value,
    state: &mut impl Hasher,
) -> Result<()> {
    std::mem::discriminant(&value).hash(state);
    match value {
        Null => (),
        Bool(b) => b.hash(state),
        Int(i) => i.hash(state),
        Double(d) => (if d == 0.0 { 0 } else { d.to_bits() }).hash(state),
        String(id) => {
            let s = v.string(id)?;
            forms.key(s)?.hash(state)
        }
        List(range) => {
            range.count.hash(state);
            for &x in v.list(range)? {
                hash(forms, v, x, state)?
            }
        }
        Record(id) => {
            let (keys, items) = v.record(id)?;
            keys.len().hash(state);
            for (&key, &x) in keys.iter().zip(items) {
                hash(forms, v, String(key), state)?;
                hash(forms, v, x, state)?
            }
        }
        Spans(_) => return Err(Error::Unsupported("rich text equality")),
    }
    Ok(())
}
fn unique(forms: &super::canonical::Forms, v: Values<'_>, items: &[Value]) -> Result<Vec<Value>> {
    let hasher = std::collections::hash_map::RandomState::new();
    let mut seen = HashMap::<u64, usize>::with_capacity(items.len());
    let mut previous = Vec::with_capacity(items.len());
    let mut out = Vec::with_capacity(items.len());
    for &value in items {
        let key = exact_int(value).map_or(value, Int);
        let mut state = hasher.build_hasher();
        hash(forms, v, key, &mut state)?;
        let hash = state.finish();
        let first = seen.get(&hash).copied();
        let mut next = first;
        let mut duplicate = false;
        while let Some(index) = next {
            if forms.equal(v, key, out[index])? {
                duplicate = true;
                break;
            }
            next = previous[index];
        }
        if !duplicate {
            seen.insert(hash, out.len());
            previous.push(first);
            out.push(value);
        }
    }
    Ok(out)
}
fn sort(
    forms: &super::canonical::Forms,
    v: Values<'_>,
    items: &[Value],
    field: Option<&str>,
) -> Result<Option<Vec<Value>>> {
    let case =
        matches!(field, Some("upper" | "lower")) && items.iter().any(|i| matches!(i, String(_)));
    if case && !items.iter().all(|i| matches!(i, String(_))) {
        return Err(Error::Unsupported("Swift mixed case sort"));
    }
    if case || field.is_none() {
        return ordered(
            forms,
            v,
            items,
            items,
            case.then_some(field.unwrap_or_default()),
        );
    }
    let field = field.unwrap_or_default();
    let keys = items
        .iter()
        .map(|&item| v.lookup(item, field))
        .collect::<Result<Vec<_>>>()?;
    ordered(forms, v, items, &keys, None)
}
fn ordered(
    forms: &super::canonical::Forms,
    v: Values<'_>,
    items: &[Value],
    keys: &[Value],
    case: Option<&str>,
) -> Result<Option<Vec<Value>>> {
    if keys.len() != items.len() {
        return Err(Error::InvalidReference);
    }
    let mut strings = false;
    let mut numbers = false;
    for &key in keys {
        match key {
            String(id) => {
                forms.key(v.string(id)?)?;
                strings = true
            }
            Int(_) | Bool(_) => numbers = true,
            Double(d) if !d.is_nan() => numbers = true,
            Null => (),
            _ => return Err(Error::Unsupported("Swift partial sort order")),
        }
    }
    if numbers && strings {
        return Err(Error::Unsupported("Swift mixed sort order"));
    }
    let spellings = if strings {
        let mut keys_normalized = Vec::with_capacity(keys.len());
        for &key in keys {
            let spelling = if let String(id) = key {
                let s = v.string(id)?;
                if let Some(mode) = case {
                    let converted: std::string::String = if mode == "upper" {
                        s.to_uppercase()
                    } else {
                        s.chars().flat_map(char::to_lowercase).collect()
                    };
                    std::borrow::Cow::Owned(forms.key(&converted)?.to_owned())
                } else {
                    std::borrow::Cow::Borrowed(forms.key(s)?)
                }
            } else {
                std::borrow::Cow::Borrowed("")
            };
            keys_normalized.push(spelling);
        }
        keys_normalized
    } else {
        Vec::new()
    };
    let compare = |&i: &usize, &j: &usize| {
        let (x, y) = (keys[i], keys[j]);
        match (x, y) {
            (Null, Null) => Ordering::Equal,
            (Null, _) => Ordering::Greater,
            (_, Null) => Ordering::Less,
            (String(_), String(_)) => spellings[i].cmp(&spellings[j]),
            _ => v.compare(x, y).ok().flatten().unwrap_or(Ordering::Equal),
        }
    };
    if (1..items.len()).all(|i| !compare(&(i - 1), &i).is_gt()) {
        return Ok(None);
    }
    let mut order: Vec<_> = (0..items.len()).collect();
    order.sort_by(compare);
    Ok(Some(order.into_iter().map(|i| items[i]).collect()))
}
pub(super) fn call(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    args: &[Value],
) -> Result<Value> {
    with_forms(
        constants,
        arena,
        op,
        args,
        &super::canonical::Forms::default(),
    )
}
pub(crate) fn with_forms(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    args: &[Value],
    forms: &super::canonical::Forms,
) -> Result<Value> {
    let v = Values { constants, arena };
    let a = args.first().copied().unwrap_or(Null);
    let b = args.get(1).copied().unwrap_or(Null);
    if op == 68 {
        let mut fields = BTreeMap::new();
        for &val in args {
            if val == Null {
                continue;
            }
            let Record(id) = val else { return Ok(Null) };
            let (keys, values) = v.record(id)?;
            if keys.len() > 256 {
                return Ok(Null);
            }
            for (&key, &value) in keys.iter().zip(values) {
                fields.insert(v.string(key)?, (key, value));
            }
            if fields.len() > 256 {
                return Ok(Null);
            }
        }
        let (keys, values): (Vec<_>, Vec<_>) = fields.into_values().unzip();
        let result = arena.record(constants, &keys, &values)?;
        return admit(Values { constants, arena }, result);
    }
    let List(range) = a else {
        return Ok(match op {
            73 | 22 => a,
            11 => Bool(false),
            _ => Null,
        });
    };
    let items = v.list(range)?;
    Ok(match op {
        19 => {
            let field = if args.len() > 1 {
                Some(v.text(b)?)
            } else {
                None
            };
            if let Some(ordered) = sort(forms, v, items, field.as_deref())? {
                arena.list(&ordered)?
            } else {
                a
            }
        }
        41 => {
            if admit(v, a)? == Null {
                return Ok(Null);
            }
            let ordered = unique(forms, v, items)?;
            if ordered.len() == items.len() {
                a
            } else {
                arena.list(&ordered)?
            }
        }
        42 => {
            let List(right) = b else { return Ok(Null) };
            let count = items.len().min(v.list(right)?.len());
            if items.len() > COLLECTION_LIMIT || v.list(right)?.len() > COLLECTION_LIMIT {
                return Ok(Null);
            }
            let mut output = Vec::with_capacity(count);
            let mut budget: usize = (1 << 20) - 1;
            for i in 0..count {
                let v = Values { constants, arena };
                let pair = [v.list(range)?[i], v.list(right)?[i]];
                let Some(left) = budget.checked_sub(1usize) else {
                    return Ok(Null);
                };
                budget = left;
                for &item in &pair {
                    if !consume(v, item, &mut budget, 30)? {
                        return Ok(Null);
                    }
                }
                output.push(arena.list(&pair)?);
            }
            arena.list(&output)?
        }
        43 => {
            let Some(size) = v.integer(b).filter(|&s| s > 0) else {
                return Ok(Null);
            };
            if items.len() > COLLECTION_LIMIT {
                return Ok(Null);
            }
            let mut chunks = Vec::new();
            for start in (0..items.len()).step_by((size as usize).min(COLLECTION_LIMIT)) {
                let n = (size as usize).min(items.len() - start);
                chunks.push(List(TableRange {
                    start: range.start + start as u32,
                    count: n as u32,
                }));
            }
            let result = arena.list(&chunks)?;
            admit(Values { constants, arena }, result)?
        }
        73 => {
            let Some(index) = v
                .integer(b)
                .and_then(|n| usize::try_from(n).ok())
                .filter(|&i| i < items.len())
            else {
                return Ok(a);
            };
            if index == 0 || index + 1 == items.len() {
                List(TableRange {
                    start: range.start + u32::from(index == 0),
                    count: range.count - 1,
                })
            } else {
                let mut output = Vec::with_capacity(items.len() - 1);
                output.extend_from_slice(&items[..index]);
                output.extend_from_slice(&items[index + 1..]);
                arena.list(&output)?
            }
        }
        11 => {
            for &item in items {
                if forms.equal(v, item, b)? {
                    return Ok(Bool(true));
                }
            }
            Bool(false)
        }
        22 => {
            let Some(&target) = args.get(2) else {
                return Ok(a);
            };
            let field = super::text::text(v, b)?;
            let mut filtered = Vec::new();
            let mut kept = 0;
            for &item in items {
                if forms.equal(v, v.lookup(item, &field)?, target)? {
                    if filtered.capacity() != 0 {
                        filtered.push(item);
                    }
                    kept += 1;
                } else if filtered.capacity() == 0 {
                    filtered.reserve(items.len());
                    filtered.extend_from_slice(&items[..kept]);
                }
            }
            if kept == items.len() {
                a
            } else {
                arena.list(&filtered)?
            }
        }
        74 => {
            let start = args
                .get(2)
                .and_then(|&v0| v.integer(v0))
                .unwrap_or(0)
                .max(0) as usize;
            for (i, &item) in items.iter().enumerate().skip(start) {
                if forms.equal(v, item, b)? {
                    return Ok(Int(i as i64));
                }
            }
            Int(-1)
        }
        _ => return Err(Error::Builtin(op)),
    })
}

pub(crate) fn finish_each(
    constants: &Constants<'_>,
    arena: &mut Arena,
    op: u8,
    source: Value,
    keys: &[Value],
) -> Result<Value> {
    let v = Values { constants, arena };
    let items = if let List(range) = source {
        v.list(range)?
    } else {
        &[]
    };
    if items.len() != keys.len() {
        return Err(Error::InvalidReference);
    }
    if op == 3 {
        return match ordered(&super::canonical::Forms::default(), v, items, keys, None)? {
            Some(result) => arena.list(&result),
            None if matches!(source, List(_)) => Ok(source),
            None => arena.list(&[]),
        };
    }
    if op != 12 {
        return Err(Error::Unsupported("collection operation"));
    }
    let mut groups = BTreeMap::new();
    let mut counts = Vec::new();
    let mut assignments = Vec::with_capacity(keys.len());
    for &key in keys {
        if matches!(key, Null | List(_) | Record(_)) {
            return Ok(Null);
        }
        let name = super::text::text(v, key)?;
        if !name.is_ascii() {
            return Err(Error::Unsupported("canonical grouping keys"));
        }
        let next = counts.len();
        let index = *groups.entry(name).or_insert(next);
        if index == next {
            counts.push(0)
        }
        counts[index] += 1;
        assignments.push(index);
    }
    let mut offsets = Vec::with_capacity(counts.len() + 1);
    offsets.push(0);
    for count in counts {
        offsets.push(offsets.last().copied().unwrap_or(0) + count)
    }
    let mut cursors = offsets.clone();
    let mut grouped = vec![Null; items.len()];
    for (&item, index) in items.iter().zip(assignments) {
        grouped[cursors[index]] = item;
        cursors[index] += 1
    }
    let names: Vec<_> = groups
        .into_iter()
        .map(|(name, i)| (name.into_owned(), i))
        .collect();
    let mut field_keys = Vec::with_capacity(names.len());
    let mut field_values = Vec::with_capacity(names.len());
    for (name, i) in names {
        let String(key) = arena.string(name)? else {
            return Ok(Null);
        };
        field_keys.push(key);
        field_values.push(arena.list(&grouped[offsets[i]..offsets[i + 1]])?);
    }
    let result = arena.record(constants, &field_keys, &field_values)?;
    admit(Values { constants, arena }, result)
}
