use std::process::ExitCode;

fn main() -> ExitCode {
    sought_elevate::server::run_helper_from_args(std::env::args().skip(1))
}
