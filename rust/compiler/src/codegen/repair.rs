use crate::{Edit, Fix};
use std::ops::Range;

pub(super) struct Repair {
    units: Vec<u16>,
}

fn words(text: &str) -> impl Iterator<Item = &str> + Clone {
    text.split(|c: char| c != '_' && !c.is_alphanumeric()).filter(|word| !word.is_empty())
}

impl Repair {
    pub fn new(source: &str) -> Self {
        Self { units: source.encode_utf16().collect() }
    }

    fn text(&self, range: Range<usize>) -> String {
        String::from_utf16_lossy(&self.units[range])
    }

    fn call(&self, name: &str, offset: usize) -> Option<Range<usize>> {
        let mut i = offset;
        for unit in name.encode_utf16() {
            if self.units.get(i) != Some(&unit) {
                return None;
            }
            i += 1;
        }
        if self.units.get(i) != Some(&40) {
            return None;
        }
        let mut depths = vec![0u16];
        let mut quoted = false;
        while i < self.units.len().min(offset + 2000) {
            let unit = self.units[i];
            i += 1;
            let next = self.units.get(i).copied();
            if quoted {
                if unit == 92 {
                    i += 1;
                    if next == Some(40) {
                        quoted = false;
                        depths.push(1);
                    }
                } else if unit == 34 {
                    quoted = false;
                }
                continue;
            }
            match unit {
                34 => quoted = true,
                47 if matches!(next, Some(47 | 42)) => return None,
                40 => *depths.last_mut()? += 1,
                41 => {
                    let d = depths.last_mut()?;
                    *d -= 1;
                    if *d == 0 {
                        depths.pop();
                        if depths.is_empty() {
                            return Some(offset..i);
                        }
                        quoted = true;
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn line(&self, offset: usize) -> Range<usize> {
        let start = self.units[..offset].iter().rposition(|&c| c == 10).map_or(0, |i| i + 1);
        let end = self.units[offset..].iter().position(|&c| c == 10).map_or(self.units.len(), |i| offset + i + 1);
        start..end
    }

    pub fn remove_state(&self, source: &str, slot: &str, name: &str, offset: usize) -> Option<Box<Fix>> {
        let call = self.call(name, offset)?;
        if words(source).filter(|&word| word == slot).take(2).count() != 1 {
            return None;
        }
        let line = self.line(offset);
        let before = self.text(line.start..offset);
        let mut tokens = words(&before);
        if tokens.next() != Some("state") || tokens.next() != Some(slot) || slot == "state" {
            return None;
        }
        let end = line.end.max(call.end);
        if tokens.clone().any(|t| t == "state")
            || tokens.last() != Some("from")
            || !self.text(call.end..end).trim().is_empty()
        {
            return None;
        }
        Some(Box::new(Fix(vec![Edit { offset: line.start, old: self.text(line.start..end), new: String::new() }])))
    }
}
