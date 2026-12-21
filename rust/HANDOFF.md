# Handoff

日期：2026-12-22 02:15（Asia/Taipei）

- 目标：Rust 重构 qagent 的 CLI 与桌面端，并把 InfoHub/rss、etflab 一并纳入；用户确认直接 Rust 移植（差分测试）可作为 rust-anything bridge 不适用单元的实现路径。
- GitHub 同步：默认分支 `feat/research-agent-mvp` 已推送 `77100c4`；Rust 工作分支 `feat/rust-port` 已推送初始工作，后续提交在本地/远端继续。
- 规划文档：`rust/DECISIONS.md`（7 个 ADR）、`rust/GLOSSARY.md`、`rust/MAP.md`。
- 依赖调研：`rust/research/{openai,market-data,backtest,textual,documents-http,runtime-crates}.md`。
- 整应用录制：`rust/app-cases/` 有 **63** 个离线 CLI 用例（含 `episode-create-fixture`、`episode-run-fixture` happy path），Rust 与 Python 均 **63/63、fallback 0.0%（0/63）**；cargo test 53 passed、clippy/fmt 干净。episode create/run 现已在 fixture 下通过 app replay；未提交复盘的 N1 缺口已在 integration 负向 e2e 验证（agent+episode 2 tests），但 app 级负向 case 未加；生产真实数据/真实模型/`--stream`/安装态资源未验证。`runs`、`memory` 全部子命令、`allocation`/`plan`/`review`、`backtest`、`paper list/status/export/create/step`、`episode create/status/export/assess/run`、`ask`、`chat --plain`、`doctor` 已由 Rust 处理；TUI、`doctor --online`、`paper run`（app 仍回退）等未接。
  录制入口 `python scripts/record_original.py`（配置在 `rust/app-cases/rust-anything.json`）。旧 case 用 `QAGENT_HOME=rust/qa-seed`（种子 DB 在 `rust/app-cases/files/`）；新 fixture-backed case 用 `QAGENT_HOME=../qhome`（在 cwd 外，因此不比较 SQLite 二进制），配合 `scripts/app_db_reset.py`（按 `.in/app-fixture.json` 种入/清空）、`scripts/app_db_dump.py`（逻辑表行写入 `.effects`）和 `normalizers` 归一化临时 run 目录；不要直接对真实目录跑 `app record`（会清空旧 case），用 staging 备份/合并。
- 单位状态：详见 `MAP.md` 的“已完成/阻塞摘要”与“更新”节。`store`、`strategy`、`planning`、`data`、`paper_data`、`memory`、`materials`、`backtest`、`paper`、`llm`、`agent`、`episode` 已有直接 Rust 端口与差分；app 的 `runs/memory/allocation/plan/review/backtest/paper/episode/ask/chat --plain/doctor` 已接入，app 的 episode create/run 在 fixture 下通过 replay。`qagent-llm` 545/545（74 tests，缺第三次复审）、`qagent-episode` 445/445（13 tests + 1 ignored）、`qagent-agent` 159/159（38 tests）、`qagent-paper` 332/332（REVIEW-2 发现 F1/F2/F3/F4 待修）、`qagent-data` 103/103（55 tests）；agent+episode e2e 有 happy+负向 2 tests（qagent-integration）；`trajectory` gate passed（338/338）仍未 wire；`expert` gate 阻断；etflab `rust/etflab`（release，21 tests、45 CLI 场景）SQLite+CLI+HTTPS+系统证书库+chunked 已通，HTTPS 代理未实现；InfoHub 41 个测试函数通过、197/197 golden，AI 摘要/gzip/重复索引/优雅停机已接，原 172 项回归/桌面/迁移未做。
- 工具环境坑：`rust-anything.ps1` 吞掉 `--`，`record --from-tests` 要用 `C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe` 直接调用；Python hook 缺 `import dataclasses`（pandas/类录制受影响）；本机 cargo 偶挂起，把 `F:\环境\rust\cargo\bin` 置于 PATH 最前并清代理；bridge 要用 `--allocator rusty_alloc` 避开 mimalloc C 路径问题。
- 下一轮优先：
  1. 修 `qagent-paper/REVIEW-2.md` 的 F1/F2（NaN token 解析与 in-band 哨兵）、F3（`Dec::add_window` 大指数差）、F4（runner 短路求值），补 token/哨兵/agent 二次运行状态字节对照；修完前不要把 paper 模式接默认。
  2. episode：补 app 级负向 case（复盘未提交、零步决策、review 轮、`--continue-after-partial`）、N4/N5–N10、生产/安装态资源验证；`qagent-data` 实施 DailyFrame 整型 snapshot 方案 A、月名/2 位年/格式推断；`qagent-llm` 补第三次复审（前两次 503）。
  3. InfoHub：跑原 172 项后端测试全量回归（逐条对照/适配）、视频/ASR、keyring 宿主探测、迁移/实例锁/备份/launcher/桌面 E2E；真实 HTTPS 公网/付费模型 opt-in 验证。
  4. etflab：HTTPS 代理/CONNECT/no_proxy/代理认证（按需），旧 run engine 迁移决定；`etflab-core` size 仍未获具体上限，不写 [[size]]。
  5. 不要接受 known-diffs/literals/size 例外；`expert` bridge gate、`trajectory` wire 仍待用户/复审决定。
