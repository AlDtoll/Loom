mod book;
mod floor;
mod ogg;
mod residue;
use crate::{Error, Limits, Payload, transform::Transform};
use book::{Bits, Book, width};
use floor::Floor;
use residue::Residue;

fn open(packet: &[u8], kind: u8) -> Result<Bits<'_>, Error> {
    if packet.len() < 7 || packet[0] != kind || &packet[1..7] != b"vorbis" {
        return Err(Error::BadFormat);
    }
    Bits::new(&packet[7..])
}
struct Mapping {
    couples: Vec<(usize, usize)>,
    floors: Vec<usize>,
    groups: Vec<(Vec<usize>, usize)>,
}
impl Mapping {
    fn new(
        b: &mut Bits<'_>,
        channels: usize,
        floors: usize,
        residues: usize,
    ) -> Result<Self, Error> {
        if b.read(16) != 0 {
            return Err(Error::BadFormat);
        }
        let groups = if b.flag() { b.read(4) + 1 } else { 1 };
        let count = if b.flag() { b.read(8) + 1 } else { 0 };
        let w = width(channels - 1);
        let couples: Vec<_> = (0..count).map(|_| (b.read(w), b.read(w))).collect();
        if count > 8
            || couples
                .iter()
                .any(|&(a, c)| a == c || a >= channels || c >= channels)
            || b.read(2) != 0
        {
            return Err(Error::BadFormat);
        }
        let owners: Vec<_> = (0..channels)
            .map(|_| if groups > 1 { b.read(4) } else { 0 })
            .collect();
        let parts: Vec<_> = (0..groups)
            .map(|_| {
                b.skip(8);
                (b.read(8), b.read(8))
            })
            .collect();
        if owners.iter().any(|&o| o >= groups)
            || parts.iter().any(|&(f, r)| f >= floors || r >= residues)
            || !b.has(0)
        {
            return Err(Error::BadFormat);
        }
        Ok(Self {
            couples,
            floors: owners.iter().map(|&i| parts[i].0).collect(),
            groups: parts
                .iter()
                .enumerate()
                .map(|(i, p)| ((0..channels).filter(|&c| owners[c] == i).collect(), p.1))
                .collect(),
        })
    }
}
struct Decoder {
    sizes: [usize; 2],
    books: Vec<Book>,
    floors: Vec<Floor>,
    residues: Vec<Residue>,
    mappings: Vec<Mapping>,
    modes: Vec<(bool, usize)>,
    windows: [Vec<f32>; 2],
    transforms: [Transform; 2],
    spectra: Vec<Vec<f32>>,
    tails: Vec<Vec<f32>>,
    wave: Vec<f32>,
    residue_scratch: residue::Scratch,
}
impl Decoder {
    fn new(channels: usize, sizes: [usize; 2], setup: &[u8]) -> Result<Self, Error> {
        let mut b = open(setup, 5)?;
        let mut room = (1 << 20, 1 << 22);
        let books = (0..b.read(8) + 1)
            .map(|_| Book::new(&mut b, &mut room))
            .collect::<Result<Vec<_>, _>>()?;
        for _ in 0..b.read(6) + 1 {
            if b.read(16) != 0 {
                return Err(Error::BadFormat);
            }
        }
        let floors = (0..b.read(6) + 1)
            .map(|_| Floor::new(&mut b, &books, sizes))
            .collect::<Result<Vec<_>, _>>()?;
        let residues = (0..b.read(6) + 1)
            .map(|_| Residue::new(&mut b, &books))
            .collect::<Result<Vec<_>, _>>()?;
        let mappings = (0..b.read(6) + 1)
            .map(|_| Mapping::new(&mut b, channels, floors.len(), residues.len()))
            .collect::<Result<Vec<_>, _>>()?;
        let modes = (0..b.read(6) + 1)
            .map(|_| {
                let long = b.flag();
                let plain = b.read(32) == 0;
                let map = b.read(8);
                if !plain || map >= mappings.len() {
                    return Err(Error::BadFormat);
                }
                Ok((long, map))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if !b.flag() || !b.has(0) {
            return Err(Error::BadFormat);
        }
        let windows = sizes.map(|size| {
            (0..size / 2)
                .map(|i| {
                    let turn = (std::f64::consts::PI * (i as f64 + 0.5) / size as f64).sin();
                    (std::f64::consts::PI / 2.0 * turn * turn).sin() as f32
                })
                .collect()
        });
        let transforms = [
            Transform::new(sizes[0] / 2, 1.0).ok_or(Error::BadFormat)?,
            Transform::new(sizes[1] / 2, 1.0).ok_or(Error::BadFormat)?,
        ];
        Ok(Self {
            sizes,
            books,
            floors,
            residues,
            mappings,
            modes,
            windows,
            transforms,
            spectra: vec![vec![0.0; sizes[1] / 2]; channels],
            tails: vec![Vec::new(); channels],
            wave: vec![0.0; sizes[1]],
            residue_scratch: residue::Scratch::default(),
        })
    }
    fn mode(&self, b: &mut Bits<'_>) -> Result<(bool, usize), Error> {
        let audio = !b.flag();
        let index = b.read(width(self.modes.len() - 1));
        if !audio || !b.has(0) {
            return Err(Error::BadFormat);
        }
        self.modes.get(index).copied().ok_or(Error::BadFormat)
    }
    fn decode(&mut self, p: &[u8], planes: &mut [Vec<f32>]) -> Result<(), Error> {
        let mut b = Bits::new(p)?;
        let (long, map) = self.mode(&mut b)?;
        let kind = usize::from(long);
        let count = self.sizes[kind] / 2;
        if long {
            b.skip(2);
        }
        let map = &self.mappings[map];
        let shapes: Vec<_> = map
            .floors
            .iter()
            .map(|&f| self.floors[f].decode(&mut b, &self.books))
            .collect();
        let mut heard: Vec<_> = shapes.iter().map(Option::is_some).collect();
        for &(a, c) in &map.couples {
            if heard[a] || heard[c] {
                heard[a] = true;
                heard[c] = true;
            }
        }
        for (s, &h) in self.spectra.iter_mut().zip(&heard) {
            if h {
                s[..count].fill(0.0);
            }
        }
        for (chs, r) in &map.groups {
            self.residues[*r].decode(
                &mut b,
                &self.books,
                &mut self.spectra,
                chs,
                &heard,
                count,
                &mut self.residue_scratch,
            );
        }
        for &(a, c) in map.couples.iter().rev() {
            if heard[a] || heard[c] {
                for i in 0..count {
                    let x = self.spectra[a][i];
                    let y = self.spectra[c][i];
                    let other = if (x > 0.0) == (y > 0.0) { x - y } else { x + y };
                    (self.spectra[a][i], self.spectra[c][i]) =
                        if y > 0.0 { (x, other) } else { (other, x) };
                }
            }
        }
        for (i, plane) in planes.iter_mut().enumerate() {
            if let Some(shape) = &shapes[i] {
                self.floors[map.floors[i]].apply(shape, &mut self.spectra[i][..count]);
                self.transforms[kind]
                    .inverse(&self.spectra[i], &mut self.wave)
                    .ok_or(Error::BadFormat)?;
            } else {
                self.wave[..2 * count].fill(0.0);
            }
            let tail = &mut self.tails[i];
            let last = tail.len();
            if last > 0 {
                let shared = count.min(last);
                let before = (last - shared) / 2;
                let skipped = (count - shared) / 2;
                let rise = &self.windows[usize::from(shared != self.sizes[0] / 2)];
                plane
                    .try_reserve((last + count) / 2)
                    .map_err(|_| Error::LimitExceeded)?;
                plane.extend_from_slice(&tail[..before]);
                for j in 0..shared {
                    plane.push(
                        tail[before + j] * rise[shared - 1 - j] + self.wave[skipped + j] * rise[j],
                    );
                }
                plane.extend_from_slice(&self.wave[skipped + shared..count]);
            }
            tail.clear();
            tail.extend_from_slice(&self.wave[count..2 * count]);
        }
        Ok(())
    }
}
pub fn decode_ogg(input: &[u8], limits: Limits) -> Result<Payload, Error> {
    if !i64::try_from(input.len()).is_ok_and(|n| n <= limits.max_file_bytes) {
        return Err(Error::LimitExceeded);
    }
    if !input.starts_with(b"OggS") {
        return Err(Error::BadMagic);
    }
    let file = ogg::File::parse(input)?;
    if file.packets.len() <= 3 {
        return Err(Error::Truncated);
    }
    let packet = |i: usize| &file.bytes[file.packets[i].clone()];
    let mut header = open(packet(0), 1)?;
    if header.read(32) != 0 {
        return Err(Error::UnsupportedVersion);
    }
    let channels = header.read(8);
    let rate = header.read(32) as u32;
    header.skip(96);
    let sizes = [1 << header.read(4), 1 << header.read(4)];
    if channels == 0
        || rate == 0
        || sizes[0] < 64
        || sizes[0] > sizes[1]
        || sizes[1] > 8192
        || !header.flag()
    {
        return Err(Error::BadFormat);
    }
    open(packet(1), 3)?;
    let mut decoder = Decoder::new(channels, sizes, packet(2))?;
    let longest = limits.max_frames(i64::from(rate));
    let mut marks = file.marks.iter().filter(|m| m.packets > 3);
    let first = marks.next();
    let final_mark = marks.last().or(first);
    let (mut last, mut count, mut start) = (0i64, 0i64, 0i64);
    let mut packets = Vec::new();
    for i in 3..file.packets.len() {
        let p = packet(i);
        let (long, _) = decoder.mode(&mut Bits::new(p)?)?;
        let size = sizes[usize::from(long)] as i64;
        if last != 0 {
            count = count
                .checked_add((last + size) / 4)
                .ok_or(Error::LimitExceeded)?;
        }
        last = size;
        if count / 2 > longest {
            return Err(Error::LimitExceeded);
        }
        if let Some(m) = first.filter(|m| m.packets == i + 1 && !m.last) {
            start = m.granule - count;
        }
        packets.try_reserve(1).map_err(|_| Error::LimitExceeded)?;
        packets.push(p);
    }
    let mut skipped = 0;
    let mut end = count;
    if let Some(m) = final_mark.filter(|m| m.granule < 1 << 48) {
        skipped = (-start).max(0);
        if m.last {
            end = count.min(skipped + m.granule - start.max(0));
        }
    }
    if !limits.allows_format(i64::from(rate), channels) || end <= skipped {
        return Err(Error::BadFormat);
    }
    let longest = longest
        .max(0)
        .min(limits.max_payload_bytes.saturating_sub(16).max(0) / 4 / channels as i64);
    if end - skipped > longest {
        return Err(Error::LimitExceeded);
    }
    crate::track::decode(
        rate,
        channels,
        packets,
        skipped as usize,
        end as usize,
        file.bytes.len(),
        limits,
        |p, planes| decoder.decode(p, planes),
    )
}
