use crate::binary::Constants;
use crate::model::Value::{self, *};
use crate::values::{Arena, Error, Result, Values};
use std::string::String as Text;

fn bytes(n: f64) -> Text {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut value = n.max(0.0);
    let mut i = 0;
    while value >= 1024.0 && i + 1 < units.len() {
        value /= 1024.0;
        i += 1;
    }
    if i == 0 {
        return format!("{} B", value as u64);
    }
    let scaled = (value * 10.0).round();
    let shown = scaled / 10.0;
    if shown.trunc() == shown {
        format!("{shown:.0} {}", units[i])
    } else {
        format!("{shown:.1} {}", units[i])
    }
}

fn duration(seconds: f64) -> Text {
    let n = seconds.clamp(0.0, 1e9) as u64;
    let (h, m, s) = (n / 3600, n / 60 % 60, n % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub(crate) fn call(c: &Constants<'_>, a: &mut Arena, name: &str, args: &[Value]) -> Result<Value> {
    let v = Values {
        constants: c,
        arena: a,
    };
    let first = args.first().copied().unwrap_or(Null);
    let second = args.get(1).copied().unwrap_or(Null);
    let text = match name {
        "format.languageName" | "format.regionName" | "format.scriptName" => {
            if args.len() > 2
                || !matches!(first,String(id) if (1..=32).contains(&v.string(id)?.len()))
                || second != Null
                    && !matches!(second,String(id) if (1..=64).contains(&v.string(id)?.len()))
            {
                return Ok(Null);
            }
            return Err(Error::Unsupported("Foundation locale names"));
        }
        "text.double" => {
            let [String(id)] = args else { return Ok(Null) };
            let input = v.string(*id)?;
            if input.len() > 1024 {
                return Ok(Null);
            }
            return Ok(super::numeric::parse_double(input)
                .filter(|n| n.is_finite())
                .map_or(Null, Double));
        }
        "text.number" | "text.digits" => {
            let s = super::text::text(v, first)?;
            if !s.is_ascii() {
                return Err(Error::Unsupported("Unicode decimal digit values"));
            }
            let digits = s.bytes().filter(u8::is_ascii_digit);
            if name == "text.number" {
                let mut n = None;
                for digit in digits.take(18) {
                    n = Some(n.unwrap_or(0i64) * 10 + i64::from(digit - b'0'));
                }
                return Ok(n.map_or(Null, Int));
            }
            if matches!(first, String(_)) && s.bytes().all(|b| b.is_ascii_digit()) {
                return Ok(first);
            }
            digits.map(char::from).collect()
        }
        "text.find" | "text.replacing" | "text.trimCharacters" => {
            let arity = match name {
                "text.find" => 2,
                "text.replacing" => 3,
                _ => 1,
            };
            if args.len() != arity {
                return Ok(Null);
            }
            let mut texts = [""; 3];
            for (dest, &value) in texts.iter_mut().zip(args) {
                let String(id) = value else { return Ok(Null) };
                *dest = v.string(id)?;
                if dest.encode_utf16().count() > 65536 {
                    return Ok(Null);
                }
            }
            let [s, needle, replacement] = texts;
            if name == "text.find" && needle.is_empty() {
                return Ok(Null);
            }
            if name == "text.replacing" && needle.is_empty() {
                return Ok(first);
            }
            if !s.is_ascii() || !needle.is_ascii() || s.contains("\r\n") {
                return Err(Error::Unsupported("Foundation string search"));
            }
            if name == "text.find" {
                return Ok(s.find(needle).map_or(Null, |i| Int(i as i64)));
            }
            if name == "text.trimCharacters" {
                let trimmed = s.trim_matches(|c| matches!(c, ' ' | '\t'..='\r'));
                if trimmed.len() == s.len() {
                    return Ok(first);
                }
                trimmed.to_owned()
            } else {
                let count = s.matches(needle).count();
                if count == 0 || needle == replacement {
                    return Ok(first);
                }
                if s.len() - count * needle.len() + count * replacement.encode_utf16().count()
                    > 65536
                {
                    return Ok(Null);
                }
                s.replace(needle, replacement)
            }
        }
        "format.currency" => {
            if !(2..=3).contains(&args.len()) || v.integer(first).is_none() {
                return Ok(Null);
            }
            return Err(Error::Unsupported("currency metadata"));
        }
        "format.bytes" | "format.duration" | "format.double" | "format.number"
        | "format.percent" | "format.time" | "format.dateTime" => {
            let Some(n) = v.double(first).filter(|n| n.is_finite()) else {
                return Ok(Null);
            };
            match name {
                "format.bytes" => bytes(n),
                "format.duration" => duration(n),
                "format.double" if args.len() == 1 => crate::number::description(n),
                "format.percent" => {
                    let digits = v.integer(second).unwrap_or(0).clamp(0, 4) as usize;
                    format!("{:.digits$}%", n * 100.0)
                }
                "format.number" => {
                    let valid = match first {
                        Int(i) => i.unsigned_abs() < 1_000_000_000_000_000_000,
                        _ => n.abs() < 1e18,
                    };
                    if !valid {
                        return Ok(Null);
                    }
                    return Err(Error::Unsupported("locale grouping"));
                }
                "format.time" | "format.dateTime" if n.abs() < 1e12 => {
                    return Err(Error::Unsupported("system clock formatter"));
                }
                _ => return Ok(Null),
            }
        }
        _ => return Err(Error::Unsupported("standard library function")),
    };
    a.string(text)
}
