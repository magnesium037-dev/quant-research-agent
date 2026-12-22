# Handoff

日期：2026-12-22 23:20（Asia/Taipei）

- 目标：Rust 重构 qagent 的 CLI 与桌面端，并把 InfoHub/rss、etflab 一并纳入；用户确认直接 Rust 移植（差分测试）可作为 rust-anything bridge 不适用单元的实现路径。
- GitHub 同步：默认分支 `feat/research-agent-mvp` 已推送 `77100c4`；Rust 工作分支 `feat/rust-port` 已推送初始工作，后续提交在本地/远端继续。
- 规划文档：`rust/DECISIONS.md`（7 个 ADR）、`rust/GLOSSARY.md`、`rust/MAP.md`。
- 依赖调研：`rust/research/{openai,market-data,backtest,textual,documents-http,runtime-crates}.md`。
- 整应用录制：`rust/app-cases/` 有 **89** 个离线 CLI 用例（新增 8 个 argparse 错误/usage/help-before-error/`--` 后 help），Rust 与 Python 均 **89/89、fallback 0.0%（0/89）**；cargo test **61** passed、clippy/fmt 干净。argparse 兼容层覆盖 142 形态（139 Rust、3 回退缩写），`chat` 无 `--plain`/裸 `qagent` 走 Rust plain 循环（TTY 不启 TUI，ADR-008），`episode run --stream` 已通过 fixture case；剩余回退：长选项缩写、`-hx` 附着 help、短选项簇、Python 数值写法、合法 `--` 位置参数执行形态、非 UTF-8 argv、`COLUMNS` 宽度、TTY 交互、安装态资源/生产真实数据与模型未验证。
  录制入口 `python scripts/record_original.py`（配置在 `rust/app-cases/rust-anything.json`）。旧 case 用 `QAGENT_HOME=rust/qa-seed`（种子 DB 在 `rust/app-cases/files/`）；新 fixture-backed case 用 `QAGENT_HOME=../qhome`（在 cwd 外，因此不比较 SQLite 二进制），配合 `scripts/app_db_reset.py`（按 `.in/app-fixture.json` 种入/清空）、`scripts/app_db_dump.py`（逻辑表行写入 `.effects`）和 `normalizers` 归一化临时 run 目录；不要直接对真实目录跑 `app record`（会清空旧 case），用 staging 备份/合并。
- 单位状态：详见 `MAP.md` 的“已完成/阻塞摘要”与“更新”节。`store`、`strategy`、`planning`、`data`、`paper_data`、`memory`、`materials`、`backtest`、`paper`、`llm`、`agent`、`episode` 已有直接 Rust 端口与差分；app 的 `runs/memory/allocation/plan/review/backtest/paper/episode/ask/chat --plain/doctor/help` 及无 `--plain` chat/裸 `qagent`/常见 argparse 错误已接入，app 的 episode/paper create/run 在 fixture 下通过 replay。`qagent-llm` 545/545（83 tests，P2 主体修复；HTTPS raw-path/深嵌套/`NO_PROXY=[::1]` 等残余）、`qagent-episode` 502/502（14 tests + 1 ignored，REVIEW-4 建议默认但 R1–R9 残余）、`qagent-agent` 181/181（44 tests，H1/H2 已修，H3/G5 残余）、`qagent-paper` 332/332（49 tests）、`qagent-data` 136/136（55 tests，REVIEW-4 盲区/日历/空 dict 已修，ujson 随机 tie known-diff）；agent+episode e2e 3 tests；`trajectory` gate passed（338/338）仍未 wire；`expert` gate 阻断；etflab `rust/etflab`（release，24 tests、56 CLI 场景）SQLite+CLI+HTTPS+系统证书库+chunked+env 代理/CONNECT 已通，未读注册表代理/https 代理/SOCKS；InfoHub 71 默认测试 + 1 ignored、197/197 golden，真实进程/worker 跨进程/真实 Credential Manager E2E 已验证，TEST-MAP 已建，原 172 全量/桌面/视频 ASR/MCP/DNS 可取消未做。
- 工具环境坑：`rust-anything.ps1` 吞掉 `--`，`record --from-tests` 要用 `C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe` 直接调用；Python hook 缺 `import dataclasses`（pandas/类录制受影响）；本机 cargo 偶挂起，把 `F:\环境\rust\cargo\bin` 置于 PATH 最前并清代理；bridge 要用 `--allocator rusty_alloc` 避开 mimalloc C 路径问题。
- 下一轮优先：
  1. `rust/app` 剩余 fallback 收口：长选项缩写（`--ca/--onl/--sym`）、`-hx` 附着 help、短选项簇、`--` 位置参数执行形态、非 UTF-8 argv；把 89-case replay 纳入可重复 CI 命令；安装态资源布局与真实数据/模型 opt-in 冒烟。
  2. `qagent-agent` H3（`NO_PROXY=[::1]` 待 llm 侧）、G5 安装态资产布局、H1 前导 C0/空白差分；`qagent-episode` REVIEW-4 R1（fixture UUID 全局 Mutex 改 RAII/传参）、R2（89-case 入 CI）、R3（真实 DataClient/owned client/release 资源）、R9 错误面 e2e；`qagent-paper` 第三轮复审。
  3. `qagent-data` ujson 随机平局（移植 dtoa 或用户接受 known-diff）、剩余 Series 歧义；`qagent-llm` HTTPS raw-path/深嵌套/NO_PROXY `[::1]`/SOCKS。
  4. InfoHub：DNS deadline/可取消 socket、video/ASR 与子进程守卫、MCP、原 172 全量/桌面 E2E；etflab 注册表代理/https 代理/SOCKS、旧 run engine 迁移决定。
  5. 纯 Rust 收尾：按 `rust/LIFT-BLOCKERS.md` 处理 687 项 obligations（补 app case/记录、wire trajectory、expert/planning/strategy bridge 去留、**用户 waiver/attest 决定**）；最后移除 python fallback 并 `app lift`。不要接受 known-diffs/literals/size 例外。
