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
fn scene(data: &[u8], options: Options) -> Result<Vec<u8>> {
    let scene = loom_gltf::read_scene(data, options, None)?;
    let mut out = Vec::new();
    fn word(out: &mut Vec<u8>, n: usize) {
        out.extend((n as u32).to_le_bytes())
    }
    word(&mut out, scene.nodes.len());
    for i in scene.order {
        let n = &scene.nodes[i];
        for value in [
            i,
            n.parent.unwrap_or(usize::MAX),
            n.active as usize,
            n.hidden as usize,
            n.mesh.unwrap_or(usize::MAX),
            n.skin.unwrap_or(usize::MAX),
            n.instances.as_ref().map_or(0, |m| m.count),
            n.name.len(),
        ] {
            word(&mut out, value);
        }
        out.extend(n.name.as_bytes());
        for value in n
            .translation
            .into_iter()
            .chain(n.rotation)
            .chain(n.scale)
            .chain(n.global.into_iter().flatten())
        {
            out.extend(value.to_le_bytes())
        }
    }
    word(&mut out, scene.skins.len());
    for skin in scene.skins {
        word(&mut out, skin.joints.len());
        for (i, m) in skin.joints.into_iter().zip(skin.inverse_bind) {
            word(&mut out, i);
            for n in m.into_iter().flatten() {
                out.extend(n.to_le_bytes())
            }
        }
    }
    Ok(out)
}
fn main() -> io::Result<()> {
    let stage = std::env::args().nth(1);
    let policies = if stage.as_deref() == Some("limits") {
        let mut p = vec![Options::from(Limits::PLUGIN); 32];
        p[0].json_bytes = 16;
        p[1].depth = 1;
        p[2].nodes = 0;
        p[3].accessors = 0;
        p[4].views = 0;
        p[5].buffers = 0;
        p[6].images = 0;
        p[7].animations = 0;
        p[8].channels = 1;
        p[9].node_depth = 0;
        p[10].morph_targets = 0;
        p[11].morph_bytes = 1;
        p[12].buffer_bytes = 1;
        p[13].image_bytes = 1;
        p[14].source_pixels = 1;
        p[15].components = 8;
        p[16].limits.file_bytes = 128;
        p[17].limits.meshes = 0;
        p[18].limits.materials = 0;
        p[19].limits.textures = 0;
        p[20].limits.vertices = 2;
        p[21].limits.triangles = 0;
        p[22].limits.texture_dimension = 1;
        p[23].limits.texture_bytes = 1;
        p[24].limits.payload_bytes = 16;
        p[25].limits.joints = 8;
        p[26].limits.clips = 0;
        p[27].limits.keys_per_track = 1;
        p[28].limits.total_keys = 1;
        p[29].limits.events = 0;
        p[30].limits.name_bytes = 1;
        p[31].limits.duration = 0.125;
        p
    } else {
        [Limits::UNTRUSTED, Limits::PLUGIN, Limits::STANDARD]
            .map(Options::from)
            .to_vec()
    };
    let evaluate: fn(&[u8], Options) -> Result<Vec<u8>> = match stage.as_deref() {
        Some("scene") => scene,
        Some("limits") | Some("textures") | Some("animated") | Some("static") | Some("payload") => {
            |data, options| loom_gltf::encoded_payload(data, options, None)
        }
        _ => evaluate,
    };
    let mut stdout = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let data =
            loom_wire_bytes::decode_base64(line?.as_bytes()).ok_or(io::ErrorKind::InvalidData)?;
        for &options in &policies {
            let (tag, body) = match evaluate(&data, options) {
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
