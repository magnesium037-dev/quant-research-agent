# `rust/qa-app-fixtures` — shared synthetic app fixtures

Offline fixture documents for `QAGENT_APP_FIXTURE` (schema `qagent/app-plan-fixture@1`,
documented in `rust/app/PORT-NOTES.md` and parsed by `rust/app/src/units/fixture.rs`).

`app/` holds self-contained (shallow `extends` already merged) copies of the synthetic market
fixtures under `rust/app/tests/fixtures/`:

| File | Original fixture | Drives |
|---|---|---|
| `app/backtest-default.json` | `backtest-commands/backtest-default.json` | `backtest` default lookback/top-k/weekly |
| `app/backtest-lookback20.json` | `backtest-commands/backtest-lookback20-top1-daily.json` | `backtest --lookback 20 --top-k 1 --rebalance daily` |
| `app/alloc-rebalance.json` | `plan-commands/alloc-rebalance.json` | `allocation` rebalance day |
| `app/plan-rebalance.json` | `plan-commands/plan-rebalance.json` | `plan` with cash and positions |
| `app/plan-wait.json` | `plan-commands/plan-wait.json` | `plan` waiting day |
| `app/review-ok.json` | `plan-commands/review-ok.json` | `review` success (needs a seeded `research.db`; see `rust/app/tests/fixtures/plan-commands/review.db`) |
| `app/paper-create-default.json` | `paper-commands/create-default.json` | `paper create` default |

## Python recording harness

`scripts/record_original.py` installs the same fixture seams as
`rust/app/tests/make_*_fixtures.py` only when `QAGENT_APP_FIXTURE` is set; with the variable
unset it runs the plain original CLI unchanged. It reads the fixture JSON from
`QAGENT_APP_FIXTURE` (relative to the process cwd or absolute; sibling `extends` resolved) and
injects synthetic data, clocks and ids — it does not patch CLI output or business results:

- `qagent.data._call` — synthetic `tool_trade_date_hist_sina` / `fund_etf_hist_em` DataFrames
  (and provider errors); consumed by `planning`, `backtest`, `paper`, `episode` and the data
  tools of `qagent`; matches Rust `qagent-data` (`FixtureAkSource` / `DataClient`).
- `qagent.data.urlopen` — synthetic Tencent GBK quote body / transport error; matches Rust
  `FixtureTransport`.
- `qagent.data._now`, `qagent.planning._now` — fixture market instant; matches Rust
  `FixedClock` / `fixture::market_time`.
- `qagent.backtest.datetime`, `qagent.paper.datetime` — fixed `now()` for market date checks
  and `paper._today()`; matches Rust `FixedDateTime` in the golden generators.
- `qagent.paper.uuid` (`uuid4().hex`) — fixture `paper_session_id`.
- `qagent.store.uuid4`, `qagent.store._now` — fixture `store.run_ids` and
  `store.clock_base` / `clock_step_seconds`; matches Rust `Store::with_hooks`.
- `qagent.agent.client_from_env` — offline `FakeClient` over `model_responses`; matches Rust
  `ScriptedModelClient`.

## App-case limitation (verified 2026-12-21)

`backtest`, `allocation`, `plan`, `review` and `paper create` insert/update `QAGENT_HOME/research.db`
before/by the time they print their result. A manual Python-vs-Rust probe showed equal stdout,
stderr, exit code, report bytes and database rows, but the SQLite file bytes differ:
Python uses the system `sqlite3` while `rust/store` uses bundled `rusqlite` (e.g. 90,112-byte
`research.db` after `allocation`, same rows/digests, different SHA-256). `rust-anything app
replay` compares changed files byte-for-byte, so a staged `allocation` fixture recording
replays as `0/1` with `file rust\qa-seed\research.db (binary)` even though stdout matches.

These commands therefore stay out of `rust/app-cases` until DB-file comparison is handled;
the fixture documents above remain available for recording and for future cases. Committed
success-path app cases currently cover state-file commands that do not rewrite SQLite:
`episode status|export|assess` and `paper list|status|export|step`.
