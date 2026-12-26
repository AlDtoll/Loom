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

fn read_symbol(bits: &mut Bits<'_>, number: usize) -> usize {
    let book = &INDEX[number];
    let window = bits.window();
    let entry = book.quick[(window >> 55) as usize];
    if entry != 0 {
        bits.skip(usize::from(entry & 31));
        return usize::from(entry >> 5);
    }
    let (mut first, mut base) = (0usize, 0usize);
    for (i, &count) in book.counts.iter().enumerate() {
        let code = (window >> (63 - i)) as usize;
        if code >= first && code - first < usize::from(count) {
            bits.skip(i + 1);
            return usize::from(book.symbols[base + code - first]);
        }
        base += usize::from(count);
        first = (first + usize::from(count)) << 1;
    }
    0
}

pub(super) fn factor(bits: &mut Bits<'_>) -> i32 {
    read_symbol(bits, 0) as i32 - 60
}

fn tuple(bits: &mut Bits<'_>, book: usize) -> Result<[f32; 4], Error> {
    let symbol = read_symbol(bits, book) as i32;
    let (values, signed) = match book {
        1..=4 => {
            let signed = book <= 2;
            let shift = i32::from(signed);
            (
                [symbol / 27, symbol / 9 % 3, symbol / 3 % 3, symbol % 3].map(|v| v - shift),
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
        _ => return Err(Error::BadFormat),
    };
    let signs = values.map(|v| v < 0 || (!signed && v != 0 && bits.read(1) != 0));
    let mut out = [0.0; 4];
    for lane in 0..4 {
        let mut n = values[lane].unsigned_abs() as usize;
        if !signed && n == 16 {
            let mut width = 4;
            while bits.read(1) != 0 {
                width += 1;
                if width > 12 {
                    return Err(Error::BadFormat);
                }
            }
            n = (1 << width) + bits.read(width) as usize;
        }
        out[lane] = if signs[lane] { -POWERS[n] } else { POWERS[n] };
    }
    Ok(out)
}

pub(super) fn lines(bits: &mut Bits<'_>, number: usize) -> Result<[f32; 4], Error> {
    let mut result = tuple(bits, number)?;
    if number >= 5 {
        let second = tuple(bits, number)?;
        result[2..].copy_from_slice(&second[..2]);
    }
    Ok(result)
}
