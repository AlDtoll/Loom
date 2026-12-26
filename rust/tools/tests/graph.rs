#![forbid(unsafe_code)]
use loom_tools::{json, protocol::Fields, runner::graph::command};
use std::fs;

#[test]
fn inspects_screen_edges_reverse_users_pagination_and_errors() {
    let root = std::env::temp_dir().join(format!("graph-shop-{}", std::process::id()));
    let loom = root.join("packages/Shop/Sources/Shop/Loom");
    fs::create_dir_all(&loom).unwrap();
    fs::write(
        root.join("profile.json"),
        r#"{"name":"Shop","libraries":[],"prelude":"prelude.loom","contracts":"contracts.json"}"#,
    )
    .unwrap();
    fs::write(root.join("contracts.json"),r#"{"version":1,"contracts":{"card":{"component":"ContractCard","family":"shop","parameters":["label"],"summary":"Card","sample":"ContractCard(label: \"Tea\")","version":1}}}"#).unwrap();
    fs::write(root.join("prelude.loom"),"component PriceTag(label) { Text(label) }\ncomponent ContractCard(label) { Text(label) }\n").unwrap();
    let lib = root.join("shop.json");
    fs::write(&lib,r#"{"name":"shop","summary":"Shop helpers","functions":[
        {"name":"shop.items","parameters":[],"optional":0,"kind":"source","access":"public","summary":"Items"},
        {"name":"shop.buy","parameters":["id"],"optional":0,"kind":"action","access":"public","summary":"Buy"}
    ]}"#).unwrap();
    fs::write(
        loom.join("alpha.loom"),
        r#"import shop
state count = 0
state items = [] from shop.items()
on reset() { count = 0 }
VStack {
    PriceTag(label: "Tea")
    ContractCard(label: "Featured")
    Button("Buy") {
        count = count + 1
        shop.buy("tea")
    }
}"#,
    )
    .unwrap();
    fs::write(
        loom.join("beta.loom"),
        r#"import shop
VStack {
    PriceTag(label: "Coffee")
    Button("Order") { shop.buy("coffee") }
}"#,
    )
    .unwrap();
    fs::write(loom.join("broken.loom"), "VStack { Text( }\n").unwrap();
    let query = |words: &[&str]| {
        let mut args = vec![
            "--repo".into(),
            root.display().to_string(),
            "--profile".into(),
            root.display().to_string(),
            "--library".into(),
            lib.display().to_string(),
            "--json".into(),
        ];
        args.extend(words.iter().map(|s| s.to_string()));
        command(&args).map(|s| json::parse(&s).unwrap())
    };
    let alpha = query(&["alpha"]).unwrap();
    assert!(alpha.field("ok").is_truthy() && alpha.field("symbols").is_truthy());
    assert_eq!(alpha.string("screen"), Some("alpha"));
    for (key, expected) in [
        ("components", "ContractCard,PriceTag"),
        ("contracts", "ContractCard"),
        ("sources", "shop.items"),
        ("actions", "shop.buy"),
        ("writes", "count"),
        ("state", "count,items"),
        ("libraries", "shop"),
        ("handlers", "reset"),
    ] {
        assert_eq!(
            alpha
                .field(key)
                .as_list()
                .unwrap()
                .iter()
                .filter_map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(","),
            expected
        )
    }
    let reverse = query(&["PriceTag"]).unwrap();
    assert_eq!(reverse.integer("errors"), Some(1));
    assert_eq!(
        reverse.field("unavailable").as_list().unwrap()[0].as_str(),
        Some("broken")
    );
    assert_eq!(
        reverse
            .field("users")
            .as_list()
            .unwrap()
            .iter()
            .filter_map(|v| v.string("screen"))
            .collect::<Vec<_>>(),
        ["alpha", "beta"]
    );
    let paged = query(&["PriceTag", "--limit", "1"]).unwrap();
    assert_eq!(paged.field("users").as_list().unwrap().len(), 1);
    assert_eq!(paged.integer("next"), Some(1));
    for key in ["--limit", "--offset"] {
        for value in ["1.5", "92233720368547758070"] {
            assert_eq!(
                query(&["PriceTag", key, value]).unwrap_err(),
                format!("{key} takes an integer")
            )
        }
    }
    assert!(
        query(&["PriceTag", "--offset", "-1"])
            .unwrap_err()
            .contains("nonnegative offset")
    );
    assert_eq!(
        command(&["PriceTag".into()]).unwrap_err(),
        "A project root is required"
    );
    fs::remove_dir_all(root).unwrap()
}
