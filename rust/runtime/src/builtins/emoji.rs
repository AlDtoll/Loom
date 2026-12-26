use crate::binary::Constants;
use crate::model::Value::{self, Null, String};
use crate::values::{Arena, Error, Result, STRING_BYTES, Values};

fn candidate(c: char) -> bool {
    matches!(c as u32, 0x23 | 0x2a | 0x30..=0x39 | 0xa9 | 0xae | 0x203c..=0x3299 | 0x1f000..)
}

pub(crate) fn normalize(
    c: &Constants<'_>,
    arena: &mut Arena,
    value: Value,
    facts: Option<&[u8]>,
) -> Result<Value> {
    let String(id) = value else { return Ok(Null) };
    let source = Values {
        constants: c,
        arena,
    }
    .string(id)?;
    let mut facts = facts.map(|f| f.iter());
    let mut out = std::string::String::new();
    let mut start = 0;
    let mut pending = false;
    for (index, ch) in source.char_indices() {
        let property = if let Some(facts) = &mut facts {
            let p = *facts.next().ok_or(Error::InvalidReference)?;
            if p > 7 {
                return Err(Error::InvalidReference);
            }
            p
        } else if ch.is_ascii() {
            u8::from(candidate(ch))
        } else if candidate(ch) || pending {
            return Err(Error::Unsupported("Unicode emoji properties"));
        } else {
            0
        };
        if pending && property & 4 == 0 && !matches!(ch as u32, 0x1f3fb..=0x1f3ff) {
            if out.len() + source.len() - start + 3 > STRING_BYTES {
                return Ok(Null);
            }
            out.push_str(&source[start..index]);
            out.push('\u{fe0f}');
            start = index;
        }
        pending = candidate(ch) && property & 3 == 1;
    }
    if facts.is_some_and(|mut f| f.next().is_some()) {
        return Err(Error::InvalidReference);
    }
    if !pending && out.is_empty() {
        return Ok(value);
    }
    if out.len() + source.len() - start + usize::from(pending) * 3 > STRING_BYTES {
        return Ok(Null);
    }
    out.push_str(&source[start..]);
    if pending {
        out.push('\u{fe0f}');
    }
    arena.string(out)
}
