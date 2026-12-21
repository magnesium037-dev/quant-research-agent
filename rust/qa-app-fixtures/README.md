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

## Fixture-backed app cases (`QAGENT_HOME=../qhome`)

Python and Rust write different SQLite bytes for the same logical rows (system `sqlite3` vs
bundled `rusqlite`), and `app replay` compares changed files byte-for-byte. The fixture-backed
app cases therefore keep the per-case home outside the case folder and compare the database
logically plus the command output:

- `QAGENT_HOME=../qhome` — `rust-anything` gives each case its own temporary run directory, so
  `../qhome` is a fresh, independent home per case/run and nothing under it is a changed file
  under the case folder.
- `--db-reset 'python scripts/app_db_reset.py'` — clears `../qhome` before every case; for
  review fixtures (first `store.run_ids` entry starts with `run-review`) it seeds
  `../qhome/research.db` from `review-home/research.db`.
- `--db-dump 'python scripts/app_db_dump.py'` — prints every table/row of `../qhome/research.db`
  (sorted, JSON rows) as the recorded effect; for existing cases without `app-fixture.json`
  it dumps the unchanged `rust/qa-seed` database, and cases without `.effects` ignore it.
- `--normalize 'apprun=(?:[A-Za-z]:)?[\\/][^\\s"]*?rust-anything-app-run-[^\\/\\s"]+'` —
  masks the per-run temp directory prefix in printed `运行: ... | <path>` lines, leaving the
  `../qhome` suffix, run id and status compared.

Seeded homes live beside the fixture documents (each is a tracked copy of the matching test
fixture; `.gitignore` un-ignores only these paths):

- `review-home/research.db` — archived plan DB from
  `rust/app/tests/fixtures/plan-commands/review.db`, seeded for fixtures whose first
  `store.run_ids` entry starts with `run-review` (`review`, `runs` seeded cases may use any
  fixture that triggers the wanted seed).
- `memory-home/research.db` — seeded runs/memories DB from
  `rust/app/tests/fixtures/memory-commands/research.db`, seeded for fixtures whose first
  `store.run_ids` entry starts with `run-mem` (`app/memory-seed.json`).

Compared for the fixture cases: exit code, stdout, stderr, and the full logical SQLite
rows (`runs`, `snapshots`, `events`, `experiments`, ...). Raw `research.db` bytes and files
under `../qhome` (for example `reports/<run>.md` bytes, already printed to stdout) are not
file-compared. Existing 49 cases are unaffected: `app_db_reset.py` is a no-op without
`app-fixture.json`, and their recorded outputs have no `.effects`. (`memory delete`'s DB
row removal is checked through the same logical dump.)
