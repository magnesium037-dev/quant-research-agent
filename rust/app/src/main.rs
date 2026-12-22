mod cli;
mod original;
mod units;

use std::ffi::OsString;
use std::process::ExitCode;

fn main() -> ExitCode {
    original::report_fallbacks();
    let argv: Vec<OsString> = std::env::args_os().collect();
    // argparse-owned usage errors and error-before-help shapes (including `--` shapes) are
    // answered by the raw-argv prelude before clap can strip `--` or reject unknown commands.
    if std::env::var_os("RUST_ANYTHING_MODE").is_none_or(|mode| mode != "old")
        && let Some(code) = units::dispatch_argparse(&argv[1..])
    {
        return code;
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
        && std::env::var_os("RUST_ANYTHING_MODE").is_none_or(|mode| mode != "old")
        && let Ok(matches) = cli::command().try_get_matches_from(&argv)
    {
        let (command, sub) = matches.subcommand().unwrap_or((cli::ROOT, &matches));
        if let Some(code) = units::dispatch(command, sub) {
            return code;
        }
    }
    original::run(&argv[1..])
}
