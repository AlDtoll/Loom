#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    loom_compiler::command::run(std::env::args().skip(1).collect())
}
