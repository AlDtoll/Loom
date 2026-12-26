pub fn file(side: u16, depth: u16, chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut data = vec![0; 144];
    for (at, n) in [
        (4, 0xa5e0u16),
        (6, 1),
        (8, side),
        (10, side),
        (12, depth),
        (14, 3),
        (132, 0xf1fa),
        (136, 100),
    ] {
        data[at..at + 2].copy_from_slice(&n.to_le_bytes());
    }
    data[140..144].copy_from_slice(&(chunks.len() as u32).to_le_bytes());
    for chunk in chunks {
        data.extend_from_slice(chunk);
    }
    let len = data.len() as u32;
    data[..4].copy_from_slice(&len.to_le_bytes());
    data[128..132].copy_from_slice(&(len - 128).to_le_bytes());
    data
}

pub fn chunk(kind: u16, data: &[u8]) -> Vec<u8> {
    let mut v = ((data.len() + 6) as u32).to_le_bytes().to_vec();
    v.extend(kind.to_le_bytes());
    v.extend(data);
    v
}

pub fn layer(depth: u8, group: bool, opacity: u8) -> Vec<u8> {
    let mut data = [0; 18];
    data[0] = 1;
    data[2] = u8::from(group);
    data[4] = depth;
    data[12] = opacity;
    chunk(0x2004, &data)
}

pub fn cel(layer: u8, size: u16, compressed: bool, pixels: &[u8]) -> Vec<u8> {
    let mut data = vec![0; 16];
    data[0] = layer;
    data[6] = 255;
    data[7] = if compressed { 2 } else { 0 };
    data.extend(size.to_le_bytes().repeat(2));
    data.extend(pixels);
    chunk(0x2005, &data)
}
