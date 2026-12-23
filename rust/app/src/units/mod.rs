//! Front-door wiring for commands whose logic lives in the direct-port crates
//! (`rust/store`, `rust/qagent-planning`, `rust/qagent-backtest`, `rust/qagent-paper`).
//!
//! `store.py` is a direct Rust port rather than a bridged rust-anything unit (ADR-007), so
//! these commands are wired here by hand instead of through `app wire`. `main.rs` calls
//! [`dispatch`] before falling back to the original Python CLI; returning `None` keeps
//! that fallback, and every unclaimed command or argument shape does so.

mod argparse;
mod ask;
mod backtest;
mod commands;
mod doctor;
mod episode;
mod fixture;
mod help;
mod help_texts;
mod home;
mod market;
mod material_fixture;
mod output;
mod paper;
mod plan;
mod pynum;

use std::ffi::OsString;
use std::process::ExitCode;

use clap::ArgMatches;
use store::StoreError;

/// Argparse usage-error/help-error prelude over the raw argv (runs before clap, which does not
/// model argparse's usage text, unknown commands, `--` extras, or error precedence).
pub fn dispatch_argparse(args: &[OsString]) -> Option<ExitCode> {
    argparse::dispatch(args)
}

/// Canonicalizes unambiguous long-option abbreviations for the clap/runtime dispatch path.
pub fn argparse_rewrite(args: &[OsString]) -> Option<Vec<OsString>> {
    argparse::rewrite(args)
}

/// Raw-argv dispatch for `--` forms (and anything clap would rewrite): resolves the top-level
/// command and hands the remaining tokens to the same command parsers as [`dispatch`].
/// Argparse's subparser positional consumes a `--` directly before the command or before a
/// nested action (`-- paper status ID`, `paper -- export ...`), so those markers are stripped
/// here; markers inside an action's arguments stay for the parsers (argparse's end-of-options
/// / positional-absorption rules).
pub fn dispatch_raw(args: &[OsString]) -> Option<ExitCode> {
    // Canonicalize unambiguous long-option abbreviations the same way the clap path does
    // (`paper -- export --lim 1 ID` → `--limit`), then drop the markers argparse consumed.
    let rewritten = argparse::rewrite(args);
    let (command, rest) = strip_consumed_markers(rewritten.as_deref().unwrap_or(args))?;
    dispatch_words(command, rest)
}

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

/// Commands whose parser has a nested subcommand action (`paper`, `episode`, `memory`, `runs`).
const NESTED: [&str; 4] = ["episode", "memory", "paper", "runs"];

/// Splits raw argv into the top-level command and the tokens its command parser receives:
/// a leading `--` before the command and a `--` directly before a valid nested action are
/// consumed by argparse's subparser positional and dropped. `None` means "not a claimed
/// top-level command" and keeps the Python fallback.
fn strip_consumed_markers(args: &[OsString]) -> Option<(&str, &[OsString])> {
    let args = if args.first().is_some_and(|arg| arg == "--") {
        &args[1..]
    } else {
        args
    };
    let (command, rest) = args.split_first()?;
    let command = command.to_str()?;
    if !TOP.contains(&command) {
        return None;
    }
    let nested_marker = NESTED.contains(&command)
        && rest.first().is_some_and(|arg| arg == "--")
        && rest
            .get(1)
            .and_then(|arg| arg.to_str())
            .is_some_and(|action| argparse::nested_action(command, action));
    let rest = if nested_marker { &rest[1..] } else { rest };
    Some((command, rest))
}

pub fn dispatch(command: &str, matches: &ArgMatches) -> Option<ExitCode> {
    let args: Vec<OsString> = matches
        .get_many::<OsString>("args")
        .map(|values| values.cloned().collect())
        .unwrap_or_default();
    dispatch_words(command, &args)
}

fn dispatch_words(command: &str, args: &[OsString]) -> Option<ExitCode> {
    if let Some(code) = help::dispatch(command, args) {
        return Some(code);
    }
    if let Some(request) = doctor::parse(command, args) {
        return Some(doctor::run(request));
    }
    if let Some(request) = ask::parse(command, args) {
        let home = match commands::store_home() {
            Ok(Some(home)) => home,
            Ok(None) => return None,
            Err(error) => return Some(fail(&error)),
        };
        return ask::run(&home, request);
    }
    if let Some(request) = episode::parse(command, args) {
        let home = match commands::store_home() {
            Ok(Some(home)) => home,
            Ok(None) => return None,
            Err(error) => return Some(fail(&error)),
        };
        return episode::run(&home, request);
    }
    if let Some(request) = plan::parse(command, args) {
        let home = match commands::store_home() {
            Ok(Some(home)) => home,
            Ok(None) => return None,
            Err(error) => return Some(fail(&error)),
        };
        return Some(plan::run(request, &home));
    }
    let claimed = if let Some(words) = paper::parse(command, args) {
        Some(Claim::Paper(words))
    } else {
        backtest::parse(command, args).map(Claim::Backtest)
    };
    if let Some(claimed) = claimed {
        let home = match commands::store_home() {
            Ok(Some(home)) => home,
            Ok(None) => return None,
            Err(error) => return Some(fail(&error)),
        };
        return Some(match claimed {
            Claim::Paper(words) => paper::run(&home, &words),
            Claim::Backtest(request) => backtest::run(request, &home),
        });
    }
    let request = commands::parse(command, args)?;
    let home = match commands::store_home() {
        Ok(Some(home)) => home,
        Ok(None) => return None,
        Err(error) => return Some(fail(&error)),
    };
    let keys = commands::redaction_keys();
    match commands::execute(request, &home) {
        Ok(value) => match output::render_output(&value, &keys) {
            Ok(text) => {
                output::write_stdout(&text);
                Some(ExitCode::SUCCESS)
            }
            Err(error) => Some(fail_with(&error, &keys)),
        },
        Err(error) => Some(fail_with(&error, &keys)),
    }
}

enum Claim {
    Paper(Vec<String>),
    Backtest(backtest::Request),
}

fn fail(error: &StoreError) -> ExitCode {
    fail_with(error, &commands::redaction_keys())
}

fn fail_with(error: &StoreError, keys: &[String]) -> ExitCode {
    output::write_stderr(&commands::format_error(error, keys));
    ExitCode::from(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(items: &[&str]) -> Option<(String, Vec<String>)> {
        let args: Vec<OsString> = items.iter().map(OsString::from).collect();
        strip_consumed_markers(&args).map(|(command, rest)| {
            (
                command.to_string(),
                rest.iter()
                    .map(|arg| arg.to_string_lossy().into_owned())
                    .collect(),
            )
        })
    }

    fn words(items: &[&str]) -> (String, Vec<String>) {
        (
            items[0].to_string(),
            items[1..].iter().map(|item| (*item).to_string()).collect(),
        )
    }

    #[test]
    fn consumed_markers_are_stripped_before_dispatch() {
        // A `--` before the command or before a valid nested action is consumed by argparse's
        // subparser positional; action-level `--` markers stay for the command parsers.
        for (input, expected) in [
            (
                &["paper", "--", "export", "--limit", "1", "id"][..],
                &["paper", "export", "--limit", "1", "id"][..],
            ),
            (&["--", "paper", "status", "id"], &["paper", "status", "id"]),
            (
                &["--", "paper", "--", "export", "--limit", "1", "id"],
                &["paper", "export", "--limit", "1", "id"],
            ),
            (
                &["episode", "--", "run", "id", "--steps", "1"],
                &["episode", "run", "id", "--steps", "1"],
            ),
            (&["memory", "--", "list"], &["memory", "list"]),
            (&["runs", "--", "show", "abc"], &["runs", "show", "abc"]),
            (
                &["paper", "status", "--", "--help"],
                &["paper", "status", "--", "--help"],
            ),
            (
                &["paper", "run", "--steps", "1", "--", "--help"],
                &["paper", "run", "--steps", "1", "--", "--help"],
            ),
            (&["--", "allocation"], &["allocation"]),
            (&["--", "ask", "--", "--help"], &["ask", "--", "--help"]),
        ] {
            assert_eq!(raw(input), Some(words(expected)), "{input:?}");
        }
        // Only a *valid* nested action lets the marker be stripped; everything else is left
        // for the prelude (which owns invalid choices) or the Python fallback.
        assert_eq!(
            raw(&["paper", "--", "--help"]),
            Some((
                "paper".to_string(),
                vec!["--".to_string(), "--help".to_string()]
            ))
        );
        assert_eq!(
            raw(&["paper", "--", "nope"]),
            Some((
                "paper".to_string(),
                vec!["--".to_string(), "nope".to_string()]
            ))
        );
        assert_eq!(raw(&["nope", "x"]), None);
        assert_eq!(raw(&["--", "nope"]), None);
        assert_eq!(raw(&[]), None);
    }

    #[test]
    fn raw_dispatch_canonicalizes_option_abbreviations() {
        // The raw path rewrites unambiguous long-option abbreviations before stripping the
        // consumed markers, mirroring `argparse_rewrite` on the clap path.
        let args: Vec<OsString> = ["paper", "--", "export", "--lim", "1", "id"]
            .iter()
            .map(OsString::from)
            .collect();
        let rewritten = argparse::rewrite(&args).expect("abbreviation is unambiguous");
        let (command, rest) = strip_consumed_markers(&rewritten).expect("paper is a command");
        let rest: Vec<&str> = rest.iter().map(|arg| arg.to_str().unwrap()).collect();
        assert_eq!(command, "paper");
        assert_eq!(rest, ["export", "--limit", "1", "id"]);
    }
}
