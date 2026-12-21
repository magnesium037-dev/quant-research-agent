# Handoff

日期：2026-12-21 22:20（Asia/Taipei）

- 目标：Rust 重构 qagent 的 CLI 与桌面端，并把 InfoHub/rss、etflab 一并纳入；用户确认直接 Rust 移植（差分测试）可作为 rust-anything bridge 不适用单元的实现路径。
- GitHub 同步：默认分支 `feat/research-agent-mvp` 已推送 `77100c4`；Rust 工作分支 `feat/rust-port` 已推送初始工作，后续提交在本地/远端继续。
- 规划文档：`rust/DECISIONS.md`（7 个 ADR）、`rust/GLOSSARY.md`、`rust/MAP.md`。
- 依赖调研：`rust/research/{openai,market-data,backtest,textual,documents-http,runtime-crates}.md`。
- 整应用录制：`rust/app-cases/` 有 61 个离线 CLI 用例（原 53 + 8 个 paper-create/runs/memory 种子成功路径），原 Python 与 Rust 均 61/61 通过、**fallback 0.0%（0/61）**；cargo test 53 passed、clippy/fmt 干净。`runs`、`memory` 全部子命令、`allocation`/`plan`/`review`、`backtest`、`paper list/status/export/create/step`、`episode status/export/assess`、`ask`、`chat --plain`、`doctor` 已由 Rust 处理；TUI、`doctor --online`、`episode create/run`、`paper run` 等仍回退。
  录制入口 `python scripts/record_original.py`（配置在 `rust/app-cases/rust-anything.json`）。旧 case 用 `QAGENT_HOME=rust/qa-seed`（种子 DB 在 `rust/app-cases/files/`）；新 fixture-backed case 用 `QAGENT_HOME=../qhome`（在 cwd 外，因此不比较 SQLite 二进制），配合 `scripts/app_db_reset.py`（按 `.in/app-fixture.json` 种入/清空）、`scripts/app_db_dump.py`（逻辑表行写入 `.effects`）和 `normalizers` 归一化临时 run 目录；不要直接对真实目录跑 `app record`（会清空旧 case），用 staging 备份/合并。
- 单位状态：详见 `MAP.md` 的“已完成/阻塞摘要”与“更新”节。`store`、`strategy`、`planning`、`data`、`paper_data`、`memory`、`materials`、`backtest`、`paper`、`llm`、`agent`、`episode` 已有直接 Rust 端口与差分；app 的 `runs/memory/allocation/plan/review/backtest/paper/episode/ask/chat --plain/doctor` 已接入。`qagent-llm` 545/545（72 tests）、`qagent-episode` 397/397（13 tests）、`qagent-agent` 159/159（38 tests）、`qagent-paper` 332/332；`trajectory` gate passed（338/338）仍未 wire；`expert` gate 阻断；etflab `rust/etflab`（release，20 tests）已有 SQLite/CLI/model_chooser 回环 HTTP，HTTPS 传输未实现。
- 工具环境坑：`rust-anything.ps1` 吞掉 `--`，`record --from-tests` 要用 `C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe` 直接调用；Python hook 缺 `import dataclasses`（pandas/类录制受影响）；本机 cargo 偶挂起，把 `F:\环境\rust\cargo\bin` 置于 PATH 最前并清代理；bridge 要用 `--allocator rusty_alloc` 避开 mimalloc C 路径问题。
- 下一轮优先：
  1. 重新派 agent 完成 `run_research + EpisodeBridge + ScriptedModelClient` 假模型端到端（两次 503 中断，尚无代码），并处理 episode G8/G9；之后评估把 `episode create/run` 接入 app。
  2. 处理 `qagent-data/REVIEW-2.md` 新发现（research 空对象页、pandas double_precision 舍入、公告/新闻类型、Sina 日历 malformed、D15）；给 LLM 补 `%2e%2e`/反斜杠 raw HTTP 路径或记录为用户接受的边界。
  3. InfoHub：接真实 refresh/process handler（feed 抓取、正文抽取、AI 摘要）与后台调度循环/优雅停机；跑原 172 项后端测试全量回归；迁移/实例锁/备份/launcher/桌面 E2E。
  4. etflab：实现 HTTPS 传输（选 rustls/ureq/native-tls）并补 transport golden；补 CLI 剩余错误文本/冲突场景；`etflab-core` size 仍未获具体上限，不写 [[size]]。
  5. 不要接受 known-diffs/literals/size 例外；`expert` bridge gate、`trajectory` wire 仍待用户/复审决定。
