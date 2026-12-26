#![forbid(unsafe_code)]
use loom_tools::{json, protocol::Fields, runner::drive::survey};
use std::fs;

#[test]
fn survey_selects_documents_and_restores_hidden_controls() {
    let root = std::env::temp_dir().join(format!("loom-survey-{}", std::process::id()));
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("walk.loom"),
        r#"
state show = true
VStack {
    Button("Change") { show = false }.id("change")
    if show { Button("First") { emit("first") }.id("first") }
    else { Button("Second") { emit("second") }.id("second") }
}
"#,
    )
    .unwrap();
    fs::write(root.join("simple.loom"), r#"Text("Title")"#).unwrap();
    fs::write(root.join("walk.test.loom"), "").unwrap();
    fs::write(root.join("simple.mock.loom"), "").unwrap();
    let run = |words: &[&str]| {
        let mut args = vec![
            root.to_str().unwrap().to_owned(),
            "--json".into(),
            "--cases".into(),
            "default,long,loading".into(),
            "--duration".into(),
            "100".into(),
        ];
        args.extend(words.iter().map(|s| s.to_string()));
        survey(&args)
    };
    let result = run(&["--all"]).unwrap();
    let summary = json::parse(result.lines().last().unwrap()).unwrap();
    for (key, n) in [
        ("screens", 2),
        ("cases", 6),
        ("actions", 3),
        ("findings", 0),
        ("unavailable", 2),
    ] {
        assert_eq!(summary.field(key).as_double(), Some(n as f64), "{result}")
    }
    assert!(!result.contains("refused") && !result.contains("LoomDesktop"));
    let selected = run(&["--list", "walk.loom"]).unwrap();
    assert!(!selected.contains("simple.loom"));
    assert!(selected.contains(r#""screens": 1"#));
    assert!(run(&["--list", "../outside.loom"]).is_err());
    assert!(run(&["--all", "--jobs", "13"]).is_err());
    fs::remove_dir_all(root).unwrap()
}
