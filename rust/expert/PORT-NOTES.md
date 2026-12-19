# expert unit port notes (2026-12-19)

State: behavior matches the recording; `gate` still fails `runtime` and `size`.

## Recording

- `record rust\expert --messages --count 40 --from-tests --pin-clock -- <repo>\.venv\Scripts\python.exe -m pytest tests/test_expert.py tests/test_expert_agent.py tests/test_expert_paper_e2e.py -q`
  (cwd = repo root, `PYTHONPATH=<repo>\src`; PowerShell drops an unquoted `--`, so quote it as `'--'`).
- Captured 164 test calls (163 `get_historical_cases`, 1 `get_trading_framework`); 267 cases total,
  104 threw (98 limit/query, 5 as_of, 1 before); coverage 156/190 lines (82%).
- `--pin-clock` was required: `get_historical_cases` defaults `as_of` to `datetime.now(timezone.utc)`;
  two recorded cases (generated args with `before=""`, and the test `test_oversized_library_rejected_before_json_parse`)
  recorded that instant. Without pinning they cannot match on replay. Pinned at 1700000000000 ms; the
  port reads `pinned::now_ms()` while `RUST_ANYTHING_NOW_MS` is set and `SystemTime` in production.
- Test-sourced expected values come from replaying the captured args against the *unpatched* module:
  tests patch `expert.CASES_PATH` to temp fixtures, but `--from-tests` only captures args and the
  record driver re-runs them with the real `src/qagent/knowledge/*.json`. So all 163 test-sourced
  `get_historical_cases` cases expect data from the real library, not the test fixtures.

## Signature

- `get_historical_cases(query: Option<String>, as_of: Option<String>, limit: Option<Value>, before: Option<String>)`
  (`rust-anything refresh` regenerated `lib.rs` etc.):
  - `limit` must see the raw Python value: PyO3 `i64` accepts `True`/`False`, but the original's
    `type(limit) is int` rejects booleans; `Value` separates Bool/float/None from int. The generated
    default is `None`; the port treats `None` as the original default 3 (an explicit `limit=None`
    would therefore be accepted instead of raising — not in the recording or held-out domain).
  - `query`/`as_of`/`before` as `Option<String>`: PyO3 passes `Some("")` for the omitted default and
    `None` for an explicit `None`; `query=None` then raises the original's combined query/limit
    `ValueError`, and `as_of`/`before` None are falsy exactly as in Python.

## Data files (state outside arguments)

`get_trading_framework` reads `expert_protocol.json` (max 32,000 bytes) and `get_historical_cases`
reads `historical_cases.json` (max 2,000,000 bytes), both resolved by the original as
`Path(__file__).with_name("knowledge")`; tests patch the module globals `PROTOCOL_PATH`/`CASES_PATH`.
The bridge did not keep either function, so the path state is not in any argument and cannot be
reproduced through the bindings.

- Current port embeds copies in `rust/expert/data/` via `include_str!` (paths inside the crate, so
  `diff` accepts it). `diff` = 267/267; held-out = 50 fresh + 50 perturbed pass.
- `gate` rejects this under `runtime`:
  - `CARGO_MANIFEST_DIR` lookup -> "looks up where the crate or its repository lives";
  - `include_str!` of files holding recorded values -> "holds 34/120 recorded values";
  - `include_str!` outside the crate -> diff refuses ("Rust include outside the crate");
  - at `diff` time the Rust driver runs with cwd `%TEMP%\rust-anything-app-unit-*`, so a runtime
    relative path to the repo does not work either.
- `gate` `size`: 803 code lines vs 197 Python lines (4.1x; budget is 3x + 50 = 641). A jiff/regex/url
  rewrite could fit the line budget, but does not address `runtime`.

## Options for the unit

1. Keep both exports in the original (`bridge --keep ...` with the module-global data paths as the
   reason); the app falls back to Python for `expert`. This is the state-outside-arguments case.
2. Change the unit contract so the knowledge library / paths are explicit arguments (or an injected
   data store), re-record, and port without reading the original tree. Requires user approval since
   it changes the original signature/callers.
3. Keep a Rust port that loads knowledge assets from a product-owned asset location (e.g. bundled
   OR `QAGENT_KNOWLEDGE_DIR`), with a documented asset-copy step at lift and a gate decision for the
   runtime check. Currently no gate-sanctioned way to embed the 50-case library: its values are the
   recorded outputs, so gate classes them as recorded values.
4. A `[[size]]` user decision is also needed unless the port is rewritten with jiff/regex/url to fit
   <= 641 code lines.

Unreached original error paths (coverage): the fixture-validation raises (bad JSON/schema, bad
source/case/evidence rows, partial evidence, output cap) cannot be reached through arguments with a
fixed real library; test patches that would reach them are not replayed by `--from-tests`.
