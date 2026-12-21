# Handoff

日期：2026-12-22 01:35（Asia/Taipei）

- 目标：Rust 重构 qagent 的 CLI 与桌面端，并把 InfoHub/rss、etflab 一并纳入；用户确认直接 Rust 移植（差分测试）可作为 rust-anything bridge 不适用单元的实现路径。
- GitHub 同步：默认分支 `feat/research-agent-mvp` 已推送 `77100c4`；Rust 工作分支 `feat/rust-port` 已推送初始工作，后续提交在本地/远端继续。
- 规划文档：`rust/DECISIONS.md`（7 个 ADR）、`rust/GLOSSARY.md`、`rust/MAP.md`。
- 依赖调研：`rust/research/{openai,market-data,backtest,textual,documents-http,runtime-crates}.md`。
- 整应用录制：`rust/app-cases/` 有 **62** 个离线 CLI 用例（原 61 + `episode-create-fixture`），Rust 62/62、**fallback 0.0%（0/62）**；cargo test 53 passed、clippy/fmt 干净。`episode create` 已接入并在 fixture 下通过 app case；`episode run` 已接入代码但 app case 因 effects 的 `memory_exports` 路径 normalizer 不匹配暂时移除，且 REVIEW-3 的 N1 未修，因此 create/run 不能宣称完成。`runs`、`memory` 全部子命令、`allocation`/`plan`/`review`、`backtest`、`paper list/status/export/create/step`、`episode status/export/assess`、`ask`、`chat --plain`、`doctor` 已由 Rust 处理；TUI、`doctor --online`、`paper run` 等仍回退。
  录制入口 `python scripts/record_original.py`（配置在 `rust/app-cases/rust-anything.json`）。旧 case 用 `QAGENT_HOME=rust/qa-seed`（种子 DB 在 `rust/app-cases/files/`）；新 fixture-backed case 用 `QAGENT_HOME=../qhome`（在 cwd 外，因此不比较 SQLite 二进制），配合 `scripts/app_db_reset.py`（按 `.in/app-fixture.json` 种入/清空）、`scripts/app_db_dump.py`（逻辑表行写入 `.effects`）和 `normalizers` 归一化临时 run 目录；不要直接对真实目录跑 `app record`（会清空旧 case），用 staging 备份/合并。
- 单位状态：详见 `MAP.md` 的“已完成/阻塞摘要”与“更新”节。`store`、`strategy`、`planning`、`data`、`paper_data`、`memory`、`materials`、`backtest`、`paper`、`llm`、`agent`、`episode` 已有直接 Rust 端口与差分；app 的 `runs/memory/allocation/plan/review/backtest/paper/episode/ask/chat --plain/doctor` 已接入。`qagent-llm` 545/545（74 tests）、`qagent-episode` 401/401（13 tests + 1 ignored）、`qagent-agent` 159/159（38 tests）、`qagent-paper` 332/332、`qagent-data` 99/99（55 tests）；**agent+episode 真 e2e 已跑通（rust/qagent-integration，1 test）**；`trajectory` gate passed（338/338）仍未 wire；`expert` gate 阻断；etflab `rust/etflab`（release，21 tests）SQLite+CLI+HTTPS+系统证书库+chunked 已通，HTTPS 代理未实现；InfoHub 39 个测试函数通过、197/197 golden，AI 摘要/gzip/优雅停机已接，原 172 项回归/桌面/迁移未做。
- 工具环境坑：`rust-anything.ps1` 吞掉 `--`，`record --from-tests` 要用 `C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe` 直接调用；Python hook 缺 `import dataclasses`（pandas/类录制受影响）；本机 cargo 偶挂起，把 `F:\环境\rust\cargo\bin` 置于 PATH 最前并清代理；bridge 要用 `--allocator rusty_alloc` 避开 mimalloc C 路径问题。
- 下一轮优先：
  1. 修 `qagent-episode/REVIEW-3.md` 的 N1（render_run failures 回传）、N2/N3（时间戳误收），再恢复 `episode-run-fixture` app case 并修 effects 路径 normalizer；然后宣称 episode create/run 接线完成。
  2. 复审 `qagent-llm` 最新版（REVIEW-3 因 503 未产出）；完成 `qagent-data` sina malformed fuzz、DailyFrame int dtype 方案（跨 core 需评审）、D15 文档化/类型改造；`qagent-agent` G5 资产布局验证。
  3. InfoHub：原 172 项后端测试全量回归（适配到 Rust 或逐条对照）、FTS `index_content`、视频/ASR、keyring 宿主探测、迁移/实例锁/备份/launcher/桌面 E2E；真实 HTTPS 公网/付费模型 opt-in 验证。原 172 项全量/桌面/迁移等仍未做。
  4. etflab：HTTPS 代理/CONNECT/no_proxy/代理认证（若需要），旧 run engine 迁移决定，`etflab-core` size 仍未获具体上限，不写 [[size]]。
  5. 不要接受 known-diffs/literals/size 例外；`expert` bridge gate、`trajectory` wire 仍待用户/复审决定。
