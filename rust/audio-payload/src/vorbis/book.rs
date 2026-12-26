use crate::Error;

pub(super) struct Bits<'a> {
    data: &'a [u8],
    position: usize,
    end: usize,
}
impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Result<Self, Error> {
        Ok(Self {
            data,
            position: 0,
            end: data.len().checked_mul(8).ok_or(Error::LimitExceeded)?,
        })
    }
    pub fn has(&self, n: usize) -> bool {
        self.position <= self.end && n <= self.end - self.position
    }
    pub fn flag(&mut self) -> bool {
        self.read(1) != 0
    }
    pub fn skip(&mut self, n: usize) {
        self.position = self.position.saturating_add(n);
    }
    fn window(&self) -> u64 {
        let data = self.data.get(self.position / 8..).unwrap_or_default();
        let mut word = [0; 8];
        let len = data.len().min(8);
        word[..len].copy_from_slice(&data[..len]);
        u64::from_le_bytes(word) >> (self.position % 8)
    }
    pub fn read(&mut self, n: usize) -> usize {
        let v = self.window() & ((1u64 << n) - 1);
        self.skip(n);
        v as usize
    }
}
pub(super) fn width(v: usize) -> usize {
    (usize::BITS - v.leading_zeros()) as usize
}

pub(super) struct Book {
    pub dimensions: usize,
    pub entries: usize,
    pub has_values: bool,
    pub values: Vec<f32>,
    fast: Vec<u32>,
    long: Vec<(u32, u32)>,
    numbers: Vec<usize>,
}
impl Book {
    pub fn new(b: &mut Bits<'_>, room: &mut (usize, usize)) -> Result<Self, Error> {
        if b.read(24) != 0x564342 {
            return Err(Error::BadFormat);
        }
        let dimensions = b.read(16);
        let entries = b.read(24);
        if dimensions == 0 || entries == 0 || entries > room.0 {
            return Err(Error::BadFormat);
        }
        room.0 -= entries;
        let mut lengths = Vec::with_capacity(entries);
        if b.flag() {
            let mut length = b.read(5) + 1;
            while lengths.len() < entries {
                let n = b.read(width(entries - lengths.len()));
                if length > 32 || n > entries - lengths.len() || !b.has(0) {
                    return Err(Error::BadFormat);
                }
                lengths.resize(lengths.len() + n, length);
                length += 1;
            }
        } else {
            let sparse = b.flag();
            if !b.has(entries * if sparse { 1 } else { 5 }) {
                return Err(Error::Truncated);
            }
            for _ in 0..entries {
                lengths.push(if !sparse || b.flag() {
                    b.read(5) + 1
                } else {
                    0
                });
            }
        }
        let kind = b.read(4);
        let used = lengths.iter().filter(|&&n| n > 0).count();
        let longest = lengths.iter().copied().max().unwrap_or(0);
        let mut book = Self {
            dimensions,
            entries,
            has_values: kind > 0,
            values: Vec::new(),
            fast: Vec::new(),
            long: Vec::new(),
            numbers: Vec::new(),
        };
        let mut free = [0u32; 33];
        let mut mask = 0u64;
        let bits = longest.min(9);
        if used > 0 {
            book.fast.resize(1 << bits, 0);
        }
        let mut dense = 0;
        for (entry, &length) in lengths.iter().enumerate() {
            if length == 0 {
                continue;
            }
            let place = ((if kind > 0 { dense } else { entry }) as u32) << 6 | length as u32;
            if kind > 0 && used != entries {
                book.numbers.push(entry);
            }
            if used == 1 {
                if length != 1 {
                    return Err(Error::BadFormat);
                }
                book.fast.fill(place);
                break;
            }
            let code = if dense == 0 {
                for step in 1..=length {
                    free[step] = 1u32 << (32 - step);
                    mask |= 1 << step;
                }
                0
            } else {
                let candidates = mask & ((1u64 << (length + 1)) - 1);
                if candidates == 0 {
                    return Err(Error::BadFormat);
                }
                let from = (63 - candidates.leading_zeros()) as usize;
                let code = free[from];
                mask &= !(1 << from);
                for step in from..length {
                    free[step + 1] = code | (1u32 << (31 - step));
                    mask |= 1 << (step + 1);
                }
                code
            };
            dense += 1;
            if length <= bits {
                for i in (code.reverse_bits() as usize..book.fast.len()).step_by(1 << length) {
                    book.fast[i] = place;
                }
            } else {
                book.long.push((code, place));
            }
        }
        if mask != 0 || kind > 2 {
            return Err(Error::BadFormat);
        }
        book.long.sort_unstable_by_key(|p| p.0);
        if kind > 0 {
            let number = |v: usize| {
                let sign = if v >> 31 == 0 { 1.0 } else { -1.0 };
                (sign * (v & 0x1fffff) as f64 * 2.0f64.powi(((v >> 21) & 1023) as i32 - 788)) as f32
            };
            let least = number(b.read(32));
            let step = number(b.read(32));
            let width = b.read(4) + 1;
            let sequence = b.flag();
            let total = entries.checked_mul(dimensions).ok_or(Error::BadFormat)?;
            if total > room.1 {
                return Err(Error::BadFormat);
            }
            room.1 -= total;
            let count = if kind == 1 {
                (1..=entries)
                    .take_while(|&base| {
                        if base == 1 {
                            return true;
                        }
                        let mut product = 1usize;
                        for _ in 0..dimensions {
                            match product.checked_mul(base) {
                                Some(p) if p <= entries => product = p,
                                _ => return false,
                            }
                        }
                        true
                    })
                    .last()
                    .unwrap_or(1)
            } else {
                total
            };
            if !b.has(count * width) {
                return Err(Error::Truncated);
            }
            book.values
                .try_reserve_exact(used * dimensions)
                .map_err(|_| Error::LimitExceeded)?;
            let shared: Vec<_> = if kind == 1 {
                (0..count)
                    .map(|_| b.read(width) as f32 * step + least)
                    .collect()
            } else {
                vec![]
            };
            for (mut entry, &length) in lengths.iter().enumerate() {
                if length == 0 {
                    if kind == 2 {
                        b.skip(dimensions * width);
                    }
                    continue;
                }
                let mut last = 0.0;
                for _ in 0..dimensions {
                    let v = if kind == 2 {
                        b.read(width) as f32 * step + least
                    } else {
                        let v = shared[entry % count];
                        entry /= count;
                        v
                    };
                    let v = v + last;
                    if sequence {
                        last = v;
                    }
                    book.values.push(v);
                }
            }
        }
        if !b.has(0) {
            return Err(Error::Truncated);
        }
        Ok(book)
    }
    pub fn place(&self, b: &mut Bits<'_>) -> Option<usize> {
        if self.fast.is_empty() {
            return None;
        }
        let window = b.window();
        let mut place = self.fast[(window as usize) & (self.fast.len() - 1)];
        if place == 0 {
            let code = (window as u32).reverse_bits();
            let k = self.long.partition_point(|p| p.0 <= code).saturating_sub(1);
            place = self.long.get(k)?.1;
        }
        b.skip((place & 63) as usize);
        b.has(0).then_some((place >> 6) as usize)
    }
    pub fn decode(&self, b: &mut Bits<'_>) -> Option<usize> {
        let p = self.place(b)?;
        if self.numbers.is_empty() {
            Some(p)
        } else {
            self.numbers.get(p).copied()
        }
    }
}
