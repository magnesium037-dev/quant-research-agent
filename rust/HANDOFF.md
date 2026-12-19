# Handoff

日期：2026-12-20 01:55（Asia/Taipei）

- 目标：Rust 重构 qagent 的 CLI 与桌面端，并把 InfoHub/rss、etflab 一并纳入；用户确认直接 Rust 移植（差分测试）可作为 rust-anything bridge 不适用单元的实现路径。
- GitHub 同步：默认分支 `feat/research-agent-mvp` 已推送 `77100c4`；Rust 工作分支 `feat/rust-port` 已推送初始工作，后续提交在本地/远端继续。
- 规划文档：`rust/DECISIONS.md`（7 个 ADR）、`rust/GLOSSARY.md`、`rust/MAP.md`。
- 依赖调研：`rust/research/{openai,market-data,backtest,textual,documents-http,runtime-crates}.md`。
- 整应用录制：`rust/app-cases/` 有 7 个离线 CLI 用例，原 Python 7/7 通过；`rust/app` 当前 7/7 通过、fallback 42.9%（3/7 仍回退：`paper-list-empty`、`paper-status-missing`、`episode-status-missing`）。`runs list/show`、`memory list/pending/state` 已由 Rust + `rust/store` 处理。
  录制入口 `python scripts/record_original.py`（脚本在 `scripts/`，记录配置在 `rust/app-cases/rust-anything.json`）。录制时 `QAGENT_HOME` 使用 `rust/qa-seed` 的种子 DB（`rust/app-cases/files/` 有快照），不要忘记 `--fresh rust/qa-seed`；当前配置里 QAGENT_HOME 是相对路径。
- 单位状态：详见 `MAP.md` 的“已完成/阻塞摘要”。`trajectory` gate 通过但复审发现 P0/P1 差异，未 wire；`store` 已接 app；`strategy` 直接端口 `rust/qagent-core` 完成（41 tests、223/223 diff）；`planning` 直接端口 `rust/qagent-planning` 完成（43 tests、137/137 diff）；`expert` gate 阻断；InfoHub `rust/info-core` 180/180 diff；etflab-core 复审发现 F1/F2/F3（日期切片 panic、手写 Decimal、浮点差异），size 仍待用户具体上限。
- 工具环境坑：`rust-anything.ps1` 吞掉 `--`，`record --from-tests` 要用 `C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe` 直接调用；Python hook 缺 `import dataclasses`（pandas/类录制受影响）；本机 cargo 偶挂起，把 `F:\环境\rust\cargo\bin` 置于 PATH 最前并清代理；bridge 要用 `--allocator rusty_alloc` 避开 mimalloc C 路径问题。
- 下一轮优先：
  1. 处理 `trajectory/REVIEW.md` 的 P0/P1（ISO 周日期、fill/number 类型、bytes/$dict、浮点 repr）后再 wire；不要修改录制变绿。
  2. 在 `rust/qagent-core` / `rust/qagent-planning` 基础上接 data.py 的 typed 行情、paper/episode、agent 与 CLI；先完成一个真实命令的端到端 Rust 路径，再扩展。
  3. InfoHub：继续 `intelligence`/`curation` 并在 `rss/rust/info-api` 搭 axum v1 路由；etflab：先修 REVIEW 的 F1/F2/F3，size 上限待用户具体值。
  4. 不要对 bridge 卡住的单元接受 known-diffs/literals/size 例外；用户已批准直接 Rust 移植+差分路线。
