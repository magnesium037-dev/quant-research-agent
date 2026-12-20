# Handoff

日期：2026-12-20 21:45（Asia/Taipei）

- 目标：Rust 重构 qagent 的 CLI 与桌面端，并把 InfoHub/rss、etflab 一并纳入；用户确认直接 Rust 移植（差分测试）可作为 rust-anything bridge 不适用单元的实现路径。
- GitHub 同步：默认分支 `feat/research-agent-mvp` 已推送 `77100c4`；Rust 工作分支 `feat/rust-port` 已推送初始工作，后续提交在本地/远端继续。
- 规划文档：`rust/DECISIONS.md`（7 个 ADR）、`rust/GLOSSARY.md`、`rust/MAP.md`。
- 依赖调研：`rust/research/{openai,market-data,backtest,textual,documents-http,runtime-crates}.md`。
- 整应用录制：`rust/app-cases/` 有 11 个离线 CLI 用例（原 7 + 4 memory），原 Python 11/11 通过；重建后 `rust/app` 11/11 通过、**fallback 0.0%（0/11）**。`runs`、`memory add/edit/delete/approve/reject/export/list/pending/state`、`allocation`/`plan`/`review`、`backtest`、`paper list/status/export/create/step`、`episode status/export/assess`、`ask`、`chat --plain`、`doctor` 已由 Rust 处理；TUI、`doctor --online`、`episode create/run`、`paper run` 等仍回退。
  录制入口 `python scripts/record_original.py`（脚本在 `scripts/`，记录配置在 `rust/app-cases/rust-anything.json`）。录制时 `QAGENT_HOME` 使用 `rust/qa-seed` 的种子 DB（`rust/app-cases/files/` 有快照），不要忘记 `--fresh rust/qa-seed`；当前配置里 QAGENT_HOME 是相对路径。
- 单位状态：详见 `MAP.md` 的“已完成/阻塞摘要”与“更新”节。`store`、`strategy`、`planning`、`data`、`paper_data`、`memory`、`materials`、`backtest`、`paper`、`llm`、`agent`、`episode` 已有直接 Rust 端口与差分；app 的 `runs/memory/allocation/plan/review/backtest/paper/episode/ask/chat --plain/doctor` 已接入。`qagent-paper` R1–R9 与 `qagent-agent` F1–F11 已修，但 paper/episode 成功路径、真实回测、`qagent-episode` REVIEW 与 `qagent-llm` REVIEW 待处理；`trajectory` 仍未 wire；`expert` gate 阻断；etflab-core 仅 size 阻断。
- 工具环境坑：`rust-anything.ps1` 吞掉 `--`，`record --from-tests` 要用 `C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe` 直接调用；Python hook 缺 `import dataclasses`（pandas/类录制受影响）；本机 cargo 偶挂起，把 `F:\环境\rust\cargo\bin` 置于 PATH 最前并清代理；bridge 要用 `--allocator rusty_alloc` 避开 mimalloc C 路径问题。
- 下一轮优先：
  1. 修 `qagent-episode/REVIEW.md` 的 F1–F10 与 `qagent-llm/REVIEW.md` 的 P1（CA/重定向/畸形 JSON/UTF-16/tool_calls/SSE/URL），修后复审；为 paper create/run 与 episode run 补成功路径差分和真实离线 app cases。
  2. 扩充 `rust/app-cases` 覆盖 ask/chat/doctor/backtest/paper/episode 的更多确定离线形态；目前 0/11 fallback 只覆盖 11 个离线用例。
  3. InfoHub：做写路由/状态/任务队列/DB 迁移/launcher 与桌面 E2E；原 172 项后端测试全量回归。
  4. etflab：size 仍未获具体上限；不写 [[size]]。`trajectory` 修 TRAJ REVIEW-2；`expert` 等 bridge-blocked 的 gate 问题由用户决定。
  4. 不要对 bridge 卡住的单元接受 known-diffs/literals/size 例外；用户已批准直接 Rust 移植+差分路线。
