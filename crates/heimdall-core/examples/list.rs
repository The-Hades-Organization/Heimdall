//! Prints the saves under a root in the contract's format.
//! Usage: cargo run -p heimdall-core --example list -- ROOT

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(root) = std::env::args_os().nth(1) else {
        eprintln!("usage: list ROOT (the folder that holds one folder per package)");
        return ExitCode::FAILURE;
    };
    let snapshot = heimdall_core::saves::read(Path::new(&root));
    match serde_json::to_string_pretty(&snapshot) {
        Ok(json) => {
            println!("{json}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("could not build the JSON: {error}");
            ExitCode::FAILURE
        }
    }
}
