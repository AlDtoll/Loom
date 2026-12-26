#![forbid(unsafe_code)]

fn main() -> std::process::ExitCode {
    loom_tools::run(&std::env::args().skip(1).collect::<Vec<_>>())
}
