#![forbid(unsafe_code)]

use loom_tiled_import::{MAX_BYTES, parse, parse_with_resources};
use std::collections::HashMap;

fn map(field: &str) -> String {
    format!(r#"{{"width":1,"height":1,"tilewidth":1,"tileheight":1,{field}}}"#)
}

fn layers(entries: &str) -> String {
    map(&format!(r#""layers":[{entries}]"#))
}

#[test]
fn byte_budget_includes_each_external_tileset() {
    let mut data = map(r#""tilesets":[{"source":"a.tsj","firstgid":1}]"#).into_bytes();
    let mut asset = br#"{"tilewidth":1,"tileheight":1,"image":"a.png"}"#.to_vec();
    asset.resize(MAX_BYTES - data.len(), b' ');
    let valid = HashMap::from([("a.tsj".to_owned(), asset)]);
    assert!(parse_with_resources(&data, "level.tmj", &valid).is_ok());
    data.push(b' ');
    assert!(
        parse_with_resources(&data, "level.tmj", &valid)
            .unwrap_err()
            .contains("map and tilesets exceed 8388608 bytes")
    );
    data.resize(MAX_BYTES + 1, b' ');
    assert_eq!(
        parse(&data).unwrap_err(),
        "map is 8388609 bytes, limit 8388608"
    );
}

#[test]
fn nested_groups_and_total_layer_cells_are_bounded() {
    let tile = r#"{"type":"tilelayer","data":[0]}"#;
    let mut entry = tile.to_string();
    for _ in 0..7 {
        entry = format!(r#"{{"type":"group","layers":[{entry}]}}"#);
    }
    assert_eq!(parse(layers(&entry).as_bytes()).unwrap().layers.len(), 1);
    entry = format!(r#"{{"type":"group","layers":[{entry}]}}"#);
    assert_eq!(
        parse(layers(&entry).as_bytes()).unwrap_err(),
        "layer groups nest deeper than 8"
    );
    assert_eq!(
        parse(layers(&[tile; 16].join(",")).as_bytes())
            .unwrap()
            .layers
            .len(),
        16
    );
    assert_eq!(
        parse(layers(&[tile; 17].join(",")).as_bytes()).unwrap_err(),
        "map has more than 16 tile layers"
    );
    let two = layers(&format!(
        r#"{tile},{{"type":"tilelayer","width":1024,"height":1024}}"#
    ));
    assert_eq!(
        parse(two.as_bytes()).unwrap_err(),
        "tile layers have more than 1048576 cells in total"
    );
}

#[test]
fn object_property_and_set_counts_are_checked() {
    let entries = vec!["{}"; 4097].join(",");
    let objects = layers(&format!(
        r#"{{"type":"objectgroup","objects":[{entries}]}}"#
    ));
    assert_eq!(
        parse(objects.as_bytes()).unwrap_err(),
        "map has more than 4096 objects"
    );
    let fields = (0..65)
        .map(|i| format!(r#""key{i}":true"#))
        .collect::<Vec<_>>()
        .join(",");
    let props = layers(&format!(
        r#"{{"type":"tilelayer","properties":{{{fields}}},"data":[0]}}"#
    ));
    assert_eq!(
        parse(props.as_bytes()).unwrap_err(),
        "more than 64 properties"
    );
    let sets = map(&format!(r#""tilesets":[{}]"#, ["{}"; 33].join(",")));
    assert_eq!(
        parse(sets.as_bytes()).unwrap_err(),
        "map has 33 tilesets, limit 32"
    );
}
