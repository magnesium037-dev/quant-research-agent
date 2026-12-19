# Handoff

日期：2026-12-20 00:40（Asia/Taipei）

- 目标：Rust 重构 qagent 的 CLI 与桌面端，并把 InfoHub/rss、etflab 一并纳入；用户确认直接 Rust 移植（差分测试）可作为 rust-anything bridge 不适用单元的实现路径。
- GitHub 同步：默认分支 `feat/research-agent-mvp` 已推送 `77100c4`；Rust 工作分支 `feat/rust-port` 已推送初始工作，后续提交在本地/远端继续。
- 规划文档：`rust/DECISIONS.md`（7 个 ADR）、`rust/GLOSSARY.md`、`rust/MAP.md`。
- 依赖调研：`rust/research/{openai,market-data,backtest,textual,documents-http,runtime-crates}.md`。
- 整应用录制：`rust/app-cases/` 有 7 个离线 CLI 用例，原 Python 7/7 通过；`rust/app` 是生成的 clap front door，当前 7/7 通过、fallback 100%。
  录制入口 `python scripts/record_original.py`（脚本在 `scripts/`，记录配置在 `rust/app-cases/rust-anything.json`）。录制时 `QAGENT_HOME` 使用 `rust/qa-seed` 的种子 DB（`rust/app-cases/files/` 有快照），不要忘记 `--fresh rust/qa-seed`；当前配置里 QAGENT_HOME 是相对路径。
- 单位状态：详见 `MAP.md` 的“已完成/阻塞摘要”。`trajectory` gate 通过待复审/wire；`store` 是直接 Rust 移植；`strategy` 仅 JSON 域；`expert`/`planning` gate 阻断；etflab-core 唯一 size 阻断待用户具体上限。
- 工具环境坑：`rust-anything.ps1` 吞掉 `--`，`record --from-tests` 要用 `C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe` 直接调用；Python hook 缺 `import dataclasses`（pandas/类录制受影响）；本机 cargo 偶挂起，把 `F:\环境\rust\cargo\bin` 置于 PATH 最前并清代理；bridge 要用 `--allocator rusty_alloc` 避开 mimalloc C 路径问题。
- 下一轮优先：
  1. 在 `rust/app` 用 `rust/store` 的库实现已验证的 `runs list`/`memory list`/`paper list` 等命令，跑 `app replay` 看 fallback 下降（不要为主命令写 `main.rs` 旁路，按 front door 原结构接线）。
  2. 对 `trajectory` 做独立复审后按流程 wire；不要对 `planning` 写 size/literal 例外（用户未批准）。
  3. 直接 Rust 移植 qagent 的 typed 数据模型（日历/行情/Series/DataFrame 对应结构）、研究循环与 CLI。
  4. InfoHub/rss 的 Rust 后端与桌面兼容 API 尚未开始；etflab 只有 core 桥接候选。
