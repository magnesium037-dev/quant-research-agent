//! Fixture driver for the Python differential script and the checked-in golden test.
//!
//! Usage:
//!   memory-driver                    read a JSON array of cases on stdin, print one line each
//!   memory-driver --golden <file>    also write the output as golden JSONL

use std::io::Read;
use std::process::ExitCode;

use qagent_memory::error::MemoryError;
use qagent_memory::harness::run_cases;

fn main() -> ExitCode {
    match run() {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String, MemoryError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .map_err(|error| MemoryError::os(error.to_string()))?;
    let output = run_cases(&input)?;
    if args.first().map(String::as_str) == Some("--golden") {
        let path = args
            .get(1)
            .ok_or_else(|| MemoryError::os("--golden needs a path"))?;
        std::fs::write(path, &output).map_err(|error| MemoryError::os(error.to_string()))?;
    }
    Ok(output)
}
