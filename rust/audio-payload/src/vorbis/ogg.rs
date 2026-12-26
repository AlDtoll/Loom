use crate::Error;
use std::{ops::Range, sync::LazyLock};

pub(super) struct Mark {
    pub packets: usize,
    pub granule: i64,
    pub last: bool,
}
pub(super) struct File {
    pub bytes: Vec<u8>,
    pub packets: Vec<Range<usize>>,
    pub marks: Vec<Mark>,
}
static CRC: LazyLock<[u32; 256]> = LazyLock::new(|| {
    std::array::from_fn(|i| {
        let mut v = (i as u32) << 24;
        for _ in 0..8 {
            v = (v << 1) ^ if v & 0x80000000 != 0 { 0x04c11db7 } else { 0 };
        }
        v
    })
});
impl File {
    pub fn parse(input: &[u8]) -> Result<Self, Error> {
        let mut data = input;
        let mut serial = None;
        let mut next = 0u64;
        let mut start = 0;
        let mut inside = false;
        let mut over = false;
        let mut file = Self {
            bytes: Vec::new(),
            packets: Vec::new(),
            marks: Vec::new(),
        };
        file.bytes
            .try_reserve_exact(input.len())
            .map_err(|_| Error::LimitExceeded)?;
        while !data.is_empty() {
            let Some(head) = data
                .first_chunk::<27>()
                .filter(|h| h.starts_with(b"OggS\0"))
            else {
                if over || data.len() >= 27 {
                    break;
                }
                return Err(Error::Truncated);
            };
            let count = usize::from(head[26]);
            let laces = data.get(27..27 + count).ok_or(Error::Truncated)?;
            let length: usize = laces.iter().map(|&n| usize::from(n)).sum();
            let end = 27 + count + length;
            let (page, tail) = data.split_at_checked(end).ok_or(Error::Truncated)?;
            data = tail;
            let body = &page[27 + count..];
            let begun = head[5] & 2 != 0;
            let id = u32::from_le_bytes(head[14..18].try_into().map_err(|_| Error::Truncated)?);
            if serial.is_none() {
                if !begun {
                    return Err(Error::BadMagic);
                }
                if !body.starts_with(b"\x01vorbis") {
                    continue;
                }
                serial = Some(id);
            } else if begun && (over || next > 1) {
                return Err(Error::BadFormat);
            }
            if serial != Some(id) || over {
                continue;
            }
            let mut crc = 0u32;
            for (i, &b) in page.iter().enumerate() {
                let b = if (22..26).contains(&i) { 0 } else { b };
                crc = (crc << 8) ^ CRC[usize::from((crc >> 24) as u8 ^ b)];
            }
            let expected =
                u32::from_le_bytes(head[22..26].try_into().map_err(|_| Error::Truncated)?);
            let seq = u32::from_le_bytes(head[18..22].try_into().map_err(|_| Error::Truncated)?);
            if crc != expected || u64::from(seq) != next || (head[5] & 1 != 0) != inside {
                return Err(Error::BadFormat);
            }
            next += 1;
            let mut place = file.bytes.len();
            file.bytes.extend_from_slice(body);
            for &size in laces {
                place += usize::from(size);
                inside = size == 255;
                if !inside {
                    if start < place {
                        file.packets
                            .try_reserve(1)
                            .map_err(|_| Error::LimitExceeded)?;
                        file.packets.push(start..place);
                    }
                    start = place;
                }
            }
            let granule = i64::from_le_bytes(head[6..14].try_into().map_err(|_| Error::Truncated)?);
            over = head[5] & 4 != 0;
            if granule != -1 {
                if granule < 0 {
                    return Err(Error::BadFormat);
                }
                file.marks
                    .try_reserve(1)
                    .map_err(|_| Error::LimitExceeded)?;
                file.marks.push(Mark {
                    packets: file.packets.len(),
                    granule,
                    last: over,
                });
            }
        }
        if serial.is_none() {
            return Err(Error::BadMagic);
        }
        if !data.is_empty() && !over {
            return Err(Error::BadFormat);
        }
        Ok(file)
    }
}
