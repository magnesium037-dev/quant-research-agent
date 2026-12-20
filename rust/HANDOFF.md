# Handoff

日期：2026-12-20 17:10（Asia/Taipei）

- 目标：Rust 重构 qagent 的 CLI 与桌面端，并把 InfoHub/rss、etflab 一并纳入；用户确认直接 Rust 移植（差分测试）可作为 rust-anything bridge 不适用单元的实现路径。
- GitHub 同步：默认分支 `feat/research-agent-mvp` 已推送 `77100c4`；Rust 工作分支 `feat/rust-port` 已推送初始工作，后续提交在本地/远端继续。
- 规划文档：`rust/DECISIONS.md`（7 个 ADR）、`rust/GLOSSARY.md`、`rust/MAP.md`。
- 依赖调研：`rust/research/{openai,market-data,backtest,textual,documents-http,runtime-crates}.md`。
- 整应用录制：`rust/app-cases/` 有 7 个离线 CLI 用例，原 Python 7/7 通过；`rust/app` 当前 7/7 通过、fallback 42.9%（3/7 仍回退：`paper-list-empty`、`paper-status-missing`、`episode-status-missing`）。`runs list/show`、`memory list/pending/state` 已由 Rust + `rust/store` 处理。
  录制入口 `python scripts/record_original.py`（脚本在 `scripts/`，记录配置在 `rust/app-cases/rust-anything.json`）。录制时 `QAGENT_HOME` 使用 `rust/qa-seed` 的种子 DB（`rust/app-cases/files/` 有快照），不要忘记 `--fresh rust/qa-seed`；当前配置里 QAGENT_HOME 是相对路径。
- 单位状态：详见 `MAP.md` 的“已完成/阻塞摘要”与两次“更新”节。`trajectory` 修复后单位 gate 通过但第二次复审仍发现残余 ISO/refresh/非 JSON 类型问题，未 wire；`store` 已接 app；`strategy`、`planning`、`data`、`paper_data`、`memory`、`materials`、`backtest`、`paper`、`llm` 已有直接 Rust 端口与差分；app 的 `allocation`/`plan`/`review` 已接入；`expert` gate 阻断；InfoHub `info-core` + `info-api` 有只读实现；etflab-core 1012/1012 diff，仅 size 阻断。
- 工具环境坑：`rust-anything.ps1` 吞掉 `--`，`record --from-tests` 要用 `C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe` 直接调用；Python hook 缺 `import dataclasses`（pandas/类录制受影响）；本机 cargo 偶挂起，把 `F:\环境\rust\cargo\bin` 置于 PATH 最前并清代理；bridge 要用 `--allocator rusty_alloc` 避开 mimalloc C 路径问题。
- 下一轮优先：
  1. 处理 `trajectory/REVIEW-2.md`：残余 ISO 形态、refresh 覆盖手工修复、非 JSON 类型与深嵌套；或经用户批准标 JSON-only partial。
  2. 接 `qagent-backtest`/`qagent-paper`/`qagent-llm` 到 app：补齐 `backtest`/`paper` CLI、ExperimentStore 适配、agent 工具循环；先补真实 app cases（离线 fixture）再扩。
  3. InfoHub：继续 `info-api` 只读写路由（daily/related/settings）→ 写路由/任务队列/DB 迁移/launcher 与桌面 E2E；原 172 项后端测试仍需跑。
  4. etflab：size 仍未获具体上限；不写 [[size]]。可拆公共 py-* crate 压行，或等用户决定。
  4. 不要对 bridge 卡住的单元接受 known-diffs/literals/size 例外；用户已批准直接 Rust 移植+差分路线。
