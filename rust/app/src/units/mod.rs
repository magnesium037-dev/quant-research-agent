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
/// command (optionally after a leading `--`) and hands the remaining tokens to the same
/// command parsers as [`dispatch`]. Parsers treat `--` as argparse's end-of-options marker.
pub fn dispatch_raw(args: &[OsString]) -> Option<ExitCode> {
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
    dispatch_words(command, rest)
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
