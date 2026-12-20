# Handoff

日期：2026-12-20 18:45（Asia/Taipei）

- 目标：Rust 重构 qagent 的 CLI 与桌面端，并把 InfoHub/rss、etflab 一并纳入；用户确认直接 Rust 移植（差分测试）可作为 rust-anything bridge 不适用单元的实现路径。
- GitHub 同步：默认分支 `feat/research-agent-mvp` 已推送 `77100c4`；Rust 工作分支 `feat/rust-port` 已推送初始工作，后续提交在本地/远端继续。
- 规划文档：`rust/DECISIONS.md`（7 个 ADR）、`rust/GLOSSARY.md`、`rust/MAP.md`。
- 依赖调研：`rust/research/{openai,market-data,backtest,textual,documents-http,runtime-crates}.md`。
- 整应用录制：`rust/app-cases/` 有 7 个离线 CLI 用例，原 Python 7/7 通过；`rust/app` 当前 7/7 通过、fallback **14.3%（1/7）**，仅 `episode-status-missing` 仍回退。`runs list/show`、`memory list/pending/state`、`allocation`/`plan`/`review`、`backtest`、`paper list/status/export/create/step` 已由 Rust 处理。
  录制入口 `python scripts/record_original.py`（脚本在 `scripts/`，记录配置在 `rust/app-cases/rust-anything.json`）。录制时 `QAGENT_HOME` 使用 `rust/qa-seed` 的种子 DB（`rust/app-cases/files/` 有快照），不要忘记 `--fresh rust/qa-seed`；当前配置里 QAGENT_HOME 是相对路径。
- 单位状态：详见 `MAP.md` 的“已完成/阻塞摘要”与“更新”节。`store`、`strategy`、`planning`、`data`、`paper_data`、`memory`、`materials`、`backtest`、`paper`、`llm`、`agent`、`episode` 已有直接 Rust 端口与差分；app 的 `allocation`/`plan`/`review`/`backtest`/`paper` 已接入；`trajectory` gate 通过但复审未过，未 wire；`expert` gate 阻断；InfoHub `info-core`+`info-api` 有只读实现；etflab-core 仅 size 阻断。
- 工具环境坑：`rust-anything.ps1` 吞掉 `--`，`record --from-tests` 要用 `C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe` 直接调用；Python hook 缺 `import dataclasses`（pandas/类录制受影响）；本机 cargo 偶挂起，把 `F:\环境\rust\cargo\bin` 置于 PATH 最前并清代理；bridge 要用 `--allocator rusty_alloc` 避开 mimalloc C 路径问题。
- 下一轮优先：
  1. 先处理两份复审：`qagent-data/REVIEW.md` 的 P0（hfq 错误语义、AK null/列、公告字段、GBK、网络策略）和 `qagent-backtest/REVIEW.md` 的 F1–F8；修复前不要把 data/backtest 当生产默认。
  2. 接 `qagent-agent` 到 app（`ask`/`chat`/`doctor` 与工具循环），接 `qagent-episode` 到 app（episode 命令），补离线 app cases 并重跑 replay；之后对 agent/episode/paper 做独立复审。
  3. InfoHub：补 `settings`/`media` 只读写路由与 `daily` 扩 golden → 写路由/任务队列/DB 迁移/launcher 与桌面 E2E；原 172 项后端测试全量回归。
  4. etflab：size 仍未获具体上限；不写 [[size]]。可拆公共 py-* crate 压行，或等用户决定。
  4. 不要对 bridge 卡住的单元接受 known-diffs/literals/size 例外；用户已批准直接 Rust 移植+差分路线。
