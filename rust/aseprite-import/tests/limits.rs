#![forbid(unsafe_code)]

use loom_aseprite_import::{Layout, parse};

fn file(side: u16, depth: u16, chunks: &[Vec<u8>]) -> Vec<u8> {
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

fn chunk(kind: u16, data: &[u8]) -> Vec<u8> {
    let mut v = ((data.len() + 6) as u32).to_le_bytes().to_vec();
    v.extend(kind.to_le_bytes());
    v.extend(data);
    v
}

fn layer(depth: u8, group: bool, opacity: u8) -> Vec<u8> {
    let mut data = [0; 18];
    data[0] = 1;
    data[2] = u8::from(group);
    data[4] = depth;
    data[12] = opacity;
    chunk(0x2004, &data)
}

fn cel(layer: u8, size: u16, compressed: bool, pixels: &[u8]) -> Vec<u8> {
    let mut data = vec![0; 16];
    data[0] = layer;
    data[6] = 255;
    data[7] = if compressed { 2 } else { 0 };
    data.extend(size.to_le_bytes().repeat(2));
    data.extend(pixels);
    chunk(0x2005, &data)
}

#[test]
fn expansion_is_charged_before_inflating_and_across_cels() {
    let one_zero = [120, 156, 99, 0, 0, 0, 1, 0, 1];
    let large = cel(0, 4096, true, &one_zero);
    let small = cel(0, 1, true, &one_zero);
    let image = layer(0, false, 255);
    let limit = "aseprite cels unpack to more than 16 MB in total";
    assert!(parse(&file(4, 8, &[image.clone(), small.clone()])).is_ok());
    assert_eq!(
        parse(&file(4, 32, &[image.clone(), large.clone()])).unwrap_err(),
        limit
    );
    assert_eq!(
        parse(&file(4, 8, &[image, small, large])).unwrap_err(),
        limit
    );
}

#[test]
fn translucent_ancestors_are_charged_against_draw_budget() {
    for opacity in [254, 255] {
        let mut chunks: Vec<_> = (0..5).map(|n| layer(n, true, opacity)).collect();
        chunks.extend([layer(5, false, 255), cel(5, 1, false, &[255, 0, 0, 255])]);
        let bytes = file(4096, 32, &chunks);
        let doc = parse(&bytes).unwrap();
        let mut visited = 0;
        let result = doc.compose_frames(|_, rgba| {
            assert_eq!(rgba.len(), 4096 * 4096);
            visited += 1
        });
        if opacity == 254 {
            assert_eq!(
                result.unwrap_err(),
                "aseprite cels cover more than 67108864 pixels in total"
            );
            assert_eq!(visited, 0);
        } else {
            result.unwrap();
            assert_eq!(visited, 1);
        }
    }
}

#[test]
fn frame_and_chunk_counts_are_bounded() {
    let mut data = file(1, 32, &[]);
    data[6..8].copy_from_slice(&4097u16.to_le_bytes());
    assert_eq!(
        parse(&data).unwrap_err(),
        "aseprite has 4097 frames, limit 4096"
    );
    data[6..8].copy_from_slice(&1u16.to_le_bytes());
    data[140..144].copy_from_slice(&65537u32.to_le_bytes());
    assert_eq!(
        parse(&data).unwrap_err(),
        "aseprite frame has too many chunks"
    );
    let image = layer(0, false, 255);
    assert_eq!(
        parse(&file(1, 32, &vec![image.clone(); 257])).unwrap_err(),
        "aseprite has more than 256 layers"
    );
    let mut chunks = vec![image];
    chunks.extend(vec![cel(0, 1, false, &[255; 4]); 4097]);
    assert_eq!(
        parse(&file(1, 32, &chunks)).unwrap_err(),
        "aseprite frame has more than 4096 cels"
    );
    for (kind, bytes, limit, field) in [(0x2018, 10, 1024u32, "tags"), (0x2022, 14, 4096, "slices")]
    {
        let mut data = vec![0; bytes];
        data[..4].copy_from_slice(&(limit + 1).to_le_bytes());
        assert_eq!(
            parse(&file(1, 32, &[chunk(kind, &data)])).unwrap_err(),
            format!("aseprite has more than {limit} {field}")
        );
    }
}

#[test]
fn sheet_color_count_is_checked_after_composition() {
    for colors in [60, 61, 64] {
        let rgba: Vec<u8> = (0..64).flat_map(|i| [i % colors, 0, 0, 255]).collect();
        let bytes = file(8, 32, &[layer(0, false, 255), cel(0, 8, false, &rgba)]);
        let sheet = parse(&bytes)
            .unwrap()
            .make_sprite_sheet("sprite", Layout::default());
        if colors == 60 {
            let palette = sheet.unwrap().palette;
            assert_eq!(palette.first(), Some(&0));
            assert_eq!(palette.len(), 1 + usize::from(colors));
        } else {
            assert!(sheet.unwrap_err().contains("limit 60"));
        }
    }
}
