use super::super::{Reader, Result, inputs, slots, with_state};
use super::{Resources, packet_size, page_layout::Cells, scrollable};
use loom_runtime::{
    access::AccessHost,
    binary::DecodeProfile,
    document::decode,
    layout::box_model::Size,
    model::Trust,
    page::{Page, Scroll, Surface},
    session::{Event, Input, Session},
};
use std::{
    fs::File,
    io::{self, Read, Seek, Write},
    time::Instant,
};

impl AccessHost for Cells {}

fn error(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

fn command_values(stream: &mut (impl Read + Seek), size: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut pos = 0usize;
    let mut pending = 2u64;
    loop {
        if pos > size || (pos == size && pending > 0) {
            return Err("short command".into());
        }
        let needed = if pending == 0 { pos } else { size.min(pos + 5) };
        if bytes.len() < needed {
            let start = bytes.len();
            let chunk = if start == 0 { 4096 } else { 65536 };
            if start > 0 {
                bytes.reserve_exact(size - start);
            }
            bytes.resize(size.min(pos + chunk), 0);
            stream.read_exact(&mut bytes[start..]).map_err(error)?;
        }
        if pending == 0 {
            break;
        }
        let tag = bytes[pos];
        pos += 1;
        pending -= 1;
        match tag {
            0..=2 => {}
            3 | 4 => pos += 8,
            5..=7 => {
                let count = bytes.get(pos..pos + 4).ok_or("short count")?;
                let n = u32::from_le_bytes(count.try_into().unwrap());
                pos += 4;
                match tag {
                    5 => pos = pos.saturating_add(n as usize),
                    6 => pending += u64::from(n),
                    _ => pending += 2 * u64::from(n),
                }
            }
            8 => pending += 1,
            _ => return Err("unknown value tag".into()),
        }
    }
    stream
        .seek_relative((size - bytes.len()) as i64)
        .map_err(error)?;
    bytes.truncate(pos);
    Ok(bytes)
}

fn command(stream: &mut (impl Read + Seek)) -> Result<Vec<u8>> {
    let size = packet_size(stream)?;
    let bytes = command_values(stream, size)?;
    let projection = packet_size(stream)?;
    stream.seek_relative(projection as i64).map_err(error)?;
    Ok(bytes)
}

pub(super) fn run(bytes: &[u8], header: &[u8], facts: &Resources) -> Result<()> {
    let mut meta = Reader {
        bytes: header,
        nodes: Vec::new(),
    };
    let id = meta.parse(0)?;
    let (count, viewport, dark) = inputs(
        &meta.nodes,
        0,
        vec![Input::Null; meta.nodes.len()],
        &mut |items| {
            let Input::List(
                [
                    Input::Int(count),
                    Input::Double(width),
                    Input::Double(height),
                    Input::Bool(dark),
                    Input::List([]),
                    Input::Bool(false),
                ],
            ) = items[id]
            else {
                return Err("expected benchmark without external calls".into());
            };
            Ok((
                *count,
                Size {
                    width: *width,
                    height: *height,
                },
                *dark,
            ))
        },
    )?;
    let surface = Surface {
        viewport,
        dark,
        ..Default::default()
    };
    let path = std::env::args_os()
        .nth(4)
        .ok_or("missing benchmark script")?;
    let mut stream = File::open(path).map_err(error)?;
    let first = command(&mut stream)?;
    let mut held = None;
    let mut elapsed = 0;
    with_state(bytes, &first, &mut |initial| {
        let start = Instant::now();
        let doc = decode(bytes, DecodeProfile::Bundled).map_err(error)?;
        let session =
            Session::open_with_environment(doc, Trust::App, initial, &[], facts.environment(&[])?)
                .map_err(error)?;
        held = Some(Page::open(session, surface, &mut Cells).map_err(error)?);
        elapsed = start.elapsed().as_nanos();
        Ok(())
    })?;
    drop(first);
    let mut page = held.ok_or("missing page")?;
    println!("0\topen default\t{elapsed}");
    io::stdout().flush().map_err(error)?;
    io::stdin().read_line(&mut String::new()).map_err(error)?;
    for index in 1..count {
        let frame = command(&mut stream)?;
        let mut reader = Reader {
            bytes: &frame,
            nodes: vec![],
        };
        let name = reader.parse(0)?;
        let op = reader.text(name)?;
        let arg = reader.parse(0)?;
        let nodes = &reader.nodes;
        inputs(nodes, 0, vec![Input::Null; nodes.len()], &mut |items| {
            let start = Instant::now();
            let label = match op {
                "set" => {
                    let current = page.snapshot().map_err(error)?;
                    let values = slots(current.session.document(), reader.record(arg)?, items)?;
                    let events = values
                        .into_iter()
                        .map(|(slot, value)| Event::Set(slot, value))
                        .collect::<Vec<_>>();
                    page.step(&events, &[], surface, &mut Cells)
                        .map_err(error)?;
                    "update"
                }
                "scrollIfPresent" => {
                    let layout = page.snapshot().map_err(error)?.layout;
                    let target = scrollable(layout, layout.root(), viewport, 0.0, 0.0, true)
                        .ok_or("no scroll target")?;
                    let scroll = Scroll {
                        instance: layout.instance(target).ok_or("missing scroll instance")?,
                        distance: 240.0,
                    };
                    let result = page
                        .step(&[], &[scroll], surface, &mut Cells)
                        .map_err(error)?;
                    let duration = start.elapsed().as_nanos();
                    let e = result
                        .layout
                        .element(scroll.instance as usize)
                        .ok_or("lost scroll target")?;
                    if result.layout.layout.offset(e).y != 240.0 {
                        return Err("incorrect scroll distance".into());
                    }
                    println!("{index}\t{op}\t{duration}");
                    return Ok(());
                }
                "advance" => {
                    let Input::Double(time) = items[arg] else {
                        return Err("missing frame time".into());
                    };
                    page.step(&[Event::Clock(time)], &[], surface, &mut Cells)
                        .map_err(error)?;
                    "frame"
                }
                "observe" | "idle" => {
                    page.step(&[], &[], surface, &mut Cells).map_err(error)?;
                    op
                }
                _ => return Err(format!("unsupported benchmark operation {op}")),
            };
            let duration = start.elapsed().as_nanos();
            println!("{index}\t{label}\t{duration}");
            Ok(())
        })?;
    }
    Ok(())
}

#[test]
fn command_skips_expected_state_but_reads_a_large_argument_in_full() {
    let mut script = Vec::new();
    for len in [2u32, 8192] {
        script.extend((10 + len + 16384).to_le_bytes());
        script.extend([5, 0, 0, 0, 0, 5]);
        script.extend(len.to_le_bytes());
        script.extend(std::iter::repeat_n(b'a', len as usize));
        script.extend([0; 16384]);
        script.extend(1u32.to_le_bytes());
        script.push(0);
    }
    let mut stream = io::Cursor::new(script);
    let small = command(&mut stream).unwrap();
    assert_eq!(small.len(), 12);
    assert_eq!(&small[10..12], b"aa");
    let large = command(&mut stream).unwrap();
    assert_eq!(large.len(), 8202);
    assert_eq!(&large[10..8202], &[b'a'; 8192]);
    assert_eq!(stream.position(), stream.get_ref().len() as u64);
}

#[test]
fn command_reads_nested_arguments_across_chunks_and_rejects_short_values() {
    let mut args = vec![0, 6, 2, 0, 0, 0, 5];
    args.extend(4082u32.to_le_bytes());
    args.extend([b'x'; 4082]);
    args.extend([7, 1, 0, 0, 0, 5, 1, 0, 0, 0, b'k', 8, 4]);
    args.extend(1.25f64.to_le_bytes());
    let packet = |data: &[u8]| {
        let mut bytes = (data.len() as u32).to_le_bytes().to_vec();
        bytes.extend(data);
        bytes.extend(0u32.to_le_bytes());
        io::Cursor::new(bytes)
    };
    assert_eq!(command(&mut packet(&args)).unwrap(), args);
    for len in [0, 1, 4093, 4096, args.len() - 1] {
        assert!(command(&mut packet(&args[..len])).is_err());
    }
}
