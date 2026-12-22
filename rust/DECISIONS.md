# Rust rewrite decisions

日期：2026-12-19。用户已确认：Rust 重构覆盖 qagent、InfoHub/rss、etflab；交付 CLI 与桌面端；正常输出、JSON、文件和退出码精确，失败错误保留原文；桌面端保留现有 Tauri + React 界面，Rust 重写后端与核心；Textual TUI、Feishu、简历脚本、两个验证脚本不移植，旧 Python 源码留作归档。

## ADR-001: 目标范围与交付面

Status: accepted (2026-12-19)

Context: qagent 是本地 CLI Agent；InfoHub 是信息采集、阅读与检索产品，已有 Tauri + React 桌面；etflab 是时点档案与回放原型。用户要求三个项目一起重构，交付 CLI 和桌面端。

Decision:

- Rust 代码从 qagent 仓库的 `rust/` 开始；InfoHub 与 etflab 的 Rust 部分后续并入同一工作区；接口以 `contracts` 目录中的版本化 DTO 为准。
- qagent CLI 移植 `src/qagent` 中除 `tui.py`、`feishu.py` 外的功能，覆盖 `ask`、`chat --plain`、`allocation`、`plan`、`review`、`backtest`、`paper`、`episode`、`memory`、`runs`、`doctor` 和内置工具。
- InfoHub 的 FastAPI 服务、任务、存储和纯信息逻辑改为 Rust；桌面界面保留现有 Tauri + React，通过兼容的 HTTP 契约连接 Rust 后端。InfoHub 同时作为 qagent 的只读信息技能来源。
- etflab 的时点快照、扫描、调查、重放与评分改为 Rust；量化设计文档和来源账本留在文档目录。
- 不移植：`src/qagent/tui.py`、`src/qagent/feishu.py`、`build_resume.py`、`resume_*`、`scripts/check_expert_paper.py`、`scripts/run_episode_pilot.py`、Node/npm 启动器。旧 Python 目录保持可用并作为对照，不删除。
Consequences: 第一次交付只证明 qagent CLI 的 Rust 等价；桌面端保持现有 React 资产，Rust 后端通过原 HTTP 契约接入。信息技能包和 etflab 的跨项目接入在各自 Rust 核心完成后接线。

## ADR-002: 等价口径

Status: accepted (2026-12-19)

Context: 用户要求正常输出、JSON、文件、退出码精确，失败错误按原文。

Decision: CLI 正常 stdout、JSON 字段与格式、写出的文件内容、退出码按原文精确比较；失败时 stderr 的错误文本也保持原文。InfoHub HTTP 的路径、状态码、响应体与错误体保持原有 v1 契约。Rust 用 `Result` 表示失败，错误字符串在边界构造，不把 Rust panic 当成原行为的错误。

Consequences: `app replay`/`app record` 使用 exact stderr；移植要先读原函数的错误构造，不能用宽松的错误文案替代。`rust-anything` 的 known-diffs/known-failures 只能经用户逐项同意后使用。

## ADR-003: 依赖与运行时

Status: accepted (2026-12-19)

Context: qagent 现有依赖包括 openai、akshare、vectorbt、textual、pypdf、bs4、lark-oapi；InfoHub 使用 FastAPI、SQLAlchemy；etflab 只用标准库。

Decision:

- 不引入 Python 运行时。HTTP/SSE 使用 `reqwest`（rustls）+ `tokio` + `serde`/`serde_json`，直接实现 OpenAI-compatible 请求与 SSE 工具分片累积；不把 `async-openai` 作为主客户端。
- sqlite3 使用 `rusqlite`（bundled）；金额与份额使用 `rust_decimal`；时间和时区使用 `jiff`；CLI 使用 `clap`；文件锁用 `fs4`；哈希用 `sha2`；HTML/PDF 分别用 `scraper`、`pdf-extract` 一类 crate。具体版本以 Cargo 锁定和调研文档为准。
- 行情与信息目录直接请求现有公开 HTTP 端点，以 `rust/research/market-data.md` 记录的字段、超时和缺失语义为准，不复刻 `akshare` Python 包。
- 回测与撮合用 Rust 模块重写，不依赖 `vectorbt`；`polars`/`ndarray` 仅在实测有收益时引入。
- 桌面保留 Tauri + React；Tauri 壳与后端用 Rust，不把 InfoHub 的 UI 改写为纯 Rust GUI。
Consequences: Rust 二进制不再需要 uv、Python 或 Node；Rust 与 Python 的浮点、Decimal、JSON 和时区行为要逐项对照；外部数据源的失败和限流需要显式编码，不能靠 Python 库的静默回退。

## ADR-004: 平台、入口与发布

Status: accepted (2026-12-19)

Context: 用户当前在 Windows 上工作；原项目提供跨平台启动器。Rust 重写先证明本机 CLI，再处理桌面与安装包。

Decision:

- 第一目标平台为 Windows x64；源码保持可移植，Linux x64 与 macOS 作为后续目标，未验证前不写入“已支持”。
- CLI 由 Rust 二进制提供 `qagent` 命令；保留原命令行与子命令名，参数解析用 `clap`，错误退出码按原行为。
- 桌面端作为 Tauri 应用复用现有 React 界面，Rust 后端优先保持原 API；QAGENT 的桌面面试图后续再加，不在第一轮虚构一个已存在的界面。
- 安装包、发布和商店分发在纯 Rust lift 与回归完成后处理。
Consequences: 先以单机 Windows 行为为准，跨平台构建和桌面安装包不能提前宣称完成。

## ADR-005: 切换方式与验证

Status: accepted (2026-12-19)

Context: 直接替换会让桌面、CLI 和现有 Python 测试同时失联。

Decision: 按 `rust-anything` 的 whole-app 流程：先记录整应用行为，建立 Rust front door；未移植命令回退到旧 Python，逐文件/逐单元移植，`app replay` 保持 100%，单元通过 `gate` 后再 `app wire`，最终 `app lift` 移除 Python 回退并运行 `obligations --check`。

Consequences: 过渡期仓库同时包含 Python 原实现和 Rust 前端；任何不能回退的差异都先修复再继续。最终验收必须包括 replay、各 crate gate、fmt/clippy/test，以及目标平台二进制。

## ADR-006: 初始工作区与尚未定的事项

Status: accepted (2026-12-19)

Context: 三个源项目的目录和依赖状态不同。

Decision: qagent 的 Rust 工作区先放在本仓库 `rust/`；InfoHub 与 etflab 的 Rust 端口各自从原目录开始，等可编译且回归稳定后并入共享工作区。仓库最终是否合并为单仓、桌面后端用 axum 服务还是 Tauri 进程内模块、InfoHub 信息技能包的具体 crate 边界，作为后续架构决定记录。

Consequences: 现在不移动 InfoHub/etflab 源码，不合并它们的 SQLite 或依赖环境；共享 DTO 和 crate 命名在接线时一次确定。

## ADR-007: 桥接无法表达的单元走直接 Rust 移植

Status: accepted (2026-12-20，用户确认)

Context: 实测 `strategy.py` 依赖 pandas Series/DataFrame/DatetimeIndex；`store.py` 的 `Store` 有公共属性、类状态和 uuid4 时间戳；`expert.py` 依赖模块级知识库路径；`planning.py` 的失败分支依赖 `data.py`/网络。rust-anything 的自动 bridge 对这些形态产生 JSON `$repr`、捕获不到类调用或卡在不可达的 fallback 上，无法用其 unit gate 证明真实行为。

Decision: 这些单元改用直接 Rust 库/模块移植，以原 Python 行为的差分测试（golden 向量、场景回放、现有 pytest 场景）证明；仍用 rust-anything 的 app record/replay/front door 做 CLI 外观验证。对 bridge 可表达的纯 JSON 单元继续使用 bridge → diff → gate。直接移植单元不宣称 rust-anything unit gate 通过，最终验收逐项列出其真实测试范围。

Consequences: `rust/store` 已按此方式完成（25 项 Rust 测试、246/246 场景步骤+转储文本一致、跨库互读 8/8）。被 bridge 卡住的单元不再通过修改录制或接受差异来变绿；它们在 `MAP.md` 中保留 partial/blocked 状态。

## ADR-008: `chat` 无 `--plain` 不再启动 Textual TUI（已批准偏差）

Status: accepted (2026-12-22，用户确认不移植 Textual TUI；lead 指示记录)

Context: ADR-001 已决定 `src/qagent/tui.py` 不移植，过渡期 `chat` 无 `--plain` 且 stdin/stdout 均为 TTY 时由原 Python 启动 `tui.ResearchApp`。`rust/app` 收口后希望该形态也由 Rust 处理，减少 Python fallback。

Decision:

- `qagent chat`（无 `--plain`）与裸 `qagent`（空 argv，argparse 默认 `chat`）在 Rust 中与 `chat --plain` 走同一条 plain 行模式循环：`/help`、`/portfolio`、`/sessions`、`/context`、`/state`、`/memory`、`/approve`、`/reject`、`/thinking`、`/open`、`/resume`、`/new`、`/exit` 及每轮 `run_research` 的报告/运行行输出。
- 非 TTY（管道 stdin）下与 Python 的 non-TTY 分支逐字节一致；TTY 下 Rust 直接进入同一 plain 循环，不启动 Textual TUI（这是与当前 Python 的有意偏差，因为 TUI 不在移植范围内）。
- `chat --plain` 既有行为不变；argparse 未认领形态（位置参数、未知/缩写 flag、缺值选项、`--`、非空 root argv 如 `qagent --plain`）继续回退原 Python。

Consequences: TTY 交互体验降级为 plain 行模式；`chat` 的 TTY 行为不再与原 Python 相同，但非 TTY 的脚本/管道行为保持精确。app case 只录制管道 stdin；相关实现与限制记录在 `rust/app/PORT-NOTES.md` 的 2026-12-22 (night) 小节。
