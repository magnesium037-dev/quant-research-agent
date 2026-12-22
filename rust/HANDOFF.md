# Handoff

日期：2026-12-23 00:35（Asia/Taipei）

- 目标：Rust 重构 qagent 的 CLI 与桌面端，并把 InfoHub/rss、etflab 一并纳入；用户确认直接 Rust 移植（差分测试）可作为 rust-anything bridge 不适用单元的实现路径。
- GitHub 同步：默认分支 `feat/research-agent-mvp` 已推送 `77100c4`；Rust 工作分支 `feat/rust-port` 已推送初始工作，后续提交在本地/远端继续。
- 规划文档：`rust/DECISIONS.md`（7 个 ADR）、`rust/GLOSSARY.md`、`rust/MAP.md`。
- 依赖调研：`rust/research/{openai,market-data,backtest,textual,documents-http,runtime-crates}.md`。
- 整应用录制：`rust/app-cases/` 有 **97** 个离线 CLI 用例（89 + 8 个缩写/附着 help/`--`/Python 数值形态），Rust 与 Python 均 **97/97、fallback 0.0%（0/97）**；cargo test **63** passed、clippy/fmt 干净。argparse 已覆盖缩写、附着 help、`--` 后位置参数执行、Python 数值；仍回退：`paper` 的 `--` 位置形态、未映射 Unicode 数字块/超 i64 int/非 UTF-8 argv、`plan --cash 1_0` 等联网执行形态、静态 80 列 help/usage；TTY TUI 不移植（plain，ADR-008）；安装态 `resources/qagent` 与生产真实数据/模型未验证。
  录制入口 `python scripts/record_original.py`（配置在 `rust/app-cases/rust-anything.json`）。旧 case 用 `QAGENT_HOME=rust/qa-seed`（种子 DB 在 `rust/app-cases/files/`）；新 fixture-backed case 用 `QAGENT_HOME=../qhome`（在 cwd 外，因此不比较 SQLite 二进制），配合 `scripts/app_db_reset.py`（按 `.in/app-fixture.json` 种入/清空）、`scripts/app_db_dump.py`（逻辑表行写入 `.effects`）和 `normalizers` 归一化临时 run 目录；不要直接对真实目录跑 `app record`（会清空旧 case），用 staging 备份/合并。
- 单位状态：详见 `MAP.md` 的“已完成/阻塞摘要”与“更新”节。`store`、`strategy`、`planning`、`data`、`paper_data`、`memory`、`materials`、`backtest`、`paper`、`llm`、`agent`、`episode` 已有直接 Rust 端口与差分；app 的 `runs/memory/allocation/plan/review/backtest/paper/episode/ask/chat --plain/doctor/help` 及无 `--plain` chat/裸 `qagent`/argparse 缩写/`--` 形态已接入，app 的 episode/paper create/run 在 fixture 下通过 replay。`qagent-llm` 545/545（83 tests，P2 主体修复；HTTPS raw-path/深嵌套/`NO_PROXY=[::1]` 等残余）、`qagent-episode` 502/502（15 tests + 1 ignored，R1/R3/R9 已修）、`qagent-agent` 185/185（48 tests，G5 打包资产、H1 残余、phase/home 对齐已修；app/安装器尚未打包 `resources/qagent`）、`qagent-paper` 332/332（49 tests）、`qagent-data` 136/136（55 tests，REVIEW-4 盲区/日历/空 dict 已修，ujson 随机 tie known-diff）；agent+episode e2e 7 tests；`trajectory` gate passed（338/338）仍未 wire；`expert` gate 阻断；etflab `rust/etflab`（release，28 tests、62 CLI 场景）SQLite+CLI+HTTPS+系统证书库+chunked+env/注册表代理/CONNECT/https 代理已通，socks/混合 quirk 残余；InfoHub 71 默认测试 + 1 ignored、197/197 golden，**桌面启动器默认 auto→Rust 后端，Vite+Playwright 桌面 smoke 已通过**（6 checks/5 截图），真实进程/worker/真实 Credential Manager 已验证；真 Tauri/WebView2 未跑，视频/ASR/MCP/原 172 全量未做。
- 工具环境坑：`rust-anything.ps1` 吞掉 `--`，`record --from-tests` 要用 `C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe` 直接调用；Python hook 缺 `import dataclasses`（pandas/类录制受影响）；本机 cargo 偶挂起，把 `F:\环境\rust\cargo\bin` 置于 PATH 最前并清代理；bridge 要用 `--allocator rusty_alloc` 避开 mimalloc C 路径问题。
- 下一轮优先：
  1. `rust/app` 剩余：`paper` 的 `--` 位置形态、未映射 Unicode 数字块/超 i64 int/非 UTF-8 argv；把 97-case replay + 稳定测试纳入可重复命令/CI；`resources/qagent` 安装态打包与真实数据/模型 opt-in 冒烟；`qagent-episode` R2（97-case 入 CI）、R4–R8 残余。
  2. 复审/质量：`qagent-paper` 第三轮、`qagent-agent` H3（需 llm NO_PROXY `[::1]`）、`qagent-data` ujson 随机平局（移植 dtoa 或用户接受 known-diff）；`qagent-llm` HTTPS raw-path/深嵌套/NO_PROXY `[::1]`/SOCKS。
  3. InfoHub：真 Tauri/WebView2 原生窗口验证、MCP 在 Rust 后端下的替代/跳过策略、DNS deadline/可取消 socket、video/ASR、原 172 全量；etflab socks/旧 run engine 迁移决定。
  4. GitHub 同步：等本次 push 验证 Windows CI 是否转绿；用户决定主线（`main` vs `feat/research-agent-mvp`）与是否开 PR/加分支保护；`origin/main` 已 fetch 到 `5285a2c`，本地 `main` 未移动；详见 `rust/GITHUB-SYNC-REPORT.md`。
  5. 纯 Rust 收尾：按 `rust/LIFT-BLOCKERS.md` 处理 687 项 obligations（补 app case/记录、wire trajectory、expert/planning/strategy bridge 去留、**用户 waiver/attest 决定**）；最后移除 python fallback 并 `app lift`。不要接受 known-diffs/literals/size 例外。
