mod cli;
mod original;
mod units;

use std::ffi::OsString;
use std::process::ExitCode;

fn main() -> ExitCode {
    original::report_fallbacks();
    let argv: Vec<OsString> = std::env::args_os().collect();
    let mode_is_old = std::env::var_os("RUST_ANYTHING_MODE").is_some_and(|mode| mode == "old");
    // argparse-owned usage errors and error-before-help shapes (including `--` shapes) are
    // answered by the raw-argv prelude before clap can strip `--` or reject unknown commands.
    let mut dispatch_argv = argv.clone();
    if !mode_is_old {
        if let Some(code) = units::dispatch_argparse(&argv[1..]) {
            return code;
        }
        // Unambiguous long-option abbreviations are rewritten to canonical names for the
        // runtime parsers (`doctor --onl` -> `doctor --online`); fallback keeps the original.
        if let Some(rewritten) = units::argparse_rewrite(&argv[1..]) {
            let mut normalized = vec![argv[0].clone()];
            normalized.extend(rewritten);
            dispatch_argv = normalized;
        }
    }
    // `--` forms bypass clap (which would strip the marker or confuse `--help` after it) and
    // run the raw-argv command dispatch; the parsers handle `--` as argparse's end-of-options.
    if argv.iter().skip(1).any(|arg| arg == "--") {
        if !mode_is_old && let Some(code) = units::dispatch_raw(&argv[1..]) {
            return code;
        }
        return original::run(&argv[1..]);
    }
    // clap consumes `--` as an end-of-options marker before the trailing args reach
    // `units::dispatch`, so `... -- --help` would otherwise look like a help request.
    // argparse treats that `--help` as a positional; keep those shapes on the original.
    let mut after_double_dash = false;
    let mut help_after_double_dash = false;
    for arg in argv.iter().skip(1) {
        match arg.to_str() {
            Some("--") => after_double_dash = true,
            Some("-h" | "--help") if after_double_dash => help_after_double_dash = true,
            _ => {}
        }
    }
    if !help_after_double_dash
        && !mode_is_old
        && let Ok(matches) = cli::command().try_get_matches_from(&dispatch_argv)
    {
        let (command, sub) = matches.subcommand().unwrap_or((cli::ROOT, &matches));
        if let Some(code) = units::dispatch(command, sub) {
            return code;
        }
    }
    original::run(&argv[1..])
}
