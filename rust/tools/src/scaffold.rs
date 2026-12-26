use crate::{arguments::Arguments, docs::quote, files};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
fn contents(kind: &str, name: &str) -> Result<Vec<(String, String)>, String> {
    if !matches!(kind, "screen" | "component" | "plugin") {
        return Err("choose screen, component or plugin".into());
    }
    if !files::valid_id(name)
        || matches!(
            name.rsplit('.').find(|s| !s.is_empty()),
            Some("test" | "mock" | "default")
        )
    {
        return Err("use a file name with letters, digits, dots, underscores or hyphens".into());
    }
    let mut symbol = String::new();
    for part in name.split(['.', '-', '_']).filter(|s| !s.is_empty()) {
        symbol.push(part.as_bytes()[0].to_ascii_uppercase() as char);
        symbol.push_str(&part[1..])
    }
    if symbol.is_empty() {
        return Err("include a letter or digit in the name".into());
    }
    if symbol.as_bytes()[0].is_ascii_digit() {
        symbol.insert_str(0, "Loom")
    }
    let mut main = String::from("state label = \"Preview\"\n");
    if kind == "plugin" {
        main.push_str(&format!("meta plugin = \"{name}\"\n"))
    }
    let body = r#"Text(label).id("title")"#;
    if kind == "component" {
        if include_str!("../resources/views.txt")
            .lines()
            .any(|view| view == symbol)
        {
            symbol.push_str("Component")
        }
        main.push_str(&format!(
            "component {symbol}(label) {{ {body} }}\n{symbol}(label: label)\n"
        ))
    } else {
        main.push_str(&format!("VStack {{ {body} }}.id(\"root\")\n"))
    }
    let mut files=vec![
        (format!("{name}.loom"),main),
        (format!("{name}.test.loom"),r#"test "renders the fixture" { expect(element("title").visible); expect(element("title").text == "Example") }
"#.to_owned()),
        (format!("{name}.mock.json"),r#"{
  "state": {"label": "Example"},
  "scenarios": {"dark": {"theme": "dark"}}
}
"#.to_owned())
    ];
    if kind == "plugin" {
        files.push((
            format!("{symbol}Plugin.swift"),
            include_str!("../resources/plugin.template")
                .replace(r"\(symbol)", &symbol)
                .replace(r"\(name)", name),
        ))
    }
    Ok(files)
}

pub fn create(root: &Path, kind: &str, path: Option<&str>) -> Result<Vec<PathBuf>, String> {
    let default = format!("example.{kind}");
    let target = root.join(path.unwrap_or(&default));
    let name = if target.extension().is_some_and(|s| s == "loom") {
        target.file_stem()
    } else {
        target.file_name()
    }
    .and_then(|s| s.to_str())
    .unwrap_or("");
    let files = contents(kind, name)?;
    let folder = target.parent().unwrap_or(root);
    fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let folder = folder.canonicalize().map_err(|e| e.to_string())?;
    let paths = files
        .iter()
        .map(|(name, _)| folder.join(name))
        .collect::<Vec<_>>();
    if let Some(path) = paths.iter().find(|p| p.symlink_metadata().is_ok()) {
        return Err(format!("already exists: {}", path.display()));
    }
    let mut created = 0;
    for (path, (_, body)) in paths.iter().zip(files) {
        let result = fs::File::create_new(path).and_then(|mut file| {
            created += 1;
            file.write_all(body.as_bytes())
        });
        if let Err(error) = result {
            for file in &paths[..created] {
                let _ = fs::remove_file(file);
            }
            return Err(error.to_string());
        }
    }
    Ok(paths)
}
pub fn command(args: &[String]) -> Result<String, String> {
    let parsed = Arguments::parse("new", args, &["--repo"], &[])?;
    parsed.require("new", 1..=2)?;
    let root = std::env::current_dir().map_err(|e| e.to_string())?;
    let paths = create(&root, parsed.words[0], parsed.words.get(1).copied())?;
    if parsed.json {
        let files = paths
            .iter()
            .map(|p| quote(&p.to_string_lossy()))
            .collect::<Vec<_>>()
            .join(",");
        return Ok(format!(r#"{{"files":[{files}],"ok":true}}"#));
    }
    let shown = paths
        .iter()
        .map(|p| {
            if p.parent() == Some(&root) {
                p.file_name().unwrap().to_string_lossy().into_owned()
            } else {
                p.display().to_string()
            }
        })
        .collect::<Vec<_>>();
    Ok(format!("Created {}", shown.join(", ")))
}
