use super::field::{FieldError, Grapheme};
use std::{borrow::Cow, ops::Range};

pub trait Characters {
    fn non_ascii(&self, text: &str) -> Option<Cow<'_, [Grapheme]>>;
    fn admitted<'a>(
        &self,
        pattern: &str,
        text: &'a str,
    ) -> Result<Option<Cow<'a, str>>, FieldError> {
        if pattern.is_empty() || text.is_empty() {
            Ok(Some(Cow::Borrowed(text)))
        } else {
            Err(FieldError::FilterUnavailable)
        }
    }
}

pub struct AsciiCharacters;
impl Characters for AsciiCharacters {
    fn non_ascii(&self, _: &str) -> Option<Cow<'_, [Grapheme]>> {
        None
    }
}

pub struct Clusters<'a> {
    rest: &'a str,
    measured: Option<Cow<'a, [Grapheme]>>,
    index: usize,
}

impl<'a> Clusters<'a> {
    pub fn new(rules: &'a impl Characters, text: &'a str) -> Result<Self, FieldError> {
        let measured = if text.is_ascii() {
            None
        } else {
            let runs = rules
                .non_ascii(text)
                .ok_or(FieldError::CharacterBoundaries)?;
            let mut remaining = text;
            for g in runs.iter() {
                if g.bytes == 0 {
                    return Err(FieldError::CharacterBoundaries);
                }
                remaining = remaining
                    .get(g.bytes..)
                    .ok_or(FieldError::CharacterBoundaries)?;
            }
            if !remaining.is_empty() {
                return Err(FieldError::CharacterBoundaries);
            }
            Some(runs)
        };
        Ok(Self {
            rest: text,
            measured,
            index: 0,
        })
    }
}

impl<'a> Iterator for Clusters<'a> {
    type Item = (&'a str, Grapheme);
    fn next(&mut self) -> Option<Self::Item> {
        let b = *self.rest.as_bytes().first()?;
        let g = if let Some(runs) = &mut self.measured {
            {
                let g = *runs.get(self.index)?;
                self.index += 1;
                g
            }
        } else {
            Grapheme {
                bytes: if self.rest.starts_with("\r\n") { 2 } else { 1 },
                letter: b.is_ascii_alphabetic(),
                number: b.is_ascii_digit(),
                newline: matches!(b, b'\r' | b'\n' | 11 | 12),
                whitespace: matches!(b, 9..=13 | 32),
            }
        };
        let (cluster, rest) = self.rest.split_at(g.bytes);
        self.rest = rest;
        Some((cluster, g))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WordKind {
    Newline,
    Word,
    Space,
    Other,
}

#[derive(Clone, Copy)]
struct WordCluster {
    start: usize,
    kind: WordKind,
}

#[derive(Default)]
pub struct WordMap {
    units: usize,
    clusters: Vec<WordCluster>,
}

impl WordMap {
    pub fn update(&mut self, rules: &impl Characters, text: &str) -> Result<(), FieldError> {
        let mut clusters = Clusters::new(rules, text)?.peekable();
        self.units = 0;
        self.clusters.clear();
        let mut prior: Option<(&str, Grapheme)> = None;
        let hebrew = |s: &str| {
            s.chars()
                .next()
                .is_some_and(|ch| matches!(ch as u32,0x5d0..=0x5f2|0xfb1d..=0xfb4f))
        };
        while let Some((s, g)) = clusters.next() {
            let joined = prior.is_some_and(|(previous, before)| {
                if matches!(s, "'" | "׳") && hebrew(previous) {
                    return true;
                }
                let Some(&(next, after)) = clusters.peek() else {
                    return false;
                };
                match s {
                    "\"" | "״" => hebrew(previous) && hebrew(next),
                    "," | ";" | "٫" | "٬" => before.number && after.number,
                    "\u{ad}" | "·" => before.letter && after.letter,
                    "'" | "’" | "." | "׳" => {
                        before.number && after.number || before.letter && after.letter
                    }
                    _ => false,
                }
            });
            let kind = if g.newline {
                WordKind::Newline
            } else if g.letter || g.number || s == "_" || joined {
                WordKind::Word
            } else if g.whitespace {
                WordKind::Space
            } else {
                WordKind::Other
            };
            self.clusters.push(WordCluster {
                start: self.units,
                kind,
            });
            self.units += s.encode_utf16().count();
            prior = Some((s, g));
        }
        Ok(())
    }

    fn at(&self, offset: usize) -> usize {
        if offset >= self.units {
            self.clusters.len()
        } else {
            self.clusters
                .partition_point(|c| c.start <= offset)
                .saturating_sub(1)
        }
    }

    fn unit(&self, index: usize) -> usize {
        self.clusters.get(index).map_or(self.units, |g| g.start)
    }

    pub fn move_word(&self, snapped_offset: usize, forward: bool) -> usize {
        let mut i = self.at(snapped_offset);
        if !forward && self.unit(i) < snapped_offset {
            i += 1;
        }
        for words in [false, true] {
            while let Some(g) = if forward {
                self.clusters.get(i)
            } else {
                i.checked_sub(1).and_then(|i| self.clusters.get(i))
            } {
                if (g.kind == WordKind::Word) != words {
                    break;
                }
                if forward {
                    i += 1;
                } else {
                    i -= 1;
                }
            }
        }
        self.unit(i)
    }

    pub fn word_at(&self, snapped_offset: usize) -> Range<usize> {
        let mut i = self.at(snapped_offset);
        if i > 0
            && self
                .clusters
                .get(i)
                .is_none_or(|g| g.kind == WordKind::Newline)
        {
            i -= 1;
        }
        let Some(g) = self.clusters.get(i).filter(|g| g.kind != WordKind::Newline) else {
            let at = snapped_offset.min(self.units);
            return at..at;
        };
        let mut end = i + 1;
        while self
            .clusters
            .get(end)
            .is_some_and(|other| other.kind == g.kind)
        {
            end += 1;
        }
        while i > 0 && self.clusters[i - 1].kind == g.kind {
            i -= 1;
        }
        self.unit(i)..self.unit(end)
    }
}
