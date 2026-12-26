use crate::builtins::{batch::Reply, graphemes::Cluster};
use crate::model::Value;
use crate::values::{Error, Result, Values};
use std::borrow::Cow;
use std::collections::HashMap;

const MAX_BYTES: usize = 1 << 16;
const HOST: Error = Error::Unsupported("Swift grapheme boundaries");

fn clusters<'a>(text: &'a str, spellings: &mut HashMap<Cow<'a, str>, u32>) -> Result<Vec<Cluster>> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if text.len() > MAX_BYTES || text.chars().any(|c|matches!(c as u32,
            0x600..=0x605 | 0x6dd | 0x70f | 0x890..=0x891 | 0x8e2 | 0xd4e | 0xf860..=0xf86b
            | 0x110bd | 0x110cd | 0x111c2..=0x111c3 | 0x113d1 | 0x1193f | 0x11941 | 0x11a84..=0x11a89 | 0x11d46 | 0x11f02)) {
        return Err(HOST);
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    let ranges = loom_text_tools::clusters(&units, 0..units.len());
    let mut result = Vec::with_capacity(ranges.len());
    let mut scalars = text.chars();
    let (mut index, mut end, mut start) = (0, 0, 0);
    let mut boundary = |end: usize| {
        if end == start || (text.as_bytes()[end - 1] == 13 && text.as_bytes().get(end) == Some(&10))
        {
            return;
        }
        let part = &text[start..end];
        let whitespace = part.chars().next().is_some_and(char::is_whitespace);
        let next = spellings.len() as u32;
        let spelling = *spellings
            .entry(loom_strings::canonical(part))
            .or_insert(next);
        result.push(Cluster {
            end: end as u32,
            spelling,
            whitespace,
        });
        start = end;
    };
    for (range, _) in ranges {
        if range.start != index || range.end <= index || range.end > units.len() {
            return Err(HOST);
        }
        while index < range.end {
            let ch = scalars.next().ok_or(HOST)?;
            let control = ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}');
            if control || (ch.is_ascii() && index > 0 && units[index - 1] == 0x200d) {
                boundary(end);
            }
            index += ch.len_utf16();
            end += ch.len_utf8();
            if control {
                boundary(end);
            }
        }
        if index != range.end {
            return Err(HOST);
        }
        boundary(end);
    }
    if start != text.len() {
        return Err(HOST);
    }
    Ok(result)
}

pub(crate) fn supported(op: u8) -> bool {
    matches!(op, 0 | 11 | 20 | 24 | 31..=33 | 46 | 47 | 74 | 96)
}

pub(crate) fn reply(
    values: Values<'_>,
    op: u8,
    args: &[Value],
    remaining: &mut usize,
) -> Result<Reply> {
    let Some(Value::String(id)) = args.first() else {
        return Err(HOST);
    };
    let source = values.string(*id)?;
    let part = match op {
        11 | 46 | 47 | 74 => values.text(args.get(1).copied().unwrap_or(Value::Null))?,
        32 | 33 => match args.get(2) {
            Some(&value) => values.text(value)?,
            None => " ".to_owned(),
        },
        _ => String::new(),
    };
    let bytes = (source.len() + part.len())
        .checked_mul(size_of::<Cluster>())
        .ok_or(HOST)?;
    *remaining = remaining
        .checked_sub(bytes)
        .ok_or(Error::Limit("environment bytes"))?;
    let mut spellings = HashMap::new();
    let source = clusters(source, &mut spellings)?;
    let part = clusters(&part, &mut spellings)?;
    Ok(Reply::Graphemes(source, part))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::Constants;
    use crate::builtin_table::call;
    use crate::values::Arena;

    #[test]
    fn shared_utf16_ranges_become_character_boundaries_in_utf8() {
        for (s, expected) in [
            ("\r\nà", &[2, 4][..]),
            ("A\n\u{301}A", &[1, 2, 4, 5]),
            ("x\u{200d}yx", &[4, 5, 6]),
            ("👨‍👩‍👧🇺🇦é", &[18, 26, 28]),
            ("e\u{301}\u{2028}\u{301}", &[3, 6, 8]),
        ] {
            let data = clusters(s, &mut HashMap::new()).unwrap();
            assert_eq!(data.iter().map(|c| c.end).collect::<Vec<_>>(), expected);
        }
        for text in ["\u{f860}test", "\u{600} ", &"é".repeat(MAX_BYTES)] {
            assert!(matches!(clusters(text, &mut HashMap::new()), Err(HOST)));
        }
    }

    #[test]
    fn shared_spellings_match_normalized_search_and_preserve_original_slices() {
        let c = Constants::default();
        let mut a = Arena::default();
        let text = a.push_text("e\u{301}☀️é").unwrap();
        let needle = a.push_text("é").unwrap();
        for op in [11, 46, 47] {
            assert_eq!(
                call(&c, &mut a, op, &[text, needle]).unwrap(),
                Value::Bool(true)
            );
        }
        assert_eq!(call(&c, &mut a, 0, &[text]).unwrap(), Value::Int(3));
        assert_eq!(
            call(&c, &mut a, 74, &[text, needle, Value::Int(1)]).unwrap(),
            Value::Int(2)
        );
        let first = call(&c, &mut a, 31, &[text, Value::Int(0), Value::Int(1)]).unwrap();
        let values = Values {
            constants: &c,
            arena: &a,
        };
        assert_eq!(values.text(first).unwrap(), "e\u{301}");
    }
}
