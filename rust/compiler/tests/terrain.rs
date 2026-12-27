#![forbid(unsafe_code)]

use loom_compiler::{Options, Trust, compile, libraries::Libraries};

#[test]
fn terrain_arguments_and_body_type_follow_trust() {
    let libraries = Libraries::standard();
    for (trust, cap) in [(Trust::Untrusted, 128), (Trust::User, 256), (Trust::App, 512)] {
        let options = Options {
            trust,
            libraries: &libraries,
            prelude: None,
            resolver: None,
            source_id: None,
            lints: false,
            pixels: false,
        };
        let page = |fields: &str, modifier: &str| {
            format!("state n = 1\nScene3D(camera: .ortho) {{ Terrain({fields}){modifier} }}")
        };
        let source = page(&format!("size: [{cap}, 1]"), ".body3d(.dynamic)");
        let result = compile(&source, &options).unwrap();
        assert_eq!(
            result.warnings.iter().map(|w| w.message.as_str()).collect::<Vec<_>>(),
            ["Terrain uses a static heightfield body"]
        );
        for (fields, message) in [
            (format!("size: [n, {}]", cap + 1), "Terrain size exceeds the cell limit"),
            ("height: .grid([[0, n], [0, 1025]])".into(), "Terrain grid height is out of range"),
            (
                "size: [2, 2], height: .grid([[0, 0], [n, 0]])".into(),
                "Terrain grid needs one more sample than cells on each axis",
            ),
            ("height: .noise(octaves: 9)".into(), "Terrain noise argument octaves is out of range"),
        ] {
            assert_eq!(compile(&page(&fields, ""), &options).err().unwrap().message, message);
        }
        let source = page("height: .grid([[0, n], [1, 0]]), style: .blocks", ".body3d()");
        assert!(compile(&source, &options).unwrap().warnings.is_empty());
    }
}

#[test]
fn flight_sources_and_mouse_look_compile() {
    let libraries = Libraries::standard();
    let options = Options {
        trust: Trust::App,
        libraries: &libraries,
        prelude: None,
        resolver: None,
        source_id: None,
        lints: false,
        pixels: false,
    };
    compile("state x = 0\nRect().flightSource(id: \"tile\").onLook { x = locked ? dx : dy }", &options).unwrap();
}
