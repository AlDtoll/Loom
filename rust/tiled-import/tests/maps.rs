#![forbid(unsafe_code)]
use loom_tiled_import::{parse, parse_with_resources};
use std::collections::HashMap;

#[test]
fn grouped_layers_keep_unsigned_gids_and_inherited_properties() {
    let map=parse(br#"{"width":2,"height":1,"tilewidth":8,"tileheight":8,"layers":[{"type":"group","name":"a","opacity":0.5,"properties":{"collides":false},"layers":[{"type":"tilelayer","name":"b","opacity":0.5,"data":[4294967295,0]}]}]}"#).unwrap();
    let layer = &map.layers[0];
    assert_eq!(layer.name, "a/b");
    assert_eq!(layer.opacity, 0.25);
    assert!(!layer.collides);
    assert_eq!(layer.gids, [u32::MAX, 0]);
}

#[test]
fn resources_stay_inside_the_supplied_tree() {
    let bytes=br#"{"width":2,"height":1,"tilewidth":8,"tileheight":8,"tilesets":[{"firstgid":1,"source":"../tiles/a.tsj"}]}"#;
    let assets = HashMap::from([(
        "tiles/a.tsj".into(),
        br#"{"tilewidth":4,"tileheight":8,"image":"../icons/a.png"}"#.to_vec(),
    )]);
    let map = parse_with_resources(bytes, "maps/main.tmj", &assets).unwrap();
    assert_eq!(map.tilesets[0].image, "icons/a.png");
    assert_eq!(
        parse_with_resources(bytes, "main.tmj", &assets).unwrap_err(),
        "asset path escapes the resource root"
    );
}
#[test]
fn checks_dimensions_before_cell_storage() {
    assert_eq!(
        parse(br#"{"width":4096,"height":257}"#).unwrap_err(),
        "map has 1052672 cells, limit 1048576"
    );
    let bytes=br#"{"width":2,"height":1,"tilewidth":8,"tileheight":8,"layers":[{"type":"tilelayer","data":[1,4294967296]}]}"#;
    assert_eq!(
        parse(bytes).unwrap_err(),
        "tile layer data holds an invalid gid"
    );
}
