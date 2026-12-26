use super::tables::BOOKS;
use crate::{Error, bits::Bits};
use std::sync::LazyLock;

pub(super) static POWERS: LazyLock<Vec<f32>> = LazyLock::new(|| {
    (0..8192)
        .map(|v| (v as f64).powf(4.0 / 3.0) as f32)
        .collect()
});
pub(super) static SCALES: LazyLock<[f32; 256]> =
    LazyLock::new(|| std::array::from_fn(|i| 2.0f64.powf((i as f64 - 100.0) / 4.0) as f32));

struct Book {
    quick: [u16; 512],
    counts: &'static [u16],
    symbols: &'static [u16],
}

static INDEX: LazyLock<[Book; 12]> = LazyLock::new(|| {
    BOOKS.map(|(counts, symbols)| {
        let mut quick = [0; 512];
        let mut next = 0;
        let mut position = 0;
        for (i, &count) in counts.iter().take(9).enumerate() {
            for &symbol in &symbols[next..next + usize::from(count)] {
                let end = position + (1 << (8 - i));
                quick[position..end].fill((symbol << 5) | (i + 1) as u16);
                position = end;
            }
            next += usize::from(count);
        }
        Book {
            quick,
            counts,
            symbols,
        }
    })
});

#[inline(always)]
fn codeword(book: &Book, window: u64) -> (usize, usize) {
    let entry = book.quick[(window >> 55) as usize];
    if entry != 0 {
        return (usize::from(entry >> 5), usize::from(entry & 31));
    }
    let (mut first, mut base) = (0usize, 0usize);
    for (i, &count) in book.counts.iter().enumerate() {
        let code = (window >> (63 - i)) as usize;
        if code >= first && code - first < usize::from(count) {
            return (usize::from(book.symbols[base + code - first]), i + 1);
        }
        base += usize::from(count);
        first = (first + usize::from(count)) << 1;
    }
    (0, 0)
}
pub(super) fn factor(bits: &mut Bits<'_>) -> i32 {
    let (value, length) = codeword(&INDEX[0], bits.window());
    bits.skip(length);
    value as i32 - 60
}

#[derive(Clone, Copy)]
struct Symbol {
    values: [f32; 4],
    signs: u8,
    escapes: u8,
}
static SYMBOLS: LazyLock<[Vec<Symbol>; 12]> = LazyLock::new(|| {
    std::array::from_fn(|book| {
        (0..BOOKS[book].1.len() as i32)
            .map(|symbol| {
                let (values, signed) = match book {
                    1..=4 => {
                        let signed = book <= 2;
                        let shift = i32::from(signed);
                        (
                            [symbol / 27, symbol / 9 % 3, symbol / 3 % 3, symbol % 3]
                                .map(|v| v - shift),
                            signed,
                        )
                    }
                    5..=11 => {
                        let (base, shift) = match book {
                            5 | 6 => (9, 4),
                            7 | 8 => (8, 0),
                            9 | 10 => (13, 0),
                            _ => (17, 0),
                        };
                        (
                            [symbol / base - shift, symbol % base - shift, 0, 0],
                            shift > 0,
                        )
                    }
                    _ => ([0; 4], false),
                };
                let signs = if signed {
                    0
                } else {
                    values
                        .iter()
                        .fold(0u8, |mask, &v| (mask << 1) | u8::from(v != 0))
                };
                let escapes = values
                    .iter()
                    .fold(0u8, |mask, &v| (mask << 1) | u8::from(v == 16));
                Symbol {
                    values: values.map(|v| {
                        let x = POWERS[v.unsigned_abs() as usize];
                        if v < 0 { -x } else { x }
                    }),
                    signs,
                    escapes,
                }
            })
            .collect()
    })
});
static SIGN_BITS: [[[u32; 4]; 16]; 16] = {
    let mut table = [[[0; 4]; 16]; 16];
    let mut mask = 1usize;
    while mask < 16 {
        let mut signs = 0;
        while signs < 1usize << mask.count_ones() {
            let mut bit = mask.count_ones();
            let mut lane = 0;
            while lane < 4 {
                if mask & (8 >> lane) != 0 {
                    bit -= 1;
                    table[mask][signs][lane] = ((signs as u32 >> bit) & 1) << 31;
                }
                lane += 1;
            }
            signs += 1;
        }
        mask += 1;
    }
    table
};
#[inline(never)]
fn tuple(bits: &mut Bits<'_>, book: &Book, symbols: &[Symbol]) -> Result<[f32; 4], Error> {
    let window = bits.window();
    let (symbol, length) = codeword(book, window);
    let entry = symbols[symbol];
    let count = entry.signs.count_ones() as usize;
    bits.skip(length + count);
    if count == 0 {
        return Ok(entry.values);
    }
    let signs = ((window << length) >> (64 - count)) as usize;
    let flips = SIGN_BITS[entry.signs as usize][signs];
    let mut out = entry.values;
    if entry.escapes == 0 {
        return Ok(std::array::from_fn(|lane| {
            f32::from_bits(out[lane].to_bits() ^ flips[lane])
        }));
    }
    for (lane, value) in out.iter_mut().enumerate() {
        let flag = 1 << (3 - lane);
        if entry.escapes & flag != 0 {
            let mut width = 4;
            while bits.read(1) != 0 {
                width += 1;
                if width > 12 {
                    return Err(Error::BadFormat);
                }
            }
            *value = POWERS[(1 << width) + bits.read(width) as usize];
        }
        *value = f32::from_bits(value.to_bits() ^ flips[lane]);
    }
    Ok(out)
}

#[derive(Clone, Copy, Default)]
struct Prefix {
    offset: u16,
    signs: u8,
    length: u8,
}
struct SpectralBook {
    prefix: [Prefix; 1 << WIDTH],
    variants: Vec<[f32; 4]>,
}
const WIDTH: usize = 9;
static SPECTRAL_BOOKS: [std::sync::OnceLock<SpectralBook>; 12] =
    [const { std::sync::OnceLock::new() }; 12];
impl SpectralBook {
    fn new(book: &Book, symbols: &[Symbol]) -> Self {
        let mut prefix = [Prefix::default(); 1 << WIDTH];
        let mut variants = Vec::new();
        let mut next = 0;
        let mut pos = 0;
        for (i, &n) in book.counts.iter().take(WIDTH).enumerate() {
            for &index in &book.symbols[next..next + n as usize] {
                let symbol = symbols[index as usize];
                let signs = symbol.signs.count_ones() as usize;
                let end = pos + (1 << (WIDTH - 1 - i));
                if symbol.escapes == 0
                    && let Ok(offset) = u16::try_from(variants.len())
                {
                    prefix[pos..end].fill(Prefix {
                        offset,
                        signs: ((1 << signs) - 1) as u8,
                        length: (i + 1 + signs) as u8,
                    });
                    for flips in &SIGN_BITS[symbol.signs as usize][..1 << signs] {
                        variants.push(std::array::from_fn(|k| {
                            f32::from_bits(symbol.values[k].to_bits() ^ flips[k])
                        }));
                    }
                }
                pos = end;
            }
            next += n as usize;
        }
        Self { prefix, variants }
    }
}
pub(super) fn decode_lines(number: usize) -> impl Fn(&mut Bits<'_>) -> Result<[f32; 4], Error> {
    let book = &INDEX[number];
    let symbols = &SYMBOLS[number];
    let table = SPECTRAL_BOOKS[number].get_or_init(|| SpectralBook::new(book, symbols));
    move |bits| {
        let window = bits.window();
        let prefix = table.prefix[(window >> (64 - WIDTH)) as usize];
        let values = |v: Prefix, bits: u64| {
            let signs = (bits >> (64 - v.length)) as usize & usize::from(v.signs);
            table.variants[usize::from(v.offset) + signs]
        };
        if prefix.length > 0 {
            if number < 5 {
                bits.skip(usize::from(prefix.length));
                return Ok(values(prefix, window));
            }
            let tail = window << prefix.length;
            let second = table.prefix[(tail >> (64 - WIDTH)) as usize];
            if second.length > 0 {
                bits.skip(usize::from(prefix.length + second.length));
                let [a, b, _, _] = values(prefix, window);
                let [c, d, _, _] = values(second, tail);
                return Ok([a, b, c, d]);
            }
        }
        let mut result = tuple(bits, book, symbols)?;
        if number >= 5 {
            let second = tuple(bits, book, symbols)?;
            result[2..].copy_from_slice(&second[..2]);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectral_prefixes_preserve_all_lanes_and_consumed_bits() {
        for number in 1..=11 {
            let fast = decode_lines(number);
            let slow = |bits: &mut Bits<'_>| -> Result<[f32; 4], Error> {
                let mut result = tuple(bits, &INDEX[number], &SYMBOLS[number])?;
                if number >= 5 {
                    let second = tuple(bits, &INDEX[number], &SYMBOLS[number])?;
                    result[2..].copy_from_slice(&second[..2]);
                }
                Ok(result)
            };
            for code in 0..1u64 << (WIDTH + 4) {
                let word = (code << (64 - WIDTH - 4))
                    | (code.wrapping_mul(0x14b73385) & ((1 << (64 - WIDTH - 4)) - 1));
                let bytes = word.to_be_bytes();
                for len in [1, 2, 8] {
                    let mut a = Bits::new(&bytes[..len]).unwrap();
                    let mut b = Bits::new(&bytes[..len]).unwrap();
                    assert_eq!(
                        fast(&mut a).map(|v| v.map(f32::to_bits)),
                        slow(&mut b).map(|v| v.map(f32::to_bits))
                    );
                    assert_eq!(a.position, b.position);
                }
            }
        }
    }
}
