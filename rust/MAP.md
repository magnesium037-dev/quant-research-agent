# Rust port map

目标：将 qagent、InfoHub/rss、etflab 的业务逻辑与后端重构为 Rust，交付 CLI 与保留现有 Tauri + React 界面的桌面端。第一步是 qagent CLI 的纯 Rust 前端；旧 Python 入口在过渡期作为回退并最终被 `app lift` 移除。

用户确认范围：Rust 覆盖三个项目；正常输出/JSON/文件/退出码精确，失败错误按原文；桌面保留 Tauri + React；Textual TUI、Feishu、简历脚本、`check_expert_paper.py`、`run_episode_pilot.py` 不移植，旧 Python 留档。

## 当前状态

- 本地 qagent 工作树已同步到 GitHub：分支 `feat/research-agent-mvp` 推送 `77100c4`，远端与本地一致。
- `feat/rust-port` 是本地 Rust 工作分支；`rust/` 当前有调研文档、决策与地图，还没有 Rust 代码。
- 基线：qagent 242 项离线测试通过，Node 5 项通过；InfoHub 后端 172 项、前端 35 项通过；etflab 25 项通过。
- 依赖调研：`rust/research/openai.md`、`market-data.md`、`backtest.md`、`textual.md`、`documents-http.md`、`runtime-crates.md`。

## qagent CLI 单元

状态：`open`、`claimed by <session> <time>`、`done`。一个单元开始前在此登记，完成后写 gate、diff 和 replay 结果。

| 单元（源文件） | 依赖 | 状态 |
|---|---|---|
| `src/qagent/strategy.py` | 无 | partial: JSON paths gate passed 354/354; pandas success paths unverified (port-strategy, 2026-12-19) |
| `src/qagent/trajectory.py` | 无 | done: gate passed, diff 192/192; awaiting independent review and app wire (port-trajectory, 2026-12-19) |
| `src/qagent/planning.py` | 无 | blocked: diff 447/447、held-out 206 通过；gate fails size 10.1x + 6 literals；未获批准，留作直接端口候选 |
| `src/qagent/expert.py` | 无 | blocked: diff 267/267, gate fails size 4.1x and runtime asset/data check (port-expert, 2026-12-19) |
| `src/qagent/store.py` | 无 | direct Rust port complete: 25 Rust tests, 246/246 differential steps, 8/8 cross-db; not a rust-anything unit |
| `src/qagent/materials.py` | 无（HTTP/PDF/HTML 依赖） | open |
| `src/qagent/memory.py` | 无 | open |
| `src/qagent/data.py` | 无（HTTP 行情/目录） | open |
| `src/qagent/paper_data.py` | `data.py` | open |
| `src/qagent/backtest.py` | `data.py`、`strategy.py` | open |
| `src/qagent/paper.py` | `strategy.py`、`data.py` | open |
| `src/qagent/episode_runtime.py` | 无 | open |
| `src/qagent/episode.py` | `paper.py`、`strategy.py`、`data.py` | open |
| `src/qagent/episode_runner.py` | `episode.py`、`memory.py`、`trajectory.py` | open |
| `src/qagent/paper_runner.py` | `paper.py` | open |
| `src/qagent/agent.py` | 以上研究/状态模块 | open |
| `src/qagent/cli.py` | `agent.py` | open |
| `src/qagent/__main__.py` | `cli.py` | open |

排除：`tui.py`、`feishu.py`、`scripts/`、`build_resume.py`、`resume_*`。`src/qagent/feishu.py` 的类型不影响命令行移植；`agent.py` 中的 Feishu 分支按 ADR-001 删除。

## 阶段

0. **冻结**：分支与提交已就绪；继续确认 local/remote 一致。
1. **整应用录制**：对 `python -m qagent` 生成 `rust/app-cases/`；记录安全命令、错误路径、环境变量、文件写入与退出码。录制前配置隔离的 `QAGENT_HOME`，不得触发真实模型或写用户主目录。
2. **Front door**：`rust-anything app front-door` 生成 clap 前端，原 Python 作为回退；`app replay` 100%。
3. **基础单元**（Wave A）：`strategy.py`、`trajectory.py`、`planning.py`、`expert.py`、`store.py`、`memory.py`；每个用 `bridge --end-state scaffold`、record、diff、gate，再做独立复审。
4. **数据与材料**（Wave B）：`materials.py`、`data.py`、`paper_data.py`；HTTP 用 reqwest/rustls，录制 fixture，不在测试里联网。
5. **回测与模拟**（Wave C）：`backtest.py`、`paper.py`、`episode_runtime.py`、`episode.py`、`episode_runner.py`、`paper_runner.py`；对照 Decimal、取整、费用、成交、日期与状态文件。
6. **Agent 与 CLI**（Wave D）：`agent.py`、`cli.py`、`__main__.py`；SSE 工具循环、预算、引用、记忆、报告与全部子命令。
7. **Lift**：`obligations --check` 清零、每个 gate 通过、`app lift` 完成；在目标平台跑纯 Rust 二进制。

## 已完成/阻塞摘要（2026-12-20 00:40）

- `trajectory.py`: rusty-anything unit gate passed; diff 192/192, held-out 109 fresh; 待独立复审后 app wire。
- `store.py`: ADR-007 直接端口；cargo test 25 项、差分 246/246、Python/Rust 互读 DB 8/8 通过；不宣称 unit gate。
- `strategy.py`: JSON 域 354/354 gate passed；pandas 成功路径未录到，不能当完整完成。
- `expert.py`: diff 267/267；gate 仍 fail size 4.1x + runtime 资产检查，未接 app。
- `planning.py`: diff 447/447；gate 仍 fail size 10.1x + 6 个 literal；未获批准，未接 app。
- etflab-core（另一个仓库）：913/913 diff、extra-diff 0 差异、held-out 通过；gate 唯一 fail 是 size 8.7x；用户只同意更小上限，具体上限待定。
- InfoHub/rss：仅有审计与依赖调研，尚未创建 Rust 代码。

## InfoHub/rss 与 etflab

用户确认一并 Rust 化，但当前不先动它们的目录。InfoHub 以 Rust 后端 + `info_core`/信息技能包为目标，React 桌面保留，FastAPI 后端由 Rust 服务替换；etflab 以 Rust 库/CLI 为目标，保留标准库时期的快照与回放语义。它们的单元表在各自 `rust/MAP.md` 建立后再并入同一工作区。

## 待定

- 最终仓库拓扑：qagent 单仓放大三个应用，还是新建统一 monorepo；先不动源码。
- 桌面后端是独立 Rust HTTP 服务还是 Tauri 进程内模块；以保持现有 React API 为准，后续单独评审。
- InfoHub 信息技能包与 qagent 的接线 DTO/crate 边界；见 `docs` 下的重构设计，等两边核心可编译后定。
