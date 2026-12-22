"""Regenerate `rust/app/src/units/help_texts.rs` from the ORIGINAL argparse parser.

Usage (from the repository root):

    .venv\\Scripts\\python.exe rust\\app\\tests\\make_help_texts.py

The static table covers the root parser, the 11 top-level subcommands and every nested
paper/episode/memory/runs subcommand (34 help screens). Text is `parser.format_help()` with
the default 80-column argparse width (no `COLUMNS` override; piped/non-tty default) and a
single trailing newline removed, because `output.write_stdout` appends the platform newline.
Each screen is verified to end with exactly one `\\n` so Windows CRLF output stays byte-equal.
"""

import argparse
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / ".venv" / "Lib" / "site-packages"))
sys.path.insert(0, str(ROOT / "src"))

from qagent.cli import parser  # noqa: E402

OUT = ROOT / "rust" / "app" / "src" / "units" / "help_texts.rs"

PATHS = [
    [],
    ["allocation"],
    ["ask"],
    ["backtest"],
    ["chat"],
    ["doctor"],
    ["episode"],
    ["episode", "create"],
    ["episode", "status"],
    ["episode", "export"],
    ["episode", "assess"],
    ["episode", "run"],
    ["memory"],
    ["memory", "add"],
    ["memory", "edit"],
    ["memory", "delete"],
    ["memory", "approve"],
    ["memory", "reject"],
    ["memory", "state"],
    ["memory", "export"],
    ["memory", "list"],
    ["memory", "pending"],
    ["paper"],
    ["paper", "create"],
    ["paper", "list"],
    ["paper", "status"],
    ["paper", "step"],
    ["paper", "run"],
    ["paper", "export"],
    ["plan"],
    ["review"],
    ["runs"],
    ["runs", "list"],
    ["runs", "show"],
]


def subparser_for(path):
    current = parser()
    for name in path:
        actions = [
            action
            for action in current._actions
            if isinstance(action, argparse._SubParsersAction)
        ]
        assert actions, f"{path}: no subparsers under {name}"
        current = actions[0].choices[name]
    return current


def rust_raw(text):
    # Raw string safe delimiter: choose enough '#' to avoid the terminator.
    hashes = "#"
    while f'"{hashes}' in text:
        hashes += "#"
    return f'r{hashes}"{text}"{hashes}'


def main():
    arms = []
    for path in PATHS:
        text = subparser_for(path).format_help()
        assert text.endswith("\n") and not text.endswith("\n\n"), (path, repr(text[-4:]))
        text = text[:-1]
        pattern = "[]" if not path else "[" + ", ".join(f'"{item}"' for item in path) + "]"
        arms.append(f"        {pattern} => Some({rust_raw(text)}),")
    body = "\n".join(arms)
    source = f"""//! Static `--help`/`-h` screens generated from the ORIGINAL argparse parser by
//! `rust/app/tests/make_help_texts.py` (34 screens: root, 11 subcommands, nested
//! paper/episode/memory/runs actions). Do not edit by hand; regenerate with the script.
//!
//! Text is the original `format_help()` at the default 80-column width with the final
//! newline removed (`write_stdout` adds the platform newline). `Cargo.toml`/`--help` text is
//! compared byte-for-byte by the app cases `help-root`, `help-paper-create`, `help-doctor`.

pub fn help_for(path: &[&str]) -> Option<&'static str> {{
    match path {{
{body}
        _ => None,
    }}
}}

#[cfg(test)]
mod tests {{
    use super::*;

    #[test]
    fn every_generated_screen_is_reachable_and_nonempty() {{
        let paths: &[&[&str]] = &[
            &[],
            &["allocation"], &["ask"], &["backtest"], &["chat"], &["doctor"],
            &["episode"], &["episode", "create"], &["episode", "status"], &["episode", "export"],
            &["episode", "assess"], &["episode", "run"],
            &["memory"], &["memory", "add"], &["memory", "edit"], &["memory", "delete"],
            &["memory", "approve"], &["memory", "reject"], &["memory", "state"],
            &["memory", "export"], &["memory", "list"], &["memory", "pending"],
            &["paper"], &["paper", "create"], &["paper", "list"], &["paper", "status"],
            &["paper", "step"], &["paper", "run"], &["paper", "export"],
            &["plan"], &["review"], &["runs"], &["runs", "list"], &["runs", "show"],
        ];
        for path in paths {{
            let text = help_for(path).unwrap_or_else(|| panic!("missing {{path:?}}"));
            assert!(text.starts_with("usage: qagent"), "{{path:?}}");
            assert!(!text.ends_with('\\n'), "{{path:?}} trailing newline");
        }}
        assert_eq!(help_for(&["paper", "nope"]), None);
        assert_eq!(help_for(&["unknown"]), None);
    }}
}}
"""
    OUT.write_text(source, encoding="utf-8", newline="\n")
    print(f"wrote {OUT} ({len(PATHS)} screens, {len(source.encode('utf-8'))} bytes)")


if __name__ == "__main__":
    main()
