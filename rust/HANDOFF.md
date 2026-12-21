# Handoff

日期：2026-12-21 19:25（Asia/Taipei）

- 目标：Rust 重构 qagent 的 CLI 与桌面端，并把 InfoHub/rss、etflab 一并纳入；用户确认直接 Rust 移植（差分测试）可作为 rust-anything bridge 不适用单元的实现路径。
- GitHub 同步：默认分支 `feat/research-agent-mvp` 已推送 `77100c4`；Rust 工作分支 `feat/rust-port` 已推送初始工作，后续提交在本地/远端继续。
- 规划文档：`rust/DECISIONS.md`（7 个 ADR）、`rust/GLOSSARY.md`、`rust/MAP.md`。
- 依赖调研：`rust/research/{openai,market-data,backtest,textual,documents-http,runtime-crates}.md`。
- 整应用录制：`rust/app-cases/` 有 33 个离线 CLI 用例（原 11 + 22 新），原 Python 与 Rust 均 33/33 通过、**fallback 0.0%（0/33）**；cargo test 53 passed。`runs`、`memory` 全部子命令、`allocation`/`plan`/`review`、`backtest`、`paper list/status/export/create/step`、`episode status/export/assess`、`ask`、`chat --plain`、`doctor` 已由 Rust 处理；TUI、`doctor --online`、`episode create/run`、`paper run` 等仍回退。
  录制入口 `python scripts/record_original.py`（脚本在 `scripts/`，记录配置在 `rust/app-cases/rust-anything.json`）。录制时 `QAGENT_HOME` 使用 `rust/qa-seed` 的种子 DB（`rust/app-cases/files/` 有快照），不要忘记 `--fresh rust/qa-seed`；当前配置里 QAGENT_HOME 是相对路径。
- 单位状态：详见 `MAP.md` 的“已完成/阻塞摘要”与“更新”节。`store`、`strategy`、`planning`、`data`、`paper_data`、`memory`、`materials`、`backtest`、`paper`、`llm`、`agent`、`episode` 已有直接 Rust 端口与差分；app 的 `runs/memory/allocation/plan/review/backtest/paper/episode/ask/chat --plain/doctor` 已接入。`qagent-llm` 差分 368/368，`qagent-episode` 306/306，`qagent-agent` 76/76，`qagent-paper` 332/332；`trajectory` gate passed（338/338）但仍未 wire；`expert` gate 阻断；etflab-core 仅 size 阻断。
- 工具环境坑：`rust-anything.ps1` 吞掉 `--`，`record --from-tests` 要用 `C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe` 直接调用；Python hook 缺 `import dataclasses`（pandas/类录制受影响）；本机 cargo 偶挂起，把 `F:\环境\rust\cargo\bin` 置于 PATH 最前并清代理；bridge 要用 `--allocator rusty_alloc` 避开 mimalloc C 路径问题。
- 下一轮优先：
  1. 重跑 `qagent-agent/REVIEW-2.md` 探针，确认 G1/G6 是否被新 llm 修复；再处理 G3/G4/G5 残余（畸形计划字段、缺失 alternatives、资产路径、client.close、on_progress）。对 `qagent-episode` 修复后的版本再做独立复审，并考虑接 `episode create/run`。
  2. 继续扩充 `rust/app-cases` 覆盖 backtest/paper/episode 的成功路径（目前都是失败/空库用例）；为 paper create/run 与 episode run 补成功路径差分。
  3. InfoHub：做写路由/状态/任务队列/DB 迁移/launcher 与桌面 E2E；原 172 项后端测试全量回归。
  4. etflab：size 仍未获具体上限；不写 [[size]]。`trajectory` 可做最终独立复审后考虑 wire；`expert` 等 bridge-blocked 的 gate 问题由用户决定。
  5. 不要对 bridge 卡住的单元接受 known-diffs/literals/size 例外；用户已批准直接 Rust 移植+差分路线。
