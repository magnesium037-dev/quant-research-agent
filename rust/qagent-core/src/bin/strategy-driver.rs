//! Fixture driver for the Python differential harness and the golden test.
//!
//! Usage: `strategy-driver < tests/fixtures/cases.json` prints one result JSON object per
//! line on stdout (exit 0); malformed fixture files print to stderr and exit 1.

use std::io::Read;
use std::process::ExitCode;

use qagent_core::harness::run_jsonl;

fn main() -> ExitCode {
    let mut input = String::new();
    if let Err(error) = std::io::stdin().read_to_string(&mut input) {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    match run_jsonl(&input) {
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
