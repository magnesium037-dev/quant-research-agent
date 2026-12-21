# Handoff

日期：2026-12-22 02:45（Asia/Taipei）

- 目标：Rust 重构 qagent 的 CLI 与桌面端，并把 InfoHub/rss、etflab 一并纳入；用户确认直接 Rust 移植（差分测试）可作为 rust-anything bridge 不适用单元的实现路径。
- GitHub 同步：默认分支 `feat/research-agent-mvp` 已推送 `77100c4`；Rust 工作分支 `feat/rust-port` 已推送初始工作，后续提交在本地/远端继续。
- 规划文档：`rust/DECISIONS.md`（7 个 ADR）、`rust/GLOSSARY.md`、`rust/MAP.md`。
- 依赖调研：`rust/research/{openai,market-data,backtest,textual,documents-http,runtime-crates}.md`。
- 整应用录制：`rust/app-cases/` 有 **66** 个离线 CLI 用例（新增 3 个负向/边界：`episode-run-review-text-only`、`episode-run-zero-decision-text-only`、`episode-create-invalid-cash`），Rust 与 Python 均 **66/66、fallback 0.0%（0/66）**；cargo test 53 passed、clippy/fmt 干净。episode create/run 的 happy 与负向路径均已通过 app case；`--stream`、`--continue-after-partial`、成功提交 review、模型错误、生产真实数据/模型/安装态资源仍无 app case 或未验证。`runs`、`memory` 全部子命令、`allocation`/`plan`/`review`、`backtest`、`paper list/status/export/create/step`、`episode create/status/export/assess/run`、`ask`、`chat --plain`、`doctor` 已由 Rust 处理；TUI、`doctor --online`、`paper run`（app 仍回退）等未接。
  录制入口 `python scripts/record_original.py`（配置在 `rust/app-cases/rust-anything.json`）。旧 case 用 `QAGENT_HOME=rust/qa-seed`（种子 DB 在 `rust/app-cases/files/`）；新 fixture-backed case 用 `QAGENT_HOME=../qhome`（在 cwd 外，因此不比较 SQLite 二进制），配合 `scripts/app_db_reset.py`（按 `.in/app-fixture.json` 种入/清空）、`scripts/app_db_dump.py`（逻辑表行写入 `.effects`）和 `normalizers` 归一化临时 run 目录；不要直接对真实目录跑 `app record`（会清空旧 case），用 staging 备份/合并。
- 单位状态：详见 `MAP.md` 的“已完成/阻塞摘要”与“更新”节。`store`、`strategy`、`planning`、`data`、`paper_data`、`memory`、`materials`、`backtest`、`paper`、`llm`、`agent`、`episode` 已有直接 Rust 端口与差分；app 的 `runs/memory/allocation/plan/review/backtest/paper/episode/ask/chat --plain/doctor` 已接入，app 的 episode create/run 在 fixture 下通过 replay。`qagent-llm` 545/545（74 tests，REVIEW-3 有 3 项 P1 待修）、`qagent-episode` 445/445（13 tests + 1 ignored）、`qagent-agent` 159/159（38 tests）、`qagent-paper` 332/332（F1–F5 修复，46 tests）、`qagent-data` 108/108（55 tests）；agent+episode e2e 有 happy+负向 2 tests；`trajectory` gate passed（338/338）仍未 wire；`expert` gate 阻断；etflab `rust/etflab`（release，21 tests、45 CLI 场景）SQLite+CLI+HTTPS+系统证书库+chunked 已通，HTTPS 代理未实现；InfoHub 46 个测试函数通过、197/197 golden，实例锁/迁移/备份/恢复已接，原 172 项回归/桌面未做。
- 工具环境坑：`rust-anything.ps1` 吞掉 `--`，`record --from-tests` 要用 `C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe` 直接调用；Python hook 缺 `import dataclasses`（pandas/类录制受影响）；本机 cargo 偶挂起，把 `F:\环境\rust\cargo\bin` 置于 PATH 最前并清代理；bridge 要用 `--allocator rusty_alloc` 避开 mimalloc C 路径问题。
- 下一轮优先：
  1. 修 `qagent-llm/REVIEW-3.md` 的 P1-1（raw-path 绕过代理）、P1-2（raw-path 不解 gzip）、P1-3（agent 默认链路接 `model_value`/`cancel_after_chunk`），再复审；之后可把 LLM 作为默认链路。
  2. `qagent-paper` F3 外部 fuzz 重建重跑、正溢出 `decimal.Overflow`、agent paper state 字节对拍；`qagent-data` 同 Series 首元素定格式推断、HistoryFrame::rows f64 入口；`qagent-episode` N4/N5–N10、`--stream`/`--continue-after-partial` app case。
  3. InfoHub：空库 create_all 与原 172 项后端测试逐条回归、视频/ASR、keyring 宿主探测、launcher/桌面 E2E；真实 HTTPS 公网/付费模型 opt-in 验证；etflab 代理/旧 run engine 迁移决定。
  4. 纯 Rust 收尾：按 `rust/LIFT-BLOCKERS.md` 分类处理 687 项 obligations——补 app case/记录、wire trajectory、处理 expert/planning/strategy bridge 去留、用户逐项决定 waiver/attest；实现 `paper run`/`doctor --online`/argparse-help 文本兼容/`chat` 非 TTY 行为；移除 python fallback 并 `app lift`。这一步需要用户对 obligations 的 waiver/attest 决定。
  5. 不要接受 known-diffs/literals/size 例外；`expert` bridge gate、`trajectory` wire 仍待用户/复审决定。
