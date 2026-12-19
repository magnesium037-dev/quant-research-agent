//! Deterministic scenario driver and DB dumper for the Python differential script.
//!
//! Usage:
//!   store-driver                 read scenario array JSON from stdin, print output JSON
//!   store-driver --dump-db <db>  print the logical dump of a `research.db` file
//!   store-driver --inspect-dir <dir>  open the store in <dir> and print approved memories and runs
//!   store-driver --golden <file> write the scenario output as golden JSON

use std::io::Read;
use std::process::ExitCode;

use store::pyjson::display;
use store::{scenario, StoreError};

fn main() -> ExitCode {
    match run() {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<String, StoreError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--dump-db") {
        let path = args
            .get(1)
            .ok_or_else(|| StoreError::new("ValueError", "--dump-db needs a path"))?;
        let dump = scenario::dump_path(&path.into())?;
        return display(&dump, false);
    }
    if args.first().map(String::as_str) == Some("--inspect-dir") {
        let dir = args
            .get(1)
            .ok_or_else(|| StoreError::new("ValueError", "--inspect-dir needs a path"))?;
        let mut store = store::Store::new(dir)?;
        let memories = store.memory_list("approved")?;
        let runs = store.list_runs()?;
        store.close()?;
        let mut out = serde_json::Map::new();
        out.insert("memory_list".to_string(), memories);
        out.insert("runs".to_string(), runs);
        return display(&serde_json::Value::Object(out), false);
    }
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .map_err(|error| StoreError::new("OSError", error.to_string()))?;
    let scenarios: serde_json::Value = serde_json::from_str(&input)
        .map_err(|error| StoreError::new("ValueError", error.to_string()))?;
    let output = scenario::run_all(&scenarios)?;
    let text = display(&output, false)?;
    if args.first().map(String::as_str) == Some("--golden") {
        let path = args
            .get(1)
            .ok_or_else(|| StoreError::new("ValueError", "--golden needs a path"))?;
        std::fs::write(path, format!("{text}\n"))
            .map_err(|error| StoreError::new("OSError", error.to_string()))?;
    }
    Ok(text)
}
