//! `-h` / `--help` for the root CLI and all 11 subcommands (including nested
//! paper/episode/memory/runs actions).
//!
//! The original argparse parser prints its `format_help()` screen and exits 0 as soon as it
//! encounters `-h` or `--help` as an option, wherever that happens in the argv. The static
//! text is generated from the original parser (`help_texts.rs` + `make_help_texts.py`); this
//! module reproduces argparse's precedence rules for the claimed shapes: help after a valid
//! command path wins over extra positionals/unknown flags, but `--` before help, missing
//! values for value-taking options before help, and invalid nested actions stay on the
//! original Python path so argparse keeps its exact usage-error text/exit 2.

use std::ffi::OsString;
use std::process::ExitCode;

use super::help_texts;
use super::plan::negative_number;

const ROOT: &str = "qagent";
const TOP: [&str; 11] = [
    "allocation",
    "ask",
    "backtest",
    "chat",
    "doctor",
    "episode",
    "memory",
    "paper",
    "plan",
    "review",
    "runs",
];

fn nested_actions(command: &str) -> Option<&'static [&'static str]> {
    match command {
        "episode" => Some(&["create", "status", "export", "assess", "run"]),
        "memory" => Some(&[
            "add", "edit", "delete", "approve", "reject", "state", "export", "list", "pending",
        ]),
        "paper" => Some(&["create", "list", "status", "step", "run", "export"]),
        "runs" => Some(&["list", "show"]),
        _ => None,
    }
}

/// Long options that consume a following value, per parser path. Options not listed here
/// are flags or unknown tokens (argparse still reaches `-h/--help` after an unknown flag).
fn value_options(command: &str, action: Option<&str>) -> &'static [&'static str] {
    match (command, action) {
        ("ask" | "chat", None) => &["--file", "--portfolio"],
        ("plan", None) => &["--cash", "--position", "--fee-bps", "--min-fee"],
        ("backtest", None) => &[
            "--symbols",
            "--start",
            "--end",
            "--lookback",
            "--top-k",
            "--rebalance",
            "--initial-cash",
        ],
        ("episode", Some("create")) => &[
            "--start",
            "--end",
            "--symbols",
            "--initial-cash",
            "--source",
            "--event",
            "--hypothesis",
            "--source-packet",
        ],
        ("episode", Some("run")) => &["--steps"],
        ("paper", Some("create")) => &["--start", "--end", "--initial-cash", "--source"],
        ("paper", Some("step")) => &["--action", "--summary"],
        ("paper", Some("run")) => &["--steps"],
        ("paper", Some("export")) => &["--limit"],
        ("memory", Some("add")) => &["--category"],
        _ => &[],
    }
}

/// Resolves the parser path for a help screen from the tokens before the first `-h`/`--help`.
fn resolve_path(command: &str, before: &[&str]) -> Option<Vec<String>> {
    if command == ROOT {
        return if before.contains(&"--") {
            None
        } else {
            Some(Vec::new())
        };
    }
    if !TOP.contains(&command) {
        return None;
    }
    let mut action: Option<&str> = None;
    let mut index = 0usize;
    while index < before.len() {
        let word = before[index];
        if word == "--" {
            return None;
        }
        if word.starts_with('-') && word != "-" {
            let (name, inline) = match word.split_once('=') {
                Some((name, _)) => (name, true),
                None => (word, false),
            };
            if value_options(command, action).contains(&name) {
                if inline {
                    index += 1;
                } else {
                    let next = *before.get(index + 1)?;
                    if next.starts_with('-') && !negative_number(next) {
                        return None;
                    }
                    index += 2;
                }
            } else {
                index += 1;
            }
            continue;
        }
        if action.is_none()
            && let Some(actions) = nested_actions(command)
        {
            if actions.contains(&word) {
                action = Some(word);
                index += 1;
                continue;
            }
            // An invalid nested action is argparse's error, not a help screen.
            return None;
        }
        index += 1;
    }
    let mut path = vec![command.to_string()];
    if let Some(action) = action {
        path.push(action.to_string());
    }
    Some(path)
}

/// Returns `Some(exit 0)` when this argv is a claimed help shape; `None` keeps Python.
pub fn dispatch(command: &str, args: &[OsString]) -> Option<ExitCode> {
    let words: Vec<&str> = args.iter().map(|arg| arg.to_str()).collect::<Option<_>>()?;
    let help_index = words
        .iter()
        .position(|word| *word == "-h" || *word == "--help")?;
    let path = resolve_path(command, &words[..help_index])?;
    let resolved: Vec<&str> = path.iter().map(String::as_str).collect();
    let text = help_texts::help_for(&resolved)?;
    super::output::write_stdout(text);
    Some(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    fn resolved(command: &str, items: &[&str]) -> Option<Vec<String>> {
        let words = words(items);
        let index = words
            .iter()
            .position(|word| word == "-h" || word == "--help")?;
        let words: Vec<&str> = words.iter().map(|word| word.to_str().unwrap()).collect();
        resolve_path(command, &words[..index])
    }

    #[test]
    fn resolves_root_top_and_nested_help_paths() {
        assert_eq!(resolved(ROOT, &["--help"]), Some(vec![]));
        assert_eq!(resolved(ROOT, &["-h", "allocation"]), Some(vec![]));
        assert_eq!(resolved("ask", &["--help"]), Some(vec!["ask".into()]));
        assert_eq!(resolved("ask", &["q", "--help"]), Some(vec!["ask".into()]));
        assert_eq!(
            resolved("ask", &["--bad", "--help"]),
            Some(vec!["ask".into()])
        );
        assert_eq!(
            resolved("paper", &["--help", "create"]),
            Some(vec!["paper".into()])
        );
        assert_eq!(
            resolved("paper", &["create", "--help"]),
            Some(vec!["paper".into(), "create".into()])
        );
        assert_eq!(
            resolved("paper", &["--bad", "create", "--help"]),
            Some(vec!["paper".into(), "create".into()])
        );
        assert_eq!(
            resolved("paper", &["create", "--start", "x", "--help"]),
            Some(vec!["paper".into(), "create".into()])
        );
        assert_eq!(
            resolved("runs", &["show", "x", "--help"]),
            Some(vec!["runs".into(), "show".into()])
        );
        assert_eq!(
            resolved("episode", &["run", "x", "--help"]),
            Some(vec!["episode".into(), "run".into()])
        );
        assert_eq!(
            resolved("memory", &["approve", "x", "--help"]),
            Some(vec!["memory".into(), "approve".into()])
        );
        assert_eq!(
            resolved("doctor", &["--online", "--help"]),
            Some(vec!["doctor".into()])
        );
    }

    #[test]
    fn argparse_error_and_non_help_shapes_stay_with_python() {
        // `--` ends option parsing: `--help` after it is a positional, not help.
        assert_eq!(resolved("ask", &["--", "--help"]), None);
        // A value-taking option missing its value errors in argparse before help.
        assert_eq!(resolved("ask", &["--file", "--help"]), None);
        assert_eq!(resolved("ask", &["--portfolio", "--bad", "--help"]), None);
        assert_eq!(resolved("paper", &["create", "--start", "--help"]), None);
        // Invalid nested actions are argparse usage errors (exit 2), not help.
        assert_eq!(resolved("paper", &["nope", "--help"]), None);
        assert_eq!(resolved("runs", &["nope", "--help"]), None);
        // Inline / attached forms are not the help option.
        let words = words(&["--portfolio=-h", "--help"]);
        let index = words
            .iter()
            .position(|word| word == "-h" || word == "--help")
            .unwrap();
        let raw: Vec<&str> = words.iter().map(|word| word.to_str().unwrap()).collect();
        assert_eq!(resolve_path("ask", &raw[..index]), Some(vec!["ask".into()]));
    }

    #[test]
    fn dispatch_prints_help_and_returns_zero() {
        assert!(dispatch(ROOT, &words(&["--help"])).is_some());
        assert!(dispatch("doctor", &words(&["--help"])).is_some());
        assert!(dispatch("paper", &words(&["nope", "--help"])).is_none());
        assert!(dispatch("ask", &words(&["q"])).is_none());
    }
}
