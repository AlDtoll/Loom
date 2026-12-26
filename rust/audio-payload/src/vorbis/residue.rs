use super::book::{Bits, Book, width};
use crate::Error;
pub(super) struct Residue {
    kind: usize,
    start: usize,
    end: usize,
    size: usize,
    classes: usize,
    chooser: usize,
    choices: usize,
    table: Vec<[Option<usize>; 8]>,
    passes: usize,
}
impl Residue {
    pub fn new(b: &mut Bits<'_>, books: &[Book]) -> Result<Self, Error> {
        let kind = b.read(16);
        let start = b.read(24);
        let end = b.read(24);
        let size = b.read(24) + 1;
        let classes = b.read(6) + 1;
        let chooser = b.read(8);
        let flags: Vec<_> = (0..classes)
            .map(|_| {
                let l = b.read(3);
                if b.flag() { l | (b.read(5) << 3) } else { l }
            })
            .collect();
        let mut table = Vec::with_capacity(classes);
        for &f in &flags {
            let mut row = [None; 8];
            for (p, r) in row.iter_mut().enumerate() {
                if f >> p & 1 != 0 {
                    let j = b.read(8);
                    let book = books
                        .get(j)
                        .filter(|s| s.has_values)
                        .ok_or(Error::BadFormat)?;
                    if kind != 0 || book.dimensions <= size {
                        *r = Some(j);
                    }
                }
            }
            table.push(row);
        }
        if kind > 2 || start > end || !b.has(0) {
            return Err(Error::BadFormat);
        }
        let book = books.get(chooser).ok_or(Error::BadFormat)?;
        let mut choices = 1usize;
        if classes > 1 {
            for _ in 0..book.dimensions {
                choices = choices
                    .checked_mul(classes)
                    .filter(|&n| n <= book.entries)
                    .ok_or(Error::BadFormat)?;
            }
        }
        Ok(Self {
            kind,
            start,
            end,
            size,
            classes,
            chooser,
            choices,
            table,
            passes: width(flags.into_iter().fold(0, |a, b| a | b)),
        })
    }
    pub fn decode(
        &self,
        b: &mut Bits<'_>,
        books: &[Book],
        planes: &mut [Vec<f32>],
        channels: &[usize],
        heard: &[bool],
        count: usize,
    ) {
        let active: Vec<_> = channels.iter().copied().filter(|&c| heard[c]).collect();
        if active.is_empty() {
            return;
        }
        if self.kind == 2 {
            let mut joined = vec![vec![0.0; count * channels.len()]];
            self.read(b, books, &mut joined, &[0], count * channels.len());
            for (i, &ch) in channels.iter().enumerate() {
                for j in 0..count {
                    planes[ch][j] = joined[0][j * channels.len() + i];
                }
            }
        } else {
            self.read(b, books, planes, &active, count);
        }
    }
    fn read(
        &self,
        b: &mut Bits<'_>,
        books: &[Book],
        planes: &mut [Vec<f32>],
        channels: &[usize],
        count: usize,
    ) -> Option<()> {
        let start = self.start.min(count);
        let parts = (self.end.min(count) - start) / self.size;
        if parts == 0 {
            return Some(());
        }
        let chooser = &books[self.chooser];
        let step = chooser.dimensions;
        let mut kinds = vec![vec![0; parts]; channels.len()];
        for pass in 0..self.passes {
            for p in (0..parts).step_by(step) {
                let end = (p + step).min(parts);
                if pass == 0 {
                    for row in &mut kinds {
                        let mut v = chooser.decode(b)?;
                        if v >= self.choices {
                            return None;
                        }
                        if self.classes > 1 {
                            for k in (p..p + step).rev() {
                                if k < parts {
                                    row[k] = v % self.classes;
                                }
                                v /= self.classes;
                            }
                        }
                    }
                }
                for k in p..end {
                    for (row, &ch) in kinds.iter().zip(channels) {
                        if let Some(j) = self.table[row[k]][pass] {
                            let at = start + k * self.size;
                            self.add(b, &books[j], &mut planes[ch][at..at + self.size])?;
                        }
                    }
                }
            }
        }
        Some(())
    }
    fn add(&self, b: &mut Bits<'_>, book: &Book, to: &mut [f32]) -> Option<()> {
        let dim = book.dimensions;
        if self.kind == 0 {
            let step = to.len() / dim;
            let entries: Option<Vec<_>> = (0..step).map(|_| book.place(b)).collect();
            for (off, entry) in entries?.into_iter().enumerate() {
                for k in 0..dim {
                    to[off + k * step] += book.values[entry * dim + k];
                }
            }
        } else {
            for chunk in to.chunks_mut(dim) {
                let entry = book.place(b)?;
                for (s, &v) in chunk.iter_mut().zip(&book.values[entry * dim..]) {
                    *s += v;
                }
            }
        }
        Some(())
    }
}
