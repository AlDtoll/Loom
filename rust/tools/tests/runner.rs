#![forbid(unsafe_code)]

use loom_tools::{check::Environment, runner};
use std::fs;

#[test]
fn runner_isolates_cases_and_preserves_failed_command_locations() {
    let dir = std::env::temp_dir().join(format!("loom-run-tests-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("counter.loom");
    fs::write(
        &path,
        r#"state count = 1
on add(n) { count = count + n }
Text(count).id("title").onTap { count = count + 1 }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("test.loom"),
        r#"test "handler" {
    handle("add", args: [2])
    expect(count == 3)
    expect(element("title").text == "3")
}
test "tap" { tap("title") expect(count == 2) }
test "setup" { scenario("large") expect(count == 10) }
test "comparison" { expect(count == 4) }
test "query" { expect(!element("absent").exists) }
"#,
    )
    .unwrap();
    fs::write(
        path.with_extension("mock.json"),
        r#"{"scenarios":{"large":{"state":{"count":10}}}}"#,
    )
    .unwrap();
    let env = Environment::default();
    let report = runner::run(&dir, &env, None, None).unwrap();
    assert_eq!(
        report.summary(),
        format!(
            "4 passed, 1 failed\n{}:8 comparison: expectation failed: count == 4: count is 1, expected 4",
            path.with_extension("test.loom").display()
        )
    );
    assert!(report.json().contains(r#""scenario":"large""#));
    assert_eq!(
        runner::run(&path, &env, Some("TAP"), None)
            .unwrap()
            .summary(),
        "1 passed, 0 failed"
    );
    fs::remove_dir_all(dir).unwrap();
}
