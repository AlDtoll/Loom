#![forbid(unsafe_code)]
use loom_gltf::{Error, Options, Result, read_buffers};
use loom_model_payload::Limits;
use std::io::{self, BufRead, Write};

fn evaluate(data: &[u8], options: Options) -> Result<Vec<u8>> {
    let mut store = read_buffers(data, options, None)?;
    let mut out = Vec::new();
    let mut word = |n: u32| out.extend(n.to_le_bytes());
    word(store.view_count() as u32);
    word(store.accessors().len() as u32);
    let mut room = 65536;
    for i in 0..store.accessors().len() {
        let a = store.accessors()[i];
        word(a.count() as u32);
        if a.count() > room / a.components() {
            continue;
        }
        room -= a.count() * a.components();
        for f in store.floats(i, &[a.element()], "comparison")?.iter() {
            word(f.to_bits())
        }
        if a.unsigned() {
            for n in store.uints(i, &[a.element()], "comparison")? {
                word(n)
            }
        }
    }
    Ok(out)
}
fn main() -> io::Result<()> {
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let data =
            loom_wire_bytes::decode_base64(line?.as_bytes()).ok_or(io::ErrorKind::InvalidData)?;
        for limits in [Limits::UNTRUSTED, Limits::PLUGIN, Limits::STANDARD] {
            let (tag, body) = match evaluate(&data, limits.into()) {
                Ok(v) => (0u8, v),
                Err(Error::NotGltf) => (1, Vec::new()),
                Err(Error::Malformed(s)) => (2, s.into_bytes()),
                Err(Error::LimitExceeded(s)) => (3, s.into_bytes()),
                Err(Error::Unsupported(s)) => (4, s.into_bytes()),
            };
            stdout.write_all(&[tag])?;
            stdout.write_all(&(body.len() as u64).to_le_bytes())?;
            stdout.write_all(&body)?;
        }
    }
    stdout.flush()
}
