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
| `src/qagent/strategy.py` | 无 | direct Rust port complete in `qagent-core`: 41 tests, 223/223 differential, 0 mismatches; not wired; bridge crate covers JSON paths only |
| `src/qagent/trajectory.py` | 无 | blocked by review: unit gate passed 192/192, but fresh review found P0/P1 behavior differences; not wired |
| `src/qagent/planning.py` | 无 | direct Rust port complete in `qagent-planning`: 43 tests, 137/137 differential; not wired; bridge crate not accepted |
| `src/qagent/expert.py` | 无 | blocked: diff 267/267, gate fails size 4.1x and runtime asset/data check (port-expert, 2026-12-19) |
| `src/qagent/store.py` | 无 | direct Rust port complete: 25 Rust tests, 246/246 differential steps, 8/8 cross-db; wired into `rust/app` for runs/memory commands |
| `src/qagent/materials.py` | 无（HTTP/PDF/HTML 依赖） | direct Rust port complete in `qagent-materials`: 17 Rust tests, 140/140 differential; not wired |
| `src/qagent/memory.py` | 无 | direct Rust port complete in `qagent-memory`: 44 Rust tests, 162/162 differential; not wired |
| `src/qagent/data.py` | 无（HTTP 行情/目录） | direct Rust port complete in `qagent-data`: 39 Rust tests, 28/28 differential; not wired; no live network probe |
| `src/qagent/paper_data.py` | `data.py` | direct Rust port complete in `qagent-data`: paper_data cases included in the 28/28; not wired |
| `src/qagent/backtest.py` | `data.py`、`strategy.py` | direct Rust port + wired to app `backtest`: 25 tests, 71/71 differential, app golden 19/19; independent review found P0/P1 issues |
| `src/qagent/paper.py` | `strategy.py`、`data.py` | direct Rust port + wired to app paper commands: 33 tests, 147/147 differential, app golden 23/23 |
| `src/qagent/episode_runtime.py` | 无 | direct Rust port complete in `qagent-episode`: 259/259 differential; not wired |
| `src/qagent/episode.py` | `paper.py`、`strategy.py`、`data.py` | direct Rust port complete in `qagent-episode`: 10 tests, 259/259 differential; not wired |
| `src/qagent/episode_runner.py` | `episode.py`、`memory.py`、`trajectory.py` | direct Rust port complete in `qagent-episode`: runner scenarios included in 259/259; not wired |
| `src/qagent/paper_runner.py` | `paper.py` | direct Rust port complete in `qagent-paper`: runner scenarios included in 147/147; not wired |
| `src/qagent/agent.py` | 以上研究/状态模块 | direct Rust port complete in `qagent-agent`: 32 tests, 45/45 differential; not wired; episode/stream paths partial |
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

## 已完成/阻塞摘要（2026-12-20 01:55）

- `trajectory.py`: unit gate passed; diff 192/192, held-out 109 fresh; 独立复审发现 `_when` ISO 周日期、fill/number 类型、bytes/`$dict`、浮点 repr 等 P0/P1 差异（`rust/trajectory/REVIEW.md`）；未 wire。
- `store.py`: ADR-007 直接端口；cargo test 25 项、差分 246/246、Python/Rust 互读 DB 8/8 通过；`runs list/show`、`memory list/pending/state` 已接入 `rust/app`。app replay 7/7，fallback 从 100% 降到 42.9%（3/7 仍回退）。
- `strategy.py`: 直接端口 `rust/qagent-core` 完成：41 项测试、223/223 差分（0 mismatch）、clippy/fmt 通过；typed 边界未穷举，未接 app。
- `expert.py`: diff 267/267；gate 仍 fail size 4.1x + runtime 资产检查，未接 app。
- `planning.py`: 直接端口 `rust/qagent-planning` 完成：43 项测试、137/137 差分、golden exact；未接 app；桥接 crate 的 size/literal 问题不采用。
- etflab-core（另一个仓库）：913/913 diff、额外差分曾 0 差异；独立复审发现 F1/F2/F3 高严重度问题（日期切片 panic、手写 Decimal 舍入、data_bytes 浮点表示）；gate 仅 size 8.7x 属实；未完成，未 wire。
- InfoHub/rss 起步：`rss/rust/info-core` 直接移植 `content.py` 五函数；180/180 差分、11 单测+2 集成测试通过；rss 有独立 `rust/MAP.md`，后端/桌面未动。

## 更新（2026-12-20 15:40）

- `trajectory.py`: 复审 P0/P1 修复完毕；309/309 diff、gate passed、覆盖率 365/365（100%）；仍需再次独立复审后 wire。
- `qagent-materials`: 直接端口 17 测试、140/140 差分；本地 HTTP/TLS、HTML/PDF、SSRF/授权规则覆盖；无公网访问。
- `qagent-memory`: 直接端口 44 测试、162/162 差分（golden 631,933 字节）；store 经 trait 适配真实 SQLite。
- `qagent-data`（含 `paper_data`）: 直接端口 39 测试、28/28 字节一致（golden 234,659 字节）；覆盖 7 个 AKShare 兼容接口、腾讯 GBK 快照/后复权日线、新浪日历解码、allocation/screen；未联网，未接 app。
- InfoHub: `info-core` 新增 `intelligence`/`curation` 规则，170/170 差分、18 单测+4 集成通过；`info-api` axum 骨架已实现 `/api/health` 与只读 `GET /api/items`（含鉴权、Host/Origin、游标、查询），5 单测+4 集成通过；其余路由/任务/桌面未动。
- etflab-core: 复审 F1–F11 修复，1012/1012 diff、行为/held-out 通过；gate 仍仅 fail `size`（2878/238=12.1x）；未写 [[size]]，未完成。

## 更新（2026-12-20 17:10）

- `rust/app`: `allocation`/`plan`/`review` 三个命令接入 Rust 真实实现；cargo **29 passed**、golden **38/38**（allocation 9、plan 19、review 10），离线注入 transport；原 7 个 app replay 仍 7/7、fallback 42.9%（这些命令未被原 7 用例覆盖）。
- `qagent-backtest`: 直接端口 25 tests、71/71 differential（真实 vectorbt 对照，含 store/无 store snapshot SHA 差异）；未接 app。
- `qagent-paper`: 直接端口 33 tests、147/147 differential，覆盖 runner/CLI/锁/原子写/导出；未接 app。
- `qagent-llm`: 直接端口 43 tests、114/114 differential（配置/URL/SSE 分片/工具调用/脱敏/loopback；不含 run_research 工具循环）；未接 app。
- `trajectory`: 第二次独立复审 `rust/trajectory/REVIEW-2.md` 发现残余 ISO 形态、refresh 回退、非 JSON 类型与深嵌套等问题；不建议按现状 wire，保持 blocked，待修/决定 partial。
- InfoHub: `info-api` 只读路由扩展到 items/{id}、subscriptions、topics、feedback、jobs 等；26/26 原 FastAPI golden 请求一致；写路由/任务/桌面未做。
- etflab-core: 当前 1012/1012 diff；gate 仅 size 12.1x；未获具体大小上限。

## 更新（2026-12-20 18:45）

- `rust/app`: `backtest` 与 `paper list/status/export/create/step` 已接 Rust；cargo 39 passed，Python golden 19/19（backtest）+23/23（paper）；app replay 7/7，fallback **14.3%（1/7）**，仅 `episode-status-missing` 回退。
- `qagent-agent`: 直接端口 32 tests、45/45 differential（FakeClient/FakeStore/数据 fixture）；覆盖 run_research 工具循环、预算、缓存、引用、报告、记忆；未接 app；episode/stream 模式仅钩子。
- `qagent-episode`: 直接端口 10 tests、259/259 differential、135 场景断言；`episode_runtime`/`episode`/`episode_runner` 已移植；内嵌临时 trajectory 子集；未接 app。
- `qagent-data` 独立复审 `rust/qagent-data/REVIEW.md`: 现有 28/28 基线外发现 hfq 错误语义、AK 适配器 null/列校验、公告字段错位、research 浮点/JSON、GBK 0x80、网络超时/CA/重定向等 P0/P1；不建议按现状作为生产默认数据层。
- `qagent-backtest` 独立复审 `rust/qagent-backtest/REVIEW.md`: 发现 min_size 默认未移植、fillna/NaN、≥8 列求和、int initial_cash 0/1、Python float repr、日期边界等 F1–F8；建议先修 P0。
- InfoHub: `daily`、`items/{id}/related`、`openapi.json` 已做；api golden 39/39；原 Python 局部 35 tests 通过；写路由/任务/桌面未做。
- `qagent-paper` 尚未独立复审；`qagent-agent`/`qagent-episode` 尚未独立复审。

## 更新（2026-12-20 20:30）

- `rust/app`: `ask`、`chat --plain`、`doctor`、`episode status/export/assess` 已接 Rust；app cargo **50 passed**，golden agent **20/20**、episode **15/15**；app replay 7/7，**fallback 0.0%（0/7）**。仍然回退的形态：TUI chat、`doctor --online`、`episode create/run`、`paper run`、argparse 未认领形态。
- `qagent-data`: REVIEW P0/P1 修复完成（hfq/API 形状、公告错位、research/GBK、日期/传输）；cargo **53 passed**、差分 **70/70**；仍有 D15 日历类型、NaN 字面量、non-2xx 映射、Cookie/TLS/代理 live 未验证；无真实联网。
- `qagent-backtest`: REVIEW F1–F8 修复；cargo **31 passed**、差分 **121/121**；F9 动态类型等仍为边界；跨 crate `qagent-core` 浮点 tie 修复通过 180k 对照。
- `qagent-paper` 独立复审 `rust/qagent-paper/REVIEW.md`: R1 浮点 tie 已由 working tree 的 core 修复；R2 非有限价格写状态、R3 初始资金字符串指数、R4/A 日期、R5–R8 状态互操作等仍待修；建议在修完前不把 `paper create/run` 当生产默认。
- `qagent-agent` 独立复审 `rust/qagent-agent/REVIEW.md`: 45/45 基线外 30 行差异归并 12 项（日期 Unicode 数字 panic、historical as_of、真实 run_backtest、畸形工具名、paper/episode 成功路径等）；待修后复审。
- `trajectory` 第二次复审未过（残余 ISO/refresh/非 JSON 类型），仍未 wire；`qagent-episode` 内嵌了临时 trajectory 子集。
- InfoHub: `info-api` 增加 settings/media 只读路由；api golden **45/45** 请求；其余写路由/任务/桌面未做。
- etflab-core: 未变，1012/1012 diff、gate 仅 size 12.1x，未获具体上限。

## 更新（2026-12-20 21:45）

- `rust/app`: 新增 `memory add/edit/delete/approve/reject/export`（store + qagent-memory），53 tests、memory golden **51/51（66 steps）**；新增 4 个离线 app cases；重建后 app replay **11/11、fallback 0/11**。原 Python 11/11 通过。
- `qagent-paper`: REVIEW R1–R9 修复；41 tests、差分 **332/332**、241 断言；R7 畸形状态/真实数据 live 等边界仍在；`paper create/run` 保留 Python fallback。
- `qagent-agent`: REVIEW F1–F11 修复；36 tests、差分 **76/76**；F12 资产路径/真实 paper/episode 适配器/`client.close()` 等未修；paper/episode 成功路径与真实回测差分仍未覆盖。
- `qagent-episode` 独立复审 `rust/qagent-episode/REVIEW.md`: F1–F10（110k 上限按字节 vs 字符、时间戳解析、`QAGENT_EPISODE_SOURCES` 环境变量、export OSError 类、缺失字段/空白、run 选项/流式等）待修；`status/assess` 可保留、export/create/run 需修后再信。
- `qagent-llm` 独立复审 `rust/qagent-llm/REVIEW.md`: P1 包括 SSL_CERT_FILE/私有 CA、重定向跟随、畸形 JSON 文本、UTF-16/BOM、非数组 tool_calls、SSE 坏 UTF-8、URL 端口/空白；待修后接入默认链路。
- InfoHub: `info-api` 新增 state/feedback 写路由，api golden **85/85** 请求；其余写路由/任务/桌面未做。
- etflab-core 未变，size 阻塞未决；trajectory 仍未 wire。

## 更新（2026-12-21 19:25）

- `rust/app-cases`: 新增 22 个稳定离线 case（doctor/chat --plain/ask 参数错误/runs/memory/episode/paper 缺失 ID 等），保留原 11 个字节不变；Rust 与 Python replay 均 **33/33、fallback 0/33**。cargo test 53 passed（42 lib + 11 integration）。
- `qagent-llm`: REVIEW P1 修复后 60 tests（42 lib + golden + 13 loopback + 4 TLS）全过，clippy/fmt 干净；差分扩到 **368/368**（URL 规则、SSL_CERT_FILE/私有 CA、重定向、畸形 JSON、UTF-16/BOM、非数组 tool_calls、SSE 坏字节等）。另修了中断留下的 4 处 clippy 与测试 deprecation。`rust/qagent-llm/FIX-NOTES.md` 记录差异与限制。
- `qagent-agent`: 适配 new llm API（ToolCall/AssistantMessage 原始 Value、loop_tool_calls、assistant_context_message、reasoning Value）；cargo 36 tests（32 lib + golden 76 例 + 3 SQLite 集成）通过；未重跑 REVIEW-2 的探针，G1/G5 等待复审确认。
- `qagent-episode`: 按 REVIEW 修复 F1–F10（110k 字符上限、时间戳、移除 QAGENT_EPISODE_SOURCES 默认替换、导出错误类、缺失字段、casefold、RunOptions 透传）；12 tests、差分 306/306、166 断言；仍未接 create/run。
- `trajectory`: REVIEW-2 的 N1/N2/N9 修复（ISO 16,830 例 0 差异、refresh 覆盖保护、深嵌套 RecursionError）；**gate passed，338/338，held-out 110**；剩余非 JSON 类型 N4–N8 记录为边界；可进入独立复审/接线评估。
- `qagent-agent` 第二次复审 `REVIEW-2.md` 仍列出 G1–G6 残余（tool_calls 形状、畸形计划字段、缺失 alternatives、资产路径、JSON 文案等）；其中 G1/G6 根因在 llm，已随 llm 修复，需重跑复审确认。
- InfoHub: `info-api` 新增 subscriptions/topics 写路由，api golden **125/125**；任务队列/其余写路由/桌面未做。
- etflab-core 未变（1012/1012 diff、仅有 size 阻断）；`expert` bridge gate 阻塞待用户决定。

## 更新（2026-12-21 20:20）

- `rust/app-cases`: 新增 16 个成功路径离线 case（episode status/assess/export 的 active/completed，paper list/status/export/step 的 active/progress/completed）；总数 **49**，Rust 与 Python 均 49/49、fallback 0/49。为录制在 `scripts/record_original.py` 加可选 QAGENT_APP_FIXTURE shim（仅注入数据/时钟/ID 测试 seam，未设置时行为不变）及 `rust/qa-app-fixtures/` 共享合成夹具。backtest/allocation/plan/review/paper-create 的离线 fixture 已跑通但未录成 case：stdout/行一致，SQLite 文件字节不同（Python sqlite3 vs Rust bundled rusqlite），app replay 逐字节比较文件。
- `qagent-agent`: REVIEW-2 的 G1–G7 修复；cargo 38 tests（34 lib + golden 139 例 + 3 集成）、差分 **139/139**。新增 as_of 13 例、畸形计划字段 20 例、alternatives 缺省 2 例、ExpertPaths/close/on_progress/redaction 等。仍余：真实 qagent-episode 适配器、`data_blocked.reason=None`、fee_assumptions、畸形 choices/usage、packaging 资产布局、paper 成功路径 agent 差分。
- `qagent-episode` 第二次复审 `rust/qagent-episode/REVIEW-2.md`: F1/F3/F6/F7/F8 已完全修复；F2/F4/F5/F9/F10 部分修复。残余：parse_when 80 字符上限、时间戳 25/111 形态、bridge call_id 字符串化、`on_progress` 签名不兼容、`search` U+001C–1F、casefold 344 码点、错误文案与 list flat；`status/assess` 可保留，`export` 正常/FileExistsError 可用，`create`/`run` 需先修 G1/G2/G10/G3/G4。
- `qagent-llm` 第二次复审 `rust/qagent-llm/REVIEW-2.md`: 第一轮 P1/P2 主路径已独立验证修复；新 P1 深嵌套 JSON 响应导致 Rust 栈溢出 abort（Python 正常报错）；新 P2：流式 tool_calls index 语义、usage 类型、错误文案、重定向边界、NO_PROXY 语义、SSL_CERT_DIR、raw deflate、close() 后请求、取消时序；已知差异清单已记录，未宣称完全等价。
- InfoHub: `info-api` 新增 `POST /api/jobs/{id}/retry|cancel`、`POST /api/items/{id}/reprocess`；api golden **151/151**；write_routes 4/4、单元 9/9、v1_read 4/4、media_settings 2/2。真实 worker/refresh/import/settings PATCH/桌面未做。
- etflab（另一仓库）: 新建纯 Rust `rust/etflab`（demo/grading/report/csv_source/research/store 内存实现），golden 差分：grading 13/13、report 2/2、csv 16/16、demo snapshot/as_of/校验和与 Python 一致；cargo tests 15 通过，clippy/fmt 干净。SQLite 后端因本机 MSVC `cl` D8050 未接线，`model_chooser` HTTP 与 CLI 未实现；`etflab-core` bridge 仍 size 阻断。

## 更新（2026-12-21 21:35）

- `rust/app-cases`: 新增 4 个 fixture-backed 成功路径 case（`backtest-default-fixture`、`alloc-rebalance-fixture`、`plan-rebalance-fixture`、`review-success-fixture`）；总数 **53**，Rust 与 Python 均 53/53、fallback 0/53；原 49 个 case 字节不变。机制：`QAGENT_HOME=../qhome`（SQLite 移出 cwd，不比较二进制）、`--db-reset`（`scripts/app_db_reset.py`，按 case 的 app-fixture 种入 review DB）、`--db-dump`（`scripts/app_db_dump.py` 输出逻辑表行写入 `.effects` 比较）、normalizer 归一化临时 run 目录。app cargo test 53 passed、clippy/fmt 干净。
- `qagent-llm`（REVIEW-2 修复）：cargo **66 tests**、差分 **532/532**（golden 927,192 B，原 368 例未改）；修深嵌套 JSON abort（深度阈值 2995/2997 + 迭代 drop/clone）、流式 tool_calls index 语义、UTF-16/32 解码错误、usage 类型、retry 数字、重定向 Location/IDNA（部分）、close() 后拒绝请求、嵌套错误与 home 归一化。仍余：`%2e%2e`/反斜杠重定向路径被 reqwest/url 归一化、NO_PROXY host:port/CIDR/*、SSL_CERT_DIR、raw deflate、取消时序、非字符串 model 在 agent 侧转字符串。
- `qagent-episode`（REVIEW-2 修复）：G1–G7/G10 修复；13 tests（1 ignored）、差分 **397/397**、236 断言；G8/G9 未改，真实 agent+EpisodeBridge 假模型端到端未跑，`episode create/run` 未接 app。
- `qagent-agent`: 新增 paper 成功路径 9 例 + G3 残余 11 例；差分 **159/159**，cargo **38 tests**（34 lib + golden 159 + 3 集成）。
- InfoHub: 新增 `POST /api/refresh`、`POST /api/import`、`PATCH /api/settings`；api golden **197/197**（21 个测试函数）；任务消费者/迁移/桌面未做。
- etflab（另一仓库）: SQLite 后端接通（rusqlite bundled，需 MSVC vcvars + `--release`，debug profile D8050 是 cc 的 -Z7 问题）；`cargo test --release` **16 passed**；Python 已有 `existing-lab.sqlite3` 只读历史/replay 验证通过（372de OK、84efe error）；`code_id()` 改为 Rust 源码指纹，旧 run 需显式 legacy engine；CLI 与 `model_chooser` 仍未实现。

## 更新（2026-12-21 22:20）

- `rust/app-cases`: 新增 8 个 case（`paper-create-default-fixture`、runs list/show 种子、memory list/pending/state/export 种子、memory delete 种子）；总数 **61**，Rust 与 Python 均 61/61、fallback 0/61；原 53 个字节不变；app cargo 53 tests、clippy/fmt 干净，重建后复跑 61/61。`episode create` 未加（app 未接该命令、fixture 需 66-session warmup 历史，且原实现 uuid4/时间随机）。
- `qagent-llm`: 72 tests（48 lib + golden + 18 loopback + 5 TLS）、差分 **545/545**；修 NO_PROXY host:port/CIDR/* 语义、SSL_CERT_DIR 哈希目录、raw deflate、取消时序可选精确模式、非字符串 model 的 model_value、嵌套 error/Retry-After。仍余：`%2e%2e`/反斜杠原样重定向路径（reqwest/url 归一化，需要自写 raw HTTP）、Windows 注册表代理、默认取消时序、agent 侧非字符串 model 尚未接 model_value；深配置/home fixtures 去随机路径。
- `qagent-episode-e2e`: 两次子 agent 均因服务 503 中断，未产出代码；真实 `run_research + EpisodeBridge + ScriptedModelClient` 端到端仍未跑，episode REVIEW-2 的 G8/G9 未修。
- `qagent-data` 第二轮复审 `rust/qagent-data/REVIEW-2.md`（复审 agent 503 前已写完报告）：D1–D18 主体已修（GBK 穷举 24,201 输入 0 差异、allocation/screen 端到端一致）；新发现：research 空对象 `"data":{}` 页、pandas `to_json(double_precision=10)` 舍入/量级、公告/新闻字段类型、D15 日历类型、Sina 日历 malformed payload（61/721 日期差异、122 状态差异）等；不建议现在把 qagent-data 当唯一生产默认。
- InfoHub: `info-api` 新增 `Worker`（queued→running→succeeded/failed/interrupted 状态机、取消标志、停止恢复、逻辑 job/条目写回）；`cargo test` 通过，单元 9 + api_golden 1(197/197) + media_settings 2 + v1_read 4 + worker 4 + write_routes 5 = 25 个测试函数；真实抓取/抽取/AI handler 未接，`INFO_HUB_STUB_WORKER=1` 占位。
- etflab: CLI 已实现（手写 argparse 兼容，7 子命令：demo/import/import-csv/replay/history/score/run 基线），18 个 CLI golden 场景通过（stdout/stderr/exit/文件/SQLite 逻辑行/model 请求体）；`model_chooser` 支持回环 HTTP（endpoint 校验、API key、30s、禁重定向、64KiB、payload 逐字节），HTTPS 传输未实现；`cargo test --release` 20 tests 通过。

## 更新（2026-12-21 23:15）

- **agent↔episode 端到端跑通**：新建 `rust/qagent-integration`（独立测试 crate）实现 `EpisodeAgentBridge`/`AgentRunnerBackend`；用真实 `qagent_agent::run_research` + `ScriptedModelClient` 驱动 6 个决策日 + 1 次复盘，7 次 agent 运行全部 completed，生成 6 步、买卖/加仓/持有/减仓/退出/等待、review/review_generation、assessment `closed_trade_episode`/`lifecycle_complete`、0 gaps、`countable_model_episode=false`、`pending_human`；`qagent-integration` 1 test 通过（~3.4s），clippy/fmt clean。episode G8/G9 修复（缺 symbol list flat、非对象 program_result），回归 13 tests（1 ignored）、差分 **401/401**、240 断言。适配器尚未接 app；e2e 用 MemoryStore+文件型 episode 存储，不是真实 SQLite/真实数据源/真实 LLM/SSE。
- `qagent-data` REVIEW-2 修复：54 tests、差分 **92/92**（原 70 例未改）；修 research 页形状/空对象、pandas `to_json(double_precision=10)` 平局/量级、公告/新闻字段类型与 columns/codes、fund 混合日期、全角行情数值、13/12 位时间戳、`_time` 形式、`format_quotes_for_llm` 空 market_date 等。仍余：D15 `get_calendar` 类型边界、DailyFrame f64（整型 JSON 10 vs 10.0）、Sina 日历 malformed fuzz、少数日期形式与已知网络/known-diff；未做 live 探测。
- InfoHub: 真实 `refresh`/`process` handler 接入：`SafeHttpClient`（公共 IP 校验/首地址固定/重定向≤5/大小与总超时/取消检查点）、RSS2/Atom 最小解析、feed_content/plain_text 入库、content_key 去重、process 正文抽取与旧正文保留、`SummaryProvider`/视频占位；35 个测试函数通过（单元 14、api_golden 1（197/197）、handlers 5、media 2、v1_read 4、worker 4、write_routes 5）；默认启动真实 worker，`INFO_HUB_WORKER=0` 关闭。未做 gzip、AI 模型调用/预算、FTS、视频/ASR、优雅停机，未对真实公网联调。
- etflab: `rust/etflab` 实现 HTTPS（rustls+ring+webpki-roots+SSL_CERT_FILE）、本地自签 TLS golden 5 场景、CLI 40 个场景（help/invalid choice/unknown opt/--db/--write-input 冲突/export 冲突/CSV 逃逸/缺文件等）；`cargo test --release` **21 tests** 通过；HTTPS 仅本地自签 CA 验证，未读 Windows 证书库/企业代理根、无 mTLS/chunked/gzip/HTTP 代理。
- `qagent-llm`: 74 tests、差分 **545/545**；实现 HTTP hop 的 `%2e%2e`/反斜杠原样路径（HTTPS raw-path 仍走 reqwest）、Windows 注册表代理回退（无 env 代理时）；剩余：HTTPS raw-path、SOCKS、ProxyOverride、write/pool 超时等。
- `rust/app`: 53 tests、clippy/fmt clean；重建后 app replay **61/61、fallback 0/61**（本轮只验证，未新增 case）。

## 更新（2026-12-22 01:35）

- `rust/app` episode 接线 WIP：`episode create`（参数完整、DataClientProvider+create_episode_with_id、run 记录）与 `episode run ID --steps N [--stream] [--continue-after-partial]`（真实 run_research + EpisodeAgentBridge + SQLite Store）已接入；新增 `episode-create-fixture` app case 通过（总 **62**，replay **62/62、fallback 0/62**）。`episode-run-fixture` 曾录制但在 effects 中因 `memory_exports` 路径的 normalizer/wildcard 不匹配失败，已移除该 case；create/run 的负向路径（N1 复盘未保存）仍与 Python 不一致，**不可宣布 create/run 完成**。app tests 53 passed，clippy/fmt 干净。
- `qagent-episode` REVIEW-3：G1、G3–G5、G7–G10、F1/F6/F7/F8 实证修复；G2 仅部分（N2 偏移冒号长度 `+8:00`/`+08:0` 等 12 种误收、N3 分数秒后空格/Z 误收、N4 冷门合法形态仍拒）；**N1 [P1]** `EpisodeBridge::render_run` 接收不可变 `&failures`，episode 追加的“复盘未保存/未成决策”缺口传不回 agent，导致 Rust 返回 completed 而 Python partial；N5 app 接线 WIP；N6 golden 在 autocrlf 下 CRLF 敏感。e2e 真实走 run_research 但只 happy path，使用 MemoryStore。
- InfoHub: `info-api` 新增 `OpenAiSummaryProvider`（OpenAI-compatible、12000 字符输入/600 tokens、每 UTC 日 20 次预算、UTC 日计数、无自动重试、`validate_summary` 引文校验、key 只进 Authorization 头）、`SafeHttpClient` gzip opt-in（双上限/坏包/br）、ctrl-c 优雅停机；39 个测试函数（单元 14、ai_summary 4、api_golden 197/197、handlers 5、media 2、v1_read 4、worker 4、write_routes 5）。无真实公网/付费模型、无 keyring、视频/ASR/FTS 未接。
- `qagent-data`: 55 tests、差分 **99/99**；新增 `get_calendar_index` 表达 Python DatetimeIndex（非零点/时区/epoch ns），`HistoryFrame.integer_columns` 让整型历史 JSON 输出 int，补 `YYYY/M/D`、basic datetime、小时-only、comma 小数、55 个 Unicode Nd 等；D15 strict `get_calendar` 仍保留类型边界，Sina 日历 malformed fuzz 未做，`DailyFrame` 本体仍 f64。
- etflab: `rust/etflab` 实现 chunked 响应、gzip 按 Python 原语义不解压（UTF-8 解码失败→UnicodeDecodeError）、JSON 错误类对齐、Windows 系统证书库（rustls-native-certs，空时回退 webpki-roots）、TLS 未信任 CA 文案；CLI golden 40→**45** 场景（含 chunked/大/chunked/代理绕过/证书）；`cargo test --release` **21 tests** 通过；HTTPS 代理/CONNECT/no_proxy/代理认证未实现。
- `qagent-llm` 第三次独立复审未完成（子 agent 服务 503，没有 REVIEW-3.md 或改动）。

## 更新（2026-12-22 02:15）

- `rust/app` / episode 接线：`episode-run-fixture` 已重新加入并通过（effects 仅对 run result 的 `memory_exports` 临时 home 前缀归一为 `{HOME}`、working_memory.updated_at 归一为 `{TS}`，其余字段仍逐字节比较）；app cases **63**，Rust 与 Python 均 **63/63、fallback 0/63**；app 53 tests、clippy/fmt 干净。新增 `episode-create-fixture`、`episode-run-fixture` happy path；app 级负向 case（复盘未提交、零步决策、review 轮、`--continue-from-partial` 等）未加。
- `qagent-episode` REVIEW-3 N1/N2/N3 修复：agent `EpisodeBridge::render_run` 的 failures 改为 `&mut Vec<String>`，episode 的复盘缺口回传 agent，未提交复盘时 `status=partial`、errors/assessment 与 Python 一致；`qagent-integration` 新增负向 e2e（仅回文本不 submit_review）**2 tests**（happy+负向）；N2 偏移冒号段、N3 分数秒空格/Z 拒绝对齐；episode 差分 **445/445**（57 场景、284 断言）、13 tests（1 ignored）；agent 回归 38 tests、159/159 差分。N4 与 N5–N10 未处理。
- `qagent-data`: Sina 日历 malformed fuzz 重写解码器，本仓库确定性 721 payload 变异集下 status/date/detail 差异均 **0/0**（REVIEW-2 私有变异集非同一集合）；差分 **103/103**、55 tests；Unicode Nd 与 pandas 侧拒绝修正；`DailyFrame` 整型进 snapshot 仅给出方案 A（把 `HistoryFrame.integer_columns` 穿透到 allocation snapshot，计算仍 f64），未实施；月名/2 位年/格式推断未做。
- InfoHub: 核对原实现无 FTS5/MATCH，本批实现的是 `index_content` 的 `content_fingerprint`/`duplicate_of_id` 精确+近似重复组与递归重索引，接到 `ProcessHandler` 内容更新事务；原 Python oracle 3 case/16 步一致；info-api 41 个测试函数通过、197/197 golden。
- `qagent-paper` 第二轮复审 `rust/qagent-paper/REVIEW-2.md`: 首轮 R1–R9 声明项已复核；新发现 **F1 [P1]** 裸 NaN/Infinity token 预处理被判无效（含 Python 非有限令牌状态被判 `unavailable or invalid`）、**F2 [P1]** `\u0001__DSH_PY_NAN__\u0001` 合法字符串被还原成 NaN 导致 step/agent paper 模式失败、**F3 [P1/P2]** `Dec::add_window` 指数差>4096 错误、**F4 [P2]** runner 对 `generation.get("run_id")` 的短路求值不等价、F5 clean 失败文本、F6/F7 边界；不建议把 paper 模式接为默认。
- `qagent-llm` 第三次独立复审再次因 503 未产出（连续两次），仍缺 REVIEW-3。

## 更新（2026-12-22 02:45）

- `qagent-paper`: REVIEW-2 F1–F5 修复——手写 Python-JSON 解析器删除带内哨兵、合法字符串不再被还原为 NaN、裸 NaN/Infinity token 可载入并报错；`Dec::add_window` 大指数差修正；runner 短路求值对齐；clean 序列化使用 CPython 默认分隔符。46 tests、332/332 差分、golden 未变。未重跑外部极端 fuzz（探针旧 exe）、正溢出 `decimal.Overflow` 未建模、agent 共享 state 字节未对拍。
- `rust/app` / episode 覆盖：新增 3 个 app 级负向/边界 case（`episode-run-review-text-only`、`episode-run-zero-decision-text-only`、`episode-create-invalid-cash`），总数 **66**，Rust 与 Python 均 66/66、fallback 0/66；app 53 tests、clippy/fmt 干净。覆盖复盘未提交→partial（N1）、零步决策→partial、非法 initial_cash；`--stream`、`--continue-after-partial`、成功提交 review、价格/指标不可用、模型错误仍无 app case。
- `qagent-data`: 方案 A 落地——`HistoryFrame.integer_columns` 穿透到 allocation `_snapshot`（计算仍 f64），新增 `alloc_integer_history` e2e 差分逐字节一致；月名（Jan 2 2024 等）与 2 位年 dateutil 规则；**108/108** 差分、55 tests；backtest 测试字面量补 `integer_columns`；同 Series 首元素定格式推断未做，`HistoryFrame::rows()` 仍 f64。
- InfoHub: 新增实例锁（OS 文件锁）、schema `user_version` 迁移与升级前备份/回滚/幂等、备份/恢复库与 `info-backup` CLI；`reliability` 4/4，共 **46** 个测试函数、197/197 golden；未移植空库 create_all（main 要求已有 DB），未做真实双进程锁/运行中备份 CLI 实测、原 172 项全量/桌面未做。
- `qagent-llm` 第三次复审 `rust/qagent-llm/REVIEW-3.md`：常规修复大体对，但新 raw-path 分支缺代理（P1-1）与 gzip 解码（P1-2）；P1-3 agent 默认链路仍未接 `model_value`/`cancel_after_chunk`；P2 深嵌套阈值依赖栈帧、宿主 NO_PROXY `[::1]` 差异（差分删代理隐藏）、SSL_CERT_DIR 未校验 subject hash。
- 纯 Rust lift 审计 `rust/LIFT-BLOCKERS.md`：`obligations --check` 仍有 **687** 项 block `app lift`（681 uncovered + 6 family blocker）；in-scope 555（export 172、error-path 320、flag 50、command 8、env 5），out-of-scope 126（tui/feishu/scripts/Node 启动器等）；粗估 obligations 收口 3–6 人日 + 移除 fallback/argparse 4–7 人日 + 打包 1–2 人日 + 复审债 2–4 人日，合计约 9–16 人日并依赖用户 waiver/attest 决定。

## 更新（2026-12-22 17:45）

- `rust/app` / paper：`paper run ID --steps N` 已接 Rust（`AppPaperBackend` 经 `qagent_paper::runner` + `qagent_agent::run_research(paper_session_id)`，使用真实 SQLite/paper mode 工具，fixture 脚本化模型）；新增 `paper-run-fixture` app case，总数 **67**，Rust 与 Python 均 67/67、fallback 0/67；app 53 tests、clippy/fmt 干净。未加 `--steps>1`/hold/partial/缺 session 等 app 级 case；生产真实 client/model 未测。
- `qagent-agent`: P1-3 修复——`RunOptions.model_value`/`with_model_value` 把原始 JSON model 传给请求/probe，默认 client 改 `resolve_client_config`+`client_from_config(ClientOptions)`（CA/proxy/超时/重定向/`cancel_after_chunk` 透传），错误分类修正（token 已置位但 ReadTimeout 仍按失败 partial）；差分 **166/166**、cargo **43 tests**（34 lib + golden + 3 integration + 5 `llm_wiring_test`）、clippy/fmt clean。默认 `cancel_after_chunk` 仍 None/false（及时取消）；CA/proxy 仅 loopback/缺失 CA 验证。
- `qagent-paper`: 正溢出 `decimal.Overflow` 建模（粘性溢出、CLI `错误: Overflow`、step try 内溢出失败不泄异常）；外部 3,358 极端 Decimal fuzz 重建重跑 **mismatches=0 / overflow_untrapped=0**（F3 全过）；49 tests、332/332 差分、golden 未变。F7 agent paper 共享 state 字节对拍未闭合（agent-driver 删除临时 home 的副作用；F6 结构严格拒绝未变）。
- `qagent-data`: Series 首元素格式推断（`%Y/%m/%d`/`%Y-%m-%d`/`%Y%m%d` + 月名/basic，后续不匹配时按 pandas 原文报错），新增 5 差分 case；**113/113**、55 tests、下游 backtest 31/paper 34/episode 13+1 ignored；带时区/ISO `T`+tz/周日期/月名+时间等推断未建模。
- InfoHub: 空库 `create_all`（六表/8 索引/约束/trigger/FK）与 keyring（`SecretStore`/`MemorySecretStore`/`SystemSecretStore` 基于 keyring 3 Windows 原生）接入；settings PATCH/Clears 语义、env key 不可覆盖、回滚/tmp 禁用；`reliability` 5/5、`keyring_settings` 3/3、共 **50** 个测试函数、197/197 golden。真实 Windows Credential Manager/空目录启动/双进程锁/备份 CLI 未实跑进程。
- `qagent-llm` 修复 P1-1/P1-2 的子 agent 再次因 503 中断，无代码产出；REVIEW-3 的 raw-path 代理绕过/gzip 问题仍在。

## 更新（2026-12-22 18:20）

- `rust/app` / 覆盖：新增 3 个 app case（`paper-run-steps2-fixture`、`episode-run-review-success`、`episode-run-continue-after-partial`），总数 **70**，Rust/Python 均 70/70、fallback 0/70；app 53 tests、clippy/fmt 干净。`episode run --stream` 跳过（FakeClient/record_original 缺流式 seam）。`scripts/app_db_reset.py` 修正 `episode_seed` 优先按状态文件自身 `episode_id` 落盘。
- `qagent-llm` P1-1/P1-2 修复：raw-path hop 也做代理选择——无代理/NO_PROXY 直连 raw 请求；HTTP 代理发 absolute-form 请求并支持 Proxy-Authorization（userinfo percent-decode）与 origin Authorization；https/socks 代理回退 reqwest（路径仍可能归一）。raw 响应/错误体/流式体按 httpx 规则解码 gzip/deflate（首编码、多解码器/大小上限/错误映射）。`NO_PROXY=localhost:8080` host:port 匹配修正。**77 tests**、差分 **545/545**。仍余：深嵌套固定阈值非自适应、SSL_CERT_DIR subject-hash 校验、bracketed IPv6 NO_PROXY、HTTPS raw-path、raw 响应整包缓冲、SOCKS/ProxyOverride。
- `qagent-paper` F7 闭合：agent paper 共享 state 在 9/9 场景 byte-exact（`agent-driver` 仅加测试用 `keep_home` 开关）；49 tests、332/332 差分。
- `qagent-agent` REVIEW-3：P1-3 接线独立验证通过（model_value、CA/proxy/cancel_after_chunk、错误分类）；新发现 **G8 [P1]** 默认客户端构造失败时 Rust `final_redactor` 未注入 QAGENT_CONFIG 的 apiKey，report/durable 输出可能泄露 key（Python 会先 setdefault 再脱敏）；**G9 [P2]** paper 非字符串 model audit_context 不一致；**G10** on_progress panic 打 stderr、`check_progress!` 缺在主流 request 后、压缩 tokens panic 行为不同；**G11** env NO_PROXY。报告建议 `ask`/`chat` 修 G8 前不宜默认。
- `qagent-data` REVIEW-3：基线 113/113、55 tests、fuzz 721 0/0/0、GBK 24,201 0 差异（独立扫描差异 78→25）；新 **P0 回归**：混型 K 线（OHLC float+Volume int）整型列输出 `100` vs Python `100.0`，allocation `_snapshot`/hash 实测不同（需 5 列全 int 才输出 int）；`pandas_json_float` 465 例中 8 个 tie 平局不同；`pandas_numeric_column` 对 Unicode Nd 字符串回归为 12.0（Python null）；独立 721 fuzz 1 状态差异（含 `"` payload JS 返回 undefined）。不建议无条件设为默认。
- InfoHub 真实进程 E2E：空目录启动建库/六表/锁、第二实例拒绝、运行时备份拒绝、停机后备份/恢复、恢复后读回、CTRL_BREAK 优雅停机 rc=0；真实 Windows Credential Manager 往返与进程重启 configured 持久化；修复 2 个真实 bug（`jobs` INSERT 缺 `ai_calls_count` 致 import 503、ctrl_break 未处理）。真实 keyring 测试标记 ignored 可显式跑；50 默认测试 + 197/197 golden；真实 worker 跨进程/原 172/桌面仍待做。

## 更新（2026-12-22 21:20）

- `rust/app` CLI 广度：新增 `--help/-h`（root + 11 子命令 + 嵌套 actions，34 个 argparse help 屏幕由原 parser 生成静态表，任意位置/嵌套/非法 flag 后/`--` 后与取值缺值回退规则）与 `doctor --online`（配置报告 + 真实 `client_from_env` 校验/`probe_tools(capability_probe)`，fixture 注入 ScriptedModelClient）；新增 7 个 app case（`help-root`、`help-paper-create`、`help-doctor`、`doctor-online-fixture`、`doctor-online-probe-fail-fixture`、`doctor-online-missing-config`、`doctor-online-bad-url`），总数 **77**，Rust/Python 均 77/77、fallback 0/77；app **57 tests**、clippy/fmt 干净。仍余：COLUMNS/TTY 宽度差异、未知顶层命令/argparse usage-error 回退、`--` 之后 help 等边界回退、真实线上 probe。
- `qagent-agent` REVIEW-3 G8/G9/G10 修复：G8 客户端构造前按 `LLM_API_KEY` 未设置时注入 config apiKey 到 redactor（坏 URL/端口/CA 失败报告/落库不含明文）；G9 `paper_context.model` 保留原始 Value，非字符串 model 在 paper_step audit 校验按 Python 报 `Invalid trusted paper audit context`（partial 不推进）；G10 `on_progress` panic 静默（自定义 hook 线程局部抑制，无 stderr）、流式事件发送即检查、主流 `request` emit 后补 `check_progress!`、压缩 `tokens` panic 回退 extractive+warning。差分 **175/175**（166→175）、golden 12,359,071 B；cargo 35 lib + golden + 3 integration + 5 llm_wiring 全过，clippy/fmt clean。修了差分断言自身的路径错误（warnings 在 `working_memory` 顶层非 summary 内）。
- `qagent-data` REVIEW-3 P0 修复：混型历史（5 列非全 int）统一 float 投影（`history_mixed_int_volume`、`alloc_integer_history_mixed` snapshot_id 与 Python 一致 `f685720c…`）；`pandas_json_float` 8 个 tie 值修正（ujson short-follow 随机残余仍在）；`pandas_numeric_column` Unicode Nd 字符串→null（research raw）；日历负 width 语义修正（含 `"`/`\` payload wrapper 两路径对齐）。差分 **119/119**（+6）、55 tests、下游 backtest 31/paper 36/episode 13+1 ignored；`REVIEW-3-FIXES.md` 新增。
- InfoHub 真实 worker 跨进程 E2E（本地 loopback RSS + OpenAI mock）：refresh→4 process、摘要引文校验、invalid_ai_result/ai_unknown 与显式 retry、慢 AI 取消不被晚到成功覆盖、20 次预算、优雅退出 rc=0、key 不泄漏全过。修复：本地测试 URL 被严格校验拦截（新增 `INFO_HUB_ALLOW_LOCAL_HTTP=1` seam，默认关闭）；AI key 从启动时静态捕获改为 summarize 时动态 `effective_ai_key()`。197 golden/50 默认测试全过；真实公网/付费模型/视频 ASR/原 172 回归/桌面 E2E 仍待做。
- `qagent-llm` REVIEW-4：P1-1/P1-2 已独立验证真实对齐且无新 P1 回归；建议**有条件**作为默认链路（附已知差异清单，不宣称完全等价）。仍余 P2：HTTPS raw-path 被 reqwest 归一化、深嵌套阈值固定、`SSL_CERT_DIR` 未校验 subject hash、`NO_PROXY=[::1]` 行为差、叠加 `Content-Encoding` 只解首个、raw 错误体先截断 4MiB 再解压。

## 更新（2026-12-22 22:20）

- **`rust/app` fallback 收口**：`chat` 无 `--plain` 与裸 `qagent`（默认 chat）现在 Rust 走 plain 循环（管道 stdin 与 Python 逐字节一致；TTY 同样 plain、不启动 Textual TUI，已写 `DECISIONS.md` ADR-008 为有意偏差）。`episode run --stream` 稳定 fixture seam 完成：Python `FakeClient` 增 `FakeStream`（真实 `agent.streamed_message` SSE 累积），Rust fixture `model_responses` 支持 `stream.{events,message,chunks}` → `ScriptedResponse::Stream`。新增 4 case（`chat-no-plain-help-exit`、`chat-default-empty-help-exit`、`chat-no-plain-ask`、`episode-run-stream-fixture`），总数 **81**，Rust/Python 均 81/81、fallback 0/81；app **57 tests**、clippy/fmt 干净；旧 77 case 字节不变。
- `qagent-llm` P2 修复：`SSL_CERT_DIR` subject-hash 校验（自写 SHA-1/DER/X509_NAME_canon，与 OpenSSL 3.5.5 对 8 组证书一致；fixture CA `2bf68920` 接受、`deadbeef.0` 拒绝）；叠加 `Content-Encoding` 按 httpx 逆序全解、多成员 gzip；raw 错误体先完整解码再截断 4MiB；**83 tests**、545/545 差分。剩余：HTTPS raw-path（reqwest 归一化，已文档化）、深嵌套固定阈值、`NO_PROXY=[::1]`、SOCKS 等。
- `qagent-agent` REVIEW-4：G8/G9/G10 三项修复独立验证真实生效（30/30 新探针一致、stderr 0）；新发现 H1 `expert._url` 比 Python `urlsplit` 严格（`:99999`/`:abc`/空格域名 Python 接受、Rust 报无效）、H2 framework 章节边界对 No/Nl 数字处理差异、H3 宿主 NO_PROXY `[::1]`、H4 `qagent-integration` 仍待独立复审/episode 级差分。建议 ask/chat --plain/paper run 可继续默认，episode run 先补审 bridge。
- `qagent-data` REVIEW-4：四个 P0 修复确认生效（混型 e2e、8 个 tie、Nd→null、扩展 1,391 payload 含 `"`/`\`/NUL 0/0/0；独立 228 差异 78→14 均 known-diff）。新差异：Series 格式盲区 8/26（`January 2, 2024`、`Jan. 2 2024`、`02/01/2024`、RFC 日期）、`get_calendar_index` 7/20（含纳秒 ISO 截成微秒）、`pandas_json_float` 随机平局 27/4,090（0.66%）、AK 空 dict-of-lists `KeyError`。建议正常 provider 形状下 shadow/带回退接入。
- `qagent-episode` REVIEW-3 剩余：N4 时间戳（小写 z 分隔、basic 周日期/基本时间 2–6 位截断、`:FF` 第 4 段）、G9 畸形形状（非对象/非 list 字段按 Python 异常）、N6 golden CRLF 归一、`py_eq` 大整数精确比较、50MB 写前拒绝、WinError 映射；差分 **502/502**（59 场景）、14 tests（1 ignored）；`qagent-integration` 新增零步决策负向 e2e → **3 tests**。N5 app 接线/app-case、N7 真实 SQLite/owned client/SSE、N10 安装态资源布局仍余。
- InfoHub：`TEST-MAP.md`（原 13 文件 105 test 函数、含参数化约 172：75 backend + 30 MCP 对照 Rust 测试/API/gap）；新增 14 个默认测试（gaps 9、handlers 2、worker 1、keyring 1、reliability 1），**64 默认测试 +1 ignored**、197/197 golden；未发现新生产 bug；剩余 video/ASR/子进程守卫、MCP、DNS deadline、settings staging-write、daily preference API、真实 HTTPS/桌面。

## 更新（2026-12-22 23:20）

- `rust/app` argparse 错误兼容层：新增 `units/argparse.rs` 在 clap 前处理根/嵌套未知命令、非法 choice、缺必选、多余位置参数/未知 flag、取指选项缺值、flag 内联值 `ignored explicit argument`、非法 int/float、错误先于 help、`--` 后 help/`--` 作为 extras、`--help=x`；usage 取自已生成 help 屏，输出 `usage...` + `qagent ...: error: ...`、exit 2。新增 8 个 case，总数 **89**；Rust/Python 均 89/89、fallback 0/89；argparse 矩阵 142 形态逐字节 142/142 一致（139 Rust 认领，3 回退：`plan --ca abc`/`plan --ca`/`backtest --sym x` 缩写）。app **61 tests**、clippy/fmt 干净；旧 81 case 字节不变。剩余回退：长选项缩写、`-hx` 类附着 help、短选项簇、Python 特有数值写法、合法 `--` 位置参数执行形态、非 UTF-8 argv、`COLUMNS` 宽度。
- `qagent-data` REVIEW-4 修复：Series 推断支持全月名（含时间/逗号）、`Jan.`、美式 `02/01/2024`→2024-02-01、RFC2822、`%z` 及 tz/naive、月名+时间错配文案；`get_calendar_index` 走同一规范化 + Series 推断（9 位纳秒保留、混合格式/偏移报错）；AK 空 dict-of-lists 保留列名（fast/research 空结果成功）；17 新 case → 差分 **136/136**、55 tests，下游 backtest 31/paper 36/episode 14+1 ignored。`pandas_json_float` 随机平局量化：4,008 值 12 差异（0.30%）/REVIEW 集 0.66%，全部 11–12 位尾数平局，未移植 ujson dtoa，列为 known-diff（新增 `REVIEW-4-FIXES.md`）。
- `qagent-agent` REVIEW-4 H1/H2 修复：H1 `expert._url` 改按 CPython `urlsplit` 宽松语义（去 `\t\r\n`、宽松 scheme、netloc 截止、非法端口/空格域名接受、不平衡 `[` 报 `Invalid IPv6 URL`）；H2 framework 章节边界改 `^\d+\.`（Unicode Nd 匹配、No/Nl 不截断）。差分 **181/181**（+6）、44 tests、clippy/fmt clean；H3 `NO_PROXY=[::1]`、G5 安装态资产布局、episode bridge 真实差分仍余。
- `qagent-episode` REVIEW-4：N1–N4 实证修复（281 时间戳形态 0 分歧），G9/py_eq/50MB/WinError/N6 均落地，app create/run 8 case 对齐；新发现 R1 fixture `FIXED_UUIDS` 为进程级全局 Mutex（并发/异常可串号或残留）、R2 81-case replay 不在 `cargo test`（外部 harness）、R3 真实 DataClient/owned OpenAI/SSE/release 资源布局未验证、R4–R9 边界。建议 episode create/run 可设 CLI 默认 Rust 路径（fixture/离线证据充分，非生产等价）。
- InfoHub：修 2 个真实 bug——`ai_disabled` 动态 stat 改为 `Arc<AtomicBool>` 与 staging/回滚缓存一致；损坏/缺字段 settings.json 增加校验并报原启动错误；新增 staging 写失败/恢复 marker、损坏 settings、daily preference API、worker 取消/重启恢复、慢 header deadline 等 7 个默认测试 → **71 默认测试 + 1 ignored**、197/197 golden。DNS 超时/取消/慢 header 可取消 socket、video/ASR、MCP、桌面仍余。
- etflab：`rust/etflab` 实现 Python urllib 环境代理——`HTTP_PROXY`/`HTTPS_PROXY`/`NO_PROXY`（host/port/domain/`*`/小写优先/空值 pop/`REQUEST_METHOD` 丢大写 HTTP_PROXY）、HTTP 代理绝对 URI + Proxy-Authorization、HTTPS CONNECT 隧道、代理错误类（HTTPError/URLError/RemoteDisconnected/Tunnel connection failed）、Python 3.12 `ALL_PROXY` 收集但不生效的对齐；新增 11 个 CLI golden（45→**56**）、3 单测；release 测试 **24**（lib 16 + golden 7 + cli 1）。未读 Windows 注册表代理、https:// 代理/socks/407 重试、公网实测未做。

## 更新（2026-12-23 00:35）

- `rust/app` argparse 继续收口：新增 `pynum.rs`（Python `int`/`float`：空白、下划线、全角/阿拉伯/天城数字、inf/nan、浮点语法）；`argparse.rs` 支持唯一前缀缩写（`plan --ca`、`backtest --sym`、`--onl`/`--hel`、歧义错误原文）、附着 help（`-hx`、`-h=x`）、`--` 后位置参数执行（`runs show -- --help`、`memory state -- --help`、`review -- id`、`ask -- --help` 等）。新增 8 case → 总数 **97**；Rust/Python 均 97/97、fallback 0/97；app **63 tests**（52 unit + 11 integration）、clippy/fmt 干净。仍回退：`paper` 的 `--` 位置形态（3 个 probe 形态）、未映射 Unicode 数学数字块/超出 i64 的 int 选项/非 UTF-8 argv；`plan --cash 1_0` 等仅验证 argparse 转换未离线执行联网；静态 80 列 help/usage。
- `qagent-agent`：G5 打包资产布局——移除 `ExpertPaths` 的 `CARGO_MANIFEST_DIR` 兜底，解析顺序 env → exe/cwd 上溯 `resources/qagent/{OPPORTUNITY_FRAMEWORK.md,knowledge/}` 或源码树 → exe 旁；新增 `package_layout_test` 2 例（临时安装目录 marker 资产加载/缺资源 FileNotFoundError）。H1 残余（前导 C0/空格、`//[::1`、括号 IPv6/host 校验与原文案）；`make_context` 缺 `home`/`phase` 顺序对齐（KeyError home/phase）。差分 **185/185**（+4）、**48 tests**（37 lib + golden + 3 integration + 5 llm_wiring + 2 package_layout）；资产清单写入 PORT-NOTES，app/安装器尚未打包 `resources/qagent`。另将 `run_research` 改为：调用线程无 Tokio runtime 时在当前线程 block_on（有 runtime 才 scoped 线程），以保留 episode thread-local fixture UUID；app replay 恢复 97/97。
- `qagent-episode` REVIEW-4 R1/R9/R3：fixture UUID 序列改 thread-local + RAII `UuidSequenceGuard`/`scoped_uuid_sequence`（`run_episode` 自动清理；并发/panic 不串号）；新增 3 个错误面 e2e（伪造引用、early outcome 工具失败、同 run 重复决策）；`qagent-integration` 新增真实 SQLite `store::Store` + 6 日决策/复盘 e2e。episode 15 tests（1 ignored）、差分 502/502；integration **7 tests**。
- etflab：注册表代理回退（HKCU Internet Settings ProxyEnable/ProxyServer/ProxyOverride，`getproxies_registry`/`proxy_bypass` 对齐）；`https://` 代理按 Python 实测（http 目标 TLS-to-proxy、https 目标明文 CONNECT）；Windows env 名大写归一修复 env 优先级；差分 `proxy_registry` + 6 新 CLI golden（56→**62**）；release **28 tests**（lib 19 + golden 7 + cli 62 场景 + proxy_registry 1）。仍未做注册表生效走代理 CLI golden、socks、混合代理二次代理 quirk。
- **InfoHub 桌面端接通 Rust 后端并实测通过**：`rss/scripts/start-dev.ps1` 增 `-Backend auto|rust|python`（默认 auto 找 `info-api.exe` 用 Rust，找不到回退 Python 并警告），Rust 启动 `info-api.exe --port`，token/data 仅 env，日志重定向，health 等 `api_version=1`，退出清理；MCP publish 仅 Python 路径（Rust 下警告跳过）。`integration-smoke.mjs` 支持 `INFO_HUB_BACKEND=rust` + 本地 RSS fixture + 设置页保存检查；实测 `-BackendOnly -Backend rust` 启动/401/锁/清理，以及 **Vite dev + Playwright Chromium + Rust 后端桌面 smoke 通过**（refresh 2 条、processed、已读/喜欢持久化、离线事件、820px 无溢出、重启保留、任务页、设置保存，6 checks、5 截图，`paid_api_calls=0`；产物 `rss/.artifacts/integration-1797956765419/`）。Vite/esbuild 之前失败是 rss 目录外来 AppContainer ACE 导致，已按 ACL 流程移除并留备份/回滚脚本。info-api **71 默认测试 + 1 ignored**、197/197 golden；未运行真 Tauri/WebView2 原生窗口，未重跑 Python 后端启动，视频/ASR/MCP/公网/付费模型仍余。
- GitHub 核查（`rust/GITHUB-SYNC-REPORT.md`）：**无 merge 被踢/PR 关闭/revert/force-push/删分支证据**；唯一 PR #1 已合并且 merge commit `5285a2c` 只在 `main`，默认分支 `feat/research-agent-mvp`（`77100c4`）不含它；`feat/rust-port` 23 提交已推（`51e5752`）。已 `git fetch origin`（`origin/main=5285a2c`，本地 `main` 未动）。Windows CI 修复两处：`test_list_and_export_actual_item_count` 8.3 短路径比较、`qagent --help` 在 cp1252 下 UnicodeEncodeError（`cli.main` reconfigure UTF-8）；CI run 51112127371 **Ubuntu + Windows 双绿**（自 `77100c4` 起首次）。
- `app-agent-episode` 本轮 TIMEOUT 无产出：R2 replay 脚本/文档、paper 边界 case 未做；`episode-run --stream` 等既有 97 case 保持。

## 更新（2026-12-23 01:30）

- `rust/app`: `paper` 的 `--` 位置形态收口（`paper status -- ID`、`paper export [--limit N] -- ID`；`--` 后 `-` 开头 ID 输出 `错误: Invalid paper session ID`）；新增 4 个 app case → 总数 **101**，Rust/Python 均 **101/101、fallback 0/101**，app 63 tests、clippy/fmt 干净；6 个 `paper --` 尾部/step/run 形态仍回退（Python 输出一致）。新增 `scripts/replay-app-cases.ps1`（自动定位 rust-anything/cargo、构建 debug exe、Rust replay、`-Python` 双跑）并实测 **101/101、fallback 0.0%**。剩余回退：6 个 paper `--` 形态、未映射 Unicode 数字块/超 i64 int/非 UTF-8 argv、复杂 Python repr 错误值、静态 80 列 help/usage。
- **纯 Rust 安装态打包**：新增 `scripts/package-rust.ps1` 与 `rust/PACKAGING.md`；生成 `dist/rust/qagent/`（7 文件 17,911,454 B：release `qagent.exe` 17,563,648 B + `resources/qagent/{OPPORTUNITY_FRAMEWORK.md,knowledge/{expert_protocol.json,historical_cases.json,episode_pilot_sources.json}}` + MANIFEST/VERIFY）。在仓库外临时安装目录、空 cwd、清 env、fallback 日志 0 字节下验证 **11 项全 PASS**：`--help`、`doctor` 离线、`ask` fixture、`episode run --steps 1` fixture（协议来自包内资源）；删除 `expert_protocol.json` 负例 exit1 且无源码回退；`episode_pilot_sources.json` 存在合法。仅安装态覆盖这 4 类命令；包内无 Python，未移植 CLI 形态不可用（本次均原生）；无 zip/签名/交叉编译。
- InfoHub 桌面验收：`npm run typecheck` 通过、`npm test` **35 tests/4 files** 通过、`npm run build` 需 `TEMP/TMP` 指向工作区（系统 `%TEMP%` 删除被沙箱拒）后成功并重建 dist；`src-tauri` 在线 `cargo check`/`cargo build` 成功产出 `info-hub-desktop.exe`（12.8MB；离线缺 tauri 稀疏缓存）。原生窗口当前会话因无交互桌面窗口站失败（Tauri panic `Failed to setup app: 拒绝访问 (os error 5)` / WebView2 `0x8000FFFF`；notepad 也无窗口），需在真实登录桌面复跑。info-api **71 默认 + 1 ignored**、197/197 golden 不回归。
- obligations 计划 `rust/OBLIGATIONS-PLAN.md`：`obligations --check` **686 block**（680 uncovered：error-path 350、export 249、flag 66、env 8、command 7 + 6 family）；in-scope 549、out-of-scope 131；已实测 `rust/obligations-bindings.toml` 仅 `[[bind]]`（`obligation`/`cases`/`reason`，case 引用 `cli:`/`http:`/`unit:`）；计划含 25–35 新增 app case 清单（8 正向 + 17–25 负向）、bindings、waive/attest 草案（**均需用户批准，未执行**）；生成 `rust/OBLIGATIONS.json`/`OBLIGATIONS.evidence.json` 快照。粗估 4–6 人日 + 用户评审。
- `qagent-paper` REVIEW-3（`rust/qagent-paper/REVIEW-3.md`）：F1–F7/Overflow 全部复验成立（3,358 fuzz 0 不一致、F7 12/12 行为与共享 state 字节一致）；新 N1 孤立 surrogate/错误文本、N2 `_execute` 末次 fee/notional 缺 `ensure_finite`；建议 list/status/step/export、agent paper、app paper run 可默认，`paper create` 真实数据源与真实模型/联网暂不切默认。

## 更新（2026-12-23 02:05）

- `qagent-paper` REVIEW-3 N1/N2 收尾：N2 `_execute` 累计 fees/notional 写前 `ensure_finite`（crafted 非有限 account 不再被字符串化 `Infinity`；`overflow_fees_notional_guard_matches_python`）；N1 修 `{"a":1.}`/`1e`/`-NaN`/`\u12` 截断/BOM 错误文本与位置（外部 `fuzz_json.py` valid 33/invalid 41，仅剩 4 个孤立 surrogate known-diff：Python UTF-8 输出报 `UnicodeEncodeError`，Rust 规范化为 U+FFFD）；U+2028/U+2029 输出保持原字符、differential 改为只按 LF 切行。**53 tests**、差分 332/332、golden 未变。
- 安装态打包验证扩展：`scripts/package-rust.ps1` 的仓库外重定位验证从 4 类命令扩到 **15 条命令形态**（+allocation、plan、backtest、paper create/run/list、episode create/status/export/assess），`VERIFY.txt` **31 PASS / 0 FAIL**、每项 fallback 0 字节；`dist/rust/qagent/` 7 文件 17,914,646 B（exe sha256 `112a55e3…46bc`）。因 `.in` 无种子 DB 未纳入 review-success/memory/runs 的 seeded case；默认 TEMP 清理失败由脚本用工作区 TEMP 规避。
- InfoHub 按 TEST-MAP 续补 **+12 默认测试**（→ **83 默认 + 1 ignored**，197/197 golden、info-core 22 项全过）：legacy summary 无 details 保留/可搜索、daily interstitial 拦截与反馈幂等/撤销、settings 清空/回滚 4 边缘、worker 未知 `repaired`/`daily` 任务类型明确拒绝、refresh 缺 subscription/process 缺 item、excerpt 抓取取消保留旧正文、URL 安全表单矩阵；TEST-MAP §6.2 增加纯行为映射。未发现新生产 bug。剩余 video/ASR 9 项、MCP 30 项、network_deadline 3 项、真实 Tauri 窗口/公网/付费模型/原 172 全量。
- `qagent-episode` REVIEW-5：R1（thread-local+RAII/clear-on-exit）、R3（真实 SQLite 7-run e2e）、R9（forged/early-outcome/duplicate decide）与 app 18 个 episode case 均核验通过；新 **R1-1 [P2]**：调用方已有 tokio runtime 时 `qagent-agent` 仍走 scoped 新线程，thread-local fixture UUID 不继承（`#[tokio::test]`/async 调用未覆盖）；R3-1 安装态 `episode create` DefaultArchive 未实跑、R3-2 真实数据/owned client 未测、R9-1 仅 integration 适配器、R10 需在 PORT-NOTES 写明 `run_research` 线程亲和契约；R2/R4–R9 残余。建议 episode create/run/status/export/assess 可设 CLI 默认 Rust 路径，但不宣称生产等价。
- 子 agent `app-cases-expand-2`（补 8 个正向 fixture case）与 `port-trajectory`（obligations 展开/绑定草案）本轮均因 API `400 INVALID_REQUEST` 中断无产出；101-case 与 obligations 计划保持上轮状态，待重试或手工补。

## 更新（2026-12-23 02:35）

- 上一轮 400 中断的子 agent 实际已落盘部分成果，已由 lead 核验/整合：
  - `qagent-episode` R1-1 修复：`EpisodeBridge` 增 `thread_local_snapshot`/`install_thread_local` 默认钩子；`run_research` 在已有 Tokio runtime 的 scoped 线程分支捕获/重装 bridge 线程状态；`qagent-integration::EpisodeAgentBridge` 实现 episode UUID 队列传递。lead 将队列改为 `Arc<Mutex<VecDeque>>` 共享（`snapshot_uuid_sequence` 不 drain；worker guard 只清 worker slot），支持 runtime 下多步 `run_episode` 连续消费；`qagent-episode` **16 tests**（8 lib + 7 + golden，1 ignored）、integration 7、agent **48 tests**、app replay **101/101**；R10 线程亲和性契约已写入两个 PORT-NOTES。
  - `app-cases-expand-2` 已准备 5 个 fixture 与 seam（`ask-plain-reply.json`、`chat-file.json`、`memory-write.json`、`episode-create-options.json`、`episode-source-packet.json`；`app_db_reset.py` 支持 `mem-` 种子；`record_original.py` FakeResponse.read 接受 amt 参数），但 8 个正向 case 尚未录制；app-cases 仍 101。
  - `port-trajectory` 已写出 `rust/OBLIGATIONS-PROPOSAL.md`（58 KB：131 out-of-scope exact id + 73 in-scope 常量 + 8 Feishu Store 方法 + 36 error-path 候选 + 6 family attest 草案；全部需用户批准）与 `rust/obligations-bindings.proposed.toml`（15 条已核实绑定示例，未激活）；预计全部批准并应用后 uncovered 680→417。
- `infohub-rust-start` 本轮 400 无产出；InfoHub 保持 83 默认+1 ignored、197/197 golden。

## 更新（2026-12-23 03:25）

- `rust/app-cases` 101 → **109**：新增 8 个正向 P case（`memory-add-fixture`、`memory-edit-fixture`、`ask-fixture`、`chat-file-fixture`、`backtest-options-fixture`、`episode-create-options-fixture`、`paper-create-options-fixture`、`plan-fees-fixture`），旧 101 case 字节不变；Rust/Python 均 **109/109、fallback 0/109**（`scripts/replay-app-cases.ps1 -Python`）。`backtest-options` 验证 `--initial-cash/--rebalance/--top-k`；`episode-create-options` 验证 `--symbols/--source-packet`；`paper-create-options` 新增 `paper-create-options.json`（10 ETF × 66 日 Tencent hfqday fixture）验证 `--initial-cash/--source tencent`；`plan-fees` 验证 `--fee-bps/--min-fee`；`chat-file` 验证 `--file/--no-thinking`。新增 normalizer `chars: 消息 \d+ 字符`（绝对路径长度差异）；`record_original.py` 同时 patch `qagent.paper_data.urlopen` 以离线录制 tencent。未做：N 负向 case、`--lookback`、`ask --file`/`read_material`、非默认费率。
- `qagent-agent` 新增 `runtime_thread_hop_carries_bridge_thread_state`：现有 Tokio runtime 内调用 `run_research` 验证 bridge snapshot 在 caller 捕获、worker 安装、token 在 worker drop 一次；lib 37→38，crate 合计 **49 tests**。app replay 109/109、episode 16 tests、integration 7 tests 通过。
- obligations 刷新（109 cases）：`--check` 现 **677 uncovered + 6 family = 683 block**（8 正向 case 自动关闭 3 条）；`OBLIGATIONS.json`/`OBLIGATIONS.evidence.json` 已按 109-case 快照重写；`OBLIGATIONS-PROPOSAL.md` 顶部注明快照更新；`obligations-bindings.proposed.toml` 15 条仍为未激活草案。

## 更新（2026-12-23 04:00）

- `rust/app-cases` 109 → **125**：新增 16 个负向 N case（backtest invalid symbols×3/start-after-end/invalid-cash-zero/insufficient-warmup；episode create bad dates/bad symbols/bad source-packet、run steps-zero；paper create bad cash/bad date/tencent error；memory export bad snapshot/add invalid category；ask invalid portfolio extra），全部 `wild: []`，DB effects 录制；旧 109 case 字节不变；Rust/Python 均 **125/125、fallback 0/125**（已复跑）。另 5 个已通过但受 16 上限未合并的候选留待下轮：`backtest-short-evaluation`、`episode-run-steps-too-many`、`paper-step-missing`、`memory-export-legacy-no-state`、`chat-invalid-portfolio-quantity`。未录原因：`episode run --steps abc`、`paper step --action bogus`、`--source-packet` 不存在/非法 JSON 在 Rust 侧会回退 Python（破坏 fallback 0）；`ask --file` 未授权需带 tool_call 的模型 fixture。
- obligations：负向 exit≠0 case 不自动匹配，`--check` 仍 **677 uncovered + 6 family = 683 block**；`OBLIGATIONS.json`/`OBLIGATIONS.evidence.json` 已按 125-case 刷新；提案顶部更新说明，新增负向 case 可供显式 `[[bind]]`。`port-trajectory` 在临时副本验证 proposed bindings：**15/15 被接受、无 validation error**，uncovered **677→662**、block **683→668**，差集恰为 15 个 id；证据见 `OBLIGATIONS-PROPOSAL.md` §8；提示 `unit:rust/planning:254` 行号与 parent-command 语义项需审阅，应用前须重跑 `--evidence --write`。
- InfoHub 原后端基线：用 `.venv` + `.venv-mcp` site-packages + `server` 运行 `pytest tests -q` **172 passed / 0 failed / 0 skipped（46.2s）**；纯 `.venv` 为 161 passed / 7 failed / 4 skipped（7 失败为 `server/app/data/editorial-v1.tsv` 受目录 ACL `WinError 5`；`diagnose-windows-sandbox-acl` 报 REPAIR_REFUSED，未改 ACL）；MCP-only 80 passed。无需 Redis/外部服务/联网。`start-dev.ps1 -BackendOnly -Backend python` 实测 ready 4.61s、未认证 health 401、停止后端口/进程清理正常（`%TEMP%` 下 uvicorn 写 media 受沙箱限制，需工作区内 DataDir）；`-Backend rust` ready 6.57s、401、正常清理。记录进 `rss/rust/PORT-NOTES.md`、`DECISIONS.md` §27、`MAP.md` 阶段 18。

## 更新（2026-12-23 04:30）

- `rust/app-cases` 125 → **134**：合并 5 个待录负向（`backtest-short-evaluation`、`episode-run-steps-too-many`、`paper-step-missing`、`memory-export-legacy-no-state`、`chat-invalid-portfolio-quantity`）+ 4 个新 case（`episode-create-default-sources`：不传 `--source-packet` 走 `episode_pilot_sources.json`，snapshot `d76867cf…`；`episode-run-forged-reference`、`episode-run-early-outcome` 均为 exit1/partial 且 Python/Rust tool log/step/run/report 全等；`ask-file-fixture`：`ask --file evidence.md` exit0，覆盖 `ask/--file` 正向）。旧 125 case 字节不变；Rust/Python 均 **134/134、fallback 0/134**。`ask --file` 的 `read_material` tool 仍未触发（需 fixture 支持 `{WORKDIR}` 占位）。
- `port-trajectory` 扩展并验证 proposed bindings：**15 → 102 条**（50 flag + 4 command + 27 CLI error + 6 unit error + 15 export），覆盖 67 个 case；在 134-case 快照临时副本实测 **102/102 被接受、无 validation error**，uncovered **677→575**、block **683→581**（差集恰为 102 个 id）；`OBLIGATIONS-PROPOSAL.md` 扩至 1133 行/93KB（新增 §9 证据/排除项/剩余/风险）。审阅点：4 条 parent-command 用子命令绑定、`episode-run-continue-after-partial` 的 `--continue-after-partial` flag 证据为 argv、unit 行号随 `cases.jsonl` 变化、export 为静态调用链证明。真实仓库仍无 active bindings、无 waive/attest。
- 安装态 R3-1 完成：`scripts/package-rust.ps1` 新增 4 条仓库外重放（`ask-file-fixture`、`episode-create-default-sources`、`episode-run-forged-reference`、`episode-run-early-outcome`）；**39 PASS / 0 FAIL / ALL PASS**（VERIFY 42 行），覆盖 19 条命令形态/场景；`episode create` 默认档案在包内 `resources/qagent/knowledge/episode_pilot_sources.json` 真实读取并复现 snapshot `d76867cf…`；`dist/rust/qagent/` 7 文件 17,925,523 B（exe sha256 `abf0b267…d83f`）。agent 回归差分 185/185；当前 agent 测试 49（38 lib + golden + 3 + 5 + 2）。

## 更新（2026-12-23 04:50）

- **InfoHub MCP 第一步落地**：新增 `rss/rust/MCP-PORT-PLAN.md`（原 `infohub_mcp` ~33KB：MCP 方法表、5 只读工具 + source-status resource、客户端路由/2MiB/10s/拒绝重定向/脱敏/错误映射、runtime/vault、80 项测试映射、阶段 1–4 与 3–4 天估算、风险）与纯 std 新 crate `rss/rust/info-mcp`（`src/main.rs` 40KB + `tests/stdio.rs` 25KB，仅依赖 serde_json）：stdio JSON-RPC 2.0、initialize/tools/list/tools/call/resources/list+read/ping/批量/通知、5 只读工具、source-status 资源、loopback HTTP/1.1 客户端（Content-Length/chunked/close、10s、2MiB、3xx 拒绝、Bearer）、固定 5 条只读路由、严格参数校验、Unicode 字符分页、输出上限、token/路径脱敏。`cargo test --offline` **8 passed**（5 单元 + 3 真实子进程 stdio），clippy/fmt clean；真实 `info-api.exe` 空库 E2E：health 200、initialize、tools/list 5、search/list/daily 返回空、stderr 0。未做：runtime/vault 20 项、更多超时/上限/多页/错误测试、真实 info-api 前后 DB 不变自动测试、官方 SDK 互操作、start-dev Rust MCP 发布（仍 Python-only 警告），80/80 未对齐。
- 子 agent `app-agent-episode`（`{WORKDIR}` 占位 + `read_material`/未授权 case）与 `port-trajectory`（批准后 waive/attest 全流程模拟）本轮因 API `400 INVALID_REQUEST` 无产出；app-cases 仍 **134**，`OBLIGATIONS-APPROVAL-SIMULATION.md` 未生成。
- CI：`bf33092` run 51160476331 结论 success；自 `51e5752` 修复起连续 push 均双平台绿。

## 更新（2026-12-23 05:20）

- `rust/app-cases` 134 → **137**：实现 fixture `{WORKDIR}` 占位（`rust/app/src/units/fixture.rs` `substitute_workdir`：对 `model_responses` 中 tool_call `arguments` 做 JSON 转义替换、其它字符串原样替换；`record_original.py` 对称用 `os.getcwd()`）；新增 `ask-file-read-material`（`read_material` 正向读取 `{WORKDIR}/evidence.md`、来源 `[S1]/[S2]`、DB tool event）、`ask-file-unauthorized`（未授权 `secret.md` → `Local file was not explicitly authorized with --file`，exit1/partial）、`ask-file-unsupported-type`（`data.csv` → `Only authorized TXT, Markdown and PDF files are supported`）。旧 134 case 字节不变；Rust/Python 均 **137/137、fallback 0/137**；app cargo test **64 passed**（53 unit + 11 集成各命令）、clippy/fmt clean。注意：新增 normalizer `fetched` 会全局匹配 `fetched_at` 值，旧 10 个 `.effects` 中的 `fetched_at` 不再逐字节比较（文件未改、137/137 通过）；如需保留确定性比对需 per-case normalizer。
- `qagent-llm` HTTPS raw-path 实现（REVIEW-4 P2-1）：`raw_hop_target` 支持 `https`，路径含 `%2e`/反斜杠的 HTTPS hop 用自写 TLS HTTP/1.1 请求（原路径原样）；TLS 复用 `SSL_CERT_FILE`/带 subject-hash 的 `SSL_CERT_DIR`/webpki-roots，SNI/主机名/IP SAN 校验；`http://` 代理走 CONNECT（`CONNECT host:port`/Host/Accept/Proxy-Authorization，200 后隧道内 origin-form）+ `NO_PROXY` 直连；对端无 `close_notify` 兼容。新增 2 个 TLS loopback 测试（raw 路径保留、CONNECT/NO_PROXY）；**85 tests**（55 lib + golden + 22 loopback + 7 TLS）、差分 545/545。剩余：`https://` 代理协议下 raw-path 回退 reqwest、raw hop 仅 HTTP/1.1/无 ALPN/无客户端证书、CONNECT 仅 200；深嵌套固定阈值、NO_PROXY `[::1]`、SOCKS 等不变。
- InfoHub `info-mcp` 阶段 2：新增 10 测试（8→**18**：6 单元 + 12 stdio 真实子进程集成）；修复 2 个校验 bug（`q: null` 被当默认空串、日期 `0000-01-01` 被接受）；覆盖 timeout（测试 seam）、2MiB 响应上限、300KB 输出 `output_too_large`、12600 字符 12 页 Unicode 分页重组、404/503/非 JSON/null/123、严格类型零 HTTP、坏端点零请求、JSON-RPC 错误/批量/通知；真实 `info-api` 空库调用前后 API 行与 SQLite 摘要不变自动通过。映射：adapter 59 中 53 covered / 6 partial；runtime 20 + launcher 1 待阶段 3/4（80/80 未达）。
- obligations“批准后”模拟（`rust/OBLIGATIONS-APPROVAL-SIMULATION.md`，73KB）：134-case 副本 `683 block/677 uncovered` → 102 bindings `581` → 248 条 waive（39 组，0 被拒）`333` → 6 family attest `327 uncovered/0 family = 327 block`；账目 743 = matched 66 + bindings 102 + waived 248 + uncovered 327。剩余 327 为 error-path 251 + export 76；建议先补 unit-case 匹配、负向 CLI case、export 调用链绑定，再逐项 waive 内部项；真实仓库未激活任何绑定/waiver/attest（仍 683/677）。
- `app-agent-episode` 再次 400 失败后由 `case-recorder` 完成其任务；`port-trajectory` 完成模拟；`infohub-rust-start`、`qagent-llm-fix2` 正常完成。

## 更新（2026-12-23 05:45）

- `rust/app-cases` 137 → **146**：新增 9 个 app-level episode/paper 错误面——`episode-run-first-buy-single-source`、`episode-run-unobserved-metric`、`episode-run-bad-decision-shape`、`episode-run-research-after-decision`（“本轮决策已执行，新的研究在下一轮进行”）、`episode-run-review-before-result`、`episode-run-review-immutable`（合成 `public_review={}` 占位状态触发 `Saved public review is immutable`，Python/Rust 一致但属人为不一致状态，审阅项）、`episode-create-insufficient-warmup`、`paper-create-calendar-error`、`paper-create-history-error`；旧 137 case 字节不变；Rust/Python 均 **146/146、fallback 0/146**；证据已按 146 刷新，`--check` 仍 677 uncovered + 6 family。
- proposed bindings 第二批：102 → **164 条**（新增 1 条 unit error `trajectory validate_decision→_text` + 61 条 export 调用链：cli 5、agent 17、store 11、data 5、episode 7、episode_runtime 8、memory 6、paper_runner 1、paper_data 1）；在 137-case 副本实测 **164/164 接受**、uncovered **575→513**、block **581→519**；未绑 15 条 export 原因（需 overflow/未用 tool/无调用者等）与未匹配 unit（expert 26、strategy 7、planning 5 等）记录在 `OBLIGATIONS-PROPOSAL.md` §10。若沿用 248 waive + 6 attest，arithmetic 剩余 **265 uncovered（error 250 + export 15）**；真实仓库仍无 active bindings/waivers/attest。
- 安装态 R3-1 续：`scripts/package-rust.ps1` 新增 `ask-file-read-material`、`ask-file-unauthorized`、`ask-file-unsupported-type` 三条安装态重放（`{WORKDIR}` 在 release exe 生效）；**45 PASS / 0 FAIL、VERIFY 48 行**、22 条命令形态/场景；`dist/rust/qagent/` 7 文件 18,069,520 B（exe sha256 `ac9c076c…a594`）。注意 `-SkipBuild` 仅在 release 已按当前源码构建时可用（旧二进制会缺 `{WORKDIR}`）。
- InfoHub `info-mcp` 阶段 3（离线 runtime/vault/发现/身份）：新增 `runtime.rs`/`lib.rs`，可注入 `Vault`（MemoryVault/SystemVault=keyring 3）/`ProcessTable`（Win32 FILETIME 启动时间）、descriptor 校验、env/CLI/descriptor 优先级、publish/revoke 与 LockFileEx；**34 默认测试 + 1 ignored**；映射 runtime 20/20 offline、adapter 58/59（cross-session cursor 1 partial）、launcher 1 pending，总 78 covered + 1 partial + 1 pending。未实测：真实 Windows vault roundtrip（ignored）、存活 PID 启动时间、跨进程锁争用、DACL；阶段 4 launcher/SDK 互操作剩余。

## 更新（2026-12-23 06:10）

- `rust/app-cases` 146 → **158**：新增 12 个 error-path case——portfolio 4（as_of 无时区、重复 symbol、fee_bps 越界、>20 positions；exit1/stderr 精确、DB 无 run）、backtest data 4（zero-volume、out-of-range、missing history、illegal OHLC；failed run）、episode run 4（sell-without-position、reduce-too-much、missing-decision-fields、review-missing-fields；partial + tool error）；旧 146 字节不变；Rust/Python 均 **158/158、fallback 0/158**；证据刷新后 `--check` 仍 677 uncovered+6 family。未录候选（min_fee/row-shape/bad-symbol/negative-quantity/buy-with-position/provider-error 等）留待后续。
- proposed bindings 第三批：164 → **171 条**（+7 error：first-buy-two-sources、decision-then-research、review-before-result、target_weight range、review immutable、66-session warmup、AKShare calendar failure；均在 146-case 副本验证 171/171，uncovered 513→506、block 519→512）。第二次全批准模拟：171 bindings（512 block）→ 248 waive（0 拒绝）→ 264 → 6 attest → **258 uncovered（error 243 + export 15）/0 family/waived 248/attested 6**；账目 743=matched 66+bound 171+waived 248+uncovered 258。`OBLIGATIONS-PROPOSAL.md` §11 与 `OBLIGATIONS-APPROVAL-SIMULATION.md` 已更新；真实仓库仍未激活任何 bindings/waive/attest。
- InfoHub MCP 阶段 4：`info-mcp` 新增 `runtime publish --pid <pid>`/`runtime revoke --session-id <uuid>` CLI（stdout/exit/错误对齐 Python runtime），`start-dev.ps1` 在 Rust 后端下调用它与清理，找不到 MCP 二进制时警告回退；真实 Windows Credential Manager roundtrip **1 passed**；真实 launcher E2E 通过（无 MCP 警告、descriptor 无 token、仅凭 runtime 文件连接 Rust 后端、终止后 descriptor 删除且 vault 账号清除）；info-mcp **35 默认 + 1 ignored**；映射 adapter 58/59 + runtime 20/20 + launcher partial（`mcp-launcher-smoke.py` 故障注入未等价）→ **78 covered + 2 partial**，不宣称 80/80。剩余：launcher 故障注入等价、官方 SDK 握手、跨会话 cursor、跨进程 LockFileEx 争用、DACL、非 Windows。

## 更新（2026-12-23 06:50）

- `rust/app-cases` 158 → **170**：新增 12 个 `ask-knowledge-*` error case（`ask 看看历史案例`，scripted model 调 `get_historical_cases`；`scripts/record_original.py` 新增 `QAGENT_KNOWLEDGE_DIR` seam，仅当进程 env 存在时把 `qagent.expert.KNOWLEDGE/PROTOCOL_PATH/CASES_PATH` patch 到 `.in/knowledge/`；12 条分别触发 bad-json、bad-version、too-large、duplicate-source-id、source-url-invalid、duplicate-case-id、provenance-invalid、evidence-count-invalid、unregistered-source、evidence-precision-invalid、decision-time-naive、symbols-invalid；exit1、stderr 空、错误在 stdout 未完成事项 + `.effects` tool event）；旧 158 case 字节不变；Python 与 Rust replay 均 **170/170、fallback 0/170**，lead 独立复跑 Rust 170/170、exit 0。
- proposed bindings 第五批（170-case 快照）：176 → **188 条**（+12 expert error 绑定；verify 副本 188/188 接受、uncovered **502→490**、block **508→496**、差集恰为 12 新 id）；第四次全批准模拟：baseline 490+6=496 → 248 waive（39 组 0 跳过/0 拒绝）→ 242+6=248 → 6 family attest → **最终 242 uncovered（error 226 + export 15 + env 1）/0 family/waived 248/attested 6 = 242 block**；账目 `744 = matched 66 + bound 188 + waived 248 + uncovered 242`；较第三次 254 → 242（−12）；若用户批准 `env:QAGENT_KNOWLEDGE_DIR` waiver（录制 seam，`scripts/record_original.py:192`，运行期不读）则 241。残余 error 226：episode 62、agent 34、paper 22、materials 21、data 20、store 15、expert 14、episode_runtime 9、paper_data 7、strategy 6、cli 5、planning 5、memory 3、backtest 2、paper_runner 1；export 15 同 §10.5。`OBLIGATIONS-PROPOSAL.md` §13、`OBLIGATIONS-APPROVAL-SIMULATION.md` 第四次模拟已更新；真实仓库仍无 active bindings/waive/attest（`--check` 仍 **684 block = 678 uncovered + 6 family**，ledger 744；`OBLIGATIONS*.json` 诊断已按 170-case 刷新）。
- InfoHub MCP 阶段 4b/4c：官方 Python MCP SDK 黑盒 `rss/rust/info-mcp/tests/mcp_sdk_blackbox.py` 实际通过（initialize 2025-06-18、5 工具、read_resource、真实 info-api、stderr 0）；新增 `src/launcher.rs`（`CleanupOps` 注入 + `cleanup_owned` 与 `scripts/mcp-launcher-smoke.py::cleanup_owned` 逐段对齐：每步独立尝试、异常只记类型名、descendants/descriptor/vault fallback、日志脱敏、report 同名字段）与 `tests/launcher_cleanup.rs` 2 项 multi-fault 等价测试；补跨进程 LockFileEx 争用（父进程持锁 + 独立 info-mcp 子进程 publish 等 ~3s → exit1 `runtime_unavailable`，解锁后成功/清理）；`info-mcp` **44 默认 + 1 ignored**（5 lib + 6 main + 2 launcher_cleanup + 14 runtime + 2 runtime_cli + 15 stdio）；映射 **80/80 covered（Rust 等价口径）**：adapter 59/59、runtime 20/20、launcher 1/1；回归 info-api 83 默认 + 1 ignored、197/197 golden、原 Python 后端 172/172、SDK 黑盒 exit 0。诚实限制：`cleanup_owned` 未接入 PowerShell 实际清理主流程（实际仍 `info-mcp runtime revoke` + `taskkill`），PowerShell 层 multi-fault 未注入；descriptor owner/DACL、两个并发 publish 写者、非 Windows、video/ASR、真实桌面/公网未测；详见 `rss/rust/MCP-PORT-PLAN.md` §10–§11。

## 更新（2026-12-23 07:35）

- `rust/app-cases` 170 → **184**：新增 14 个 `ask-knowledge-*` expert error case，覆盖 `expert.py` 其余 14 条 raise（证据 URL/发布时间不一致、证据记录无效、案例或来源 ID 无效、来源记录数量无效、来源记录无效×2（dict 值/list 项分支）、研究资料文本无效、研究资料列表无效、`_time…无效`×2（nonstring/from exc）、`_url` 首个 raise、案例数量无效、案例记录无效）；同文案分支按输入形态区分源码行（dict/list、int/坏 ISO、非字符串/非法 scheme）；旧 170 case 文件字节不变；Python/Rust 均 **184/184、fallback 0/184**，lead 复跑确认；`expert.py` 中 app 可达的 26 个 raise 行全部有触发 case（查询参数守卫已由 unit matched）。
- proposed bindings 第六批（184-case 快照）：188 → **207 条**（+18 error +1 export）：14 expert；materials 2 条既有 case 漏绑（`ask-file-unauthorized`、`ask-file-unsupported-type`）；paper `initial_cash` 漏绑（`paper-create-bad-cash`）；agent `工具不在本轮白名单中` 漏绑（`episode-run-continue-after-partial` + `episode-run-early-outcome` 两 case refs）；`export:src/qagent/materials.py#read_material` ← `ask-file-read-material`。verify 副本 **490→471 uncovered、496→477 block**，19/19 接受、差集 19、无 validation error。第五次全批准模拟（184 cases）：baseline **471+6=477** → 248 waive（39 组，0 跳过/0 拒绝）→ **223+6=229** → 6 family attest → 最终 **223 uncovered（error 208 + export 14 + env 1）/0 family/waived 248/attested 6 = 223 block**；账目 `744 = matched 66 + bound 207 + waived 248 + uncovered 223`；较第四次 242→223（−19）；若用户批准 `env:QAGENT_KNOWLEDGE_DIR` waiver（录制 seam，运行期不读）则 **222**。残余 error 208：episode 62、agent 33、paper 21、data 20、materials 19、store 15、episode_runtime 9、paper_data 7、strategy 6、cli 5、planning 5、memory 3、backtest 2、paper_runner 1；export 14 = agent 5（compress_memory/definition/framework_section/render_action_report/text_schema）+ data 4（get_news/get_research_reports/get_disclosures/screen_etfs）+ memory 2（apply_summary/fallback_summary）+ store 2（Store.get_snapshot/Store.memory_reject）+ episode 1（set_episode_opportunity）。`OBLIGATIONS-PROPOSAL.md` §14、`OBLIGATIONS-APPROVAL-SIMULATION.md` 第五次模拟已更新；真实仓库仍无 active bindings/decisions/waive/attest（`--check` **684 block = 678 uncovered + 6 family**，ledger 744；`OBLIGATIONS*.json` 已按 184-case 刷新）。
- 新增 `rust/OBLIGATIONS-REACHABILITY.md`（只读分析）：以 sim4 残余 226 error 为基线，估算约 **143 可达 / 83 内部/不可达**；指出 19 条零录制可关项（已由第六批执行）与 2 个后续 case 批次设计（第 7 批 materials 本地/PDF、episode source-packet、paper 基本日期/steps、memory/review/seed、backtest/strategy frame；第 8 批 agent validate/stream/dispatch、data/paper_data、episode 决策、action report/framework section）；全可达项关闭后“地板”约 **85–95**（83 internal error + 2 无调用者 export + env 1 + 3 overflow + 2 import 期决策，只能 waive/attest/用户决策）；export 14 关闭路径与新增 fixture seam 需求已逐项列出。

## 更新（2026-12-23 08:00）

- `rust/app-cases` 184 → **203**：新增 19 个 case——materials 6（空/大 .md、加密/空白 PDF、私有/带凭据 URL；`scripts/record_original.py` 新增 fixture-only materials worker seam：把 `python -m qagent.materials <URL>` 子进程改到 `.venv` python + `PYTHONPATH=src`，仅 fixture 生效）、episode create source-packet 6（非对象/重复 ID/缺或坏 available_at/坏 facts/超长 content）+ 倒序日期 1、paper 2（basic ISO 日期命中 paper.py:182 `Dates must use YYYY-MM-DD`；`paper run --steps 0`）、memory 3（`memory reject mem-02` → 仅待确认记忆可以批准或拒绝；`memory reject mem-p1` 成功 + DB 更新；`memory add ""` → 文本须为 1–12000 字符）、review 1（`arch-no-plans` → 该运行没有已留档的行动方案）；`memory approve mem-02` 为幂等成功（非错误），故未录该名；旧 184 case 字节不变；Python/Rust 均 **203/203、fallback 0/203**。
- proposed bindings 第七批（203-case 快照）：207 → **227 条**（+19 error +1 export）：materials 7（含边界项 `read_material:raise ValueError(result["error"])`←两个 URL case，若审阅剔除则 226/204）、episode 7、paper 2（paper.py:182 `~2` 分支 + paper_runner steps）、memory/review 3 error + `export:src/qagent/store.py#Store.memory_reject`←memory-reject-pending。verify 副本 **471→451 uncovered、477→457 block**，20/20 接受、差集 20。第六次全批准模拟（203 cases）：baseline **451+6=457** → 248 waive（39 组 0 跳过/0 拒绝）→ **203+6=209** → 6 family attest → 最终 **203 uncovered（error 189 + export 13 + env 1）/0 family/waived 248/attested 6 = 203 block**；账目 `744 = matched 66 + bound 227 + waived 248 + uncovered 203`；较第五次 223→203（−20）；若批准 `env:QAGENT_KNOWLEDGE_DIR` waiver 则 **202**。残余 error 189：episode 55、agent 33、data 20、paper 20、store 13、materials 12、episode_runtime 9、paper_data 7、strategy 6、cli 5、planning 4、memory 3、backtest 2；export 13 = agent 5（compress_memory/definition/framework_section/render_action_report/text_schema）+ data 4（get_news/get_research_reports/get_disclosures/screen_etfs）+ memory 2（apply_summary/fallback_summary）+ episode 1（set_episode_opportunity）+ store 1（Store.get_snapshot）；env 1。`OBLIGATIONS-PROPOSAL.md` §15、`OBLIGATIONS-APPROVAL-SIMULATION.md` 第六次模拟、`OBLIGATIONS-REACHABILITY.md` 顶部已更新；真实仓库无 active bindings/decisions（`--check` **684 = 678 uncovered + 6 family**，ledger 744；`OBLIGATIONS*.json` 按 203 刷新）。
- 第 8 批 case（agent.validate 8 模板、client_from_env 3、data 工具参数/元数据、框架章节与 action report 两个 export、episode `_validate_decision` 2–3）在 `%TEMP%` staging 录制中，未合并；合并后做第八批绑定 + 第七次模拟。

## 更新（2026-12-23 08:30）

- `rust/app-cases` 203 → **220**：新增 17 个 case——`agent.validate` 8 模板（`run_backtest` symbols 1 项/重复/坏日期、`get_quotes` symbols 字符串/非法代码、`get_disclosures` kind 非法、`screen_etfs` limit 越界、`propose_memory` text 空；scripted tool_calls，错误进 `未完成事项`/effects）、`client_from_env` 3（缺 API_KEY、端口无效、URL 规则；report `## 未知项` bullet）、data 1（`get_disclosures: start must not exceed end`）、export 2（`agent.render_action_report`←ask-action-report 的 action_mode 无 plan 分支，exit1/partial；`agent.framework_section`←ask-framework-section `get_opportunity_framework {"section":"需求"}` exit0）、episode 3（`episode._validate_decision hold/wait must use target_weight=null`←wait+0.0；trajectory `sell requires a complete exit at zero`、`alternatives: invalid or duplicate action` 已 matched 仅再次触达）；旧 203 case 字节不变；Python/Rust 均 **220/220、fallback 0/220**。**新发现真实 mismatch（未入库）**：`ask` + `--portfolio` + scripted `plan_rebalance` 时 Python 输出 `## 建议：按策略调仓`、Rust 输出 `## 建议：等待下次调仓`（report/effects 不同）；待查 Rust `plan_rebalance` 工具路径/持仓数据，修复后可补录该形态。
- proposed bindings 第八批（220-case 快照）：227 → **240 条**（+11 error +2 export；另强化 2 条既有 binding）：validate 7、client_from_env 2、data 1、episode 1、export 2（render_action_report、framework_section）；`number out of range` 与 `LLM_BASE_URL 须为…` 强化；`data.get_disclosures` export 不绑（case 仅到校验即 raise，未走返回；宽口径则 241）。verify 副本 **451→438 uncovered、457→444 block**，13/13 接受、差集 13。第七次全批准模拟（220 cases）：baseline **438+6=444** → 248 waive → **190+6=196** → 6 family attest → 最终 **190 uncovered（error 178 + export 11 + env 1）/0 family/waived 248/attested 6 = 190 block**；账目 `744 = matched 66 + bound 240 + waived 248 + uncovered 190`；较第六次 203→190（−13）；env waiver 后 189；若剔除 `read_material:result["error"]` worker 边界则 191。残余 error 178：episode 54、agent 24、paper 20、data 19、store 13、materials 12、episode_runtime 9、paper_data 7、strategy 6、cli 5、planning 4、memory 3、backtest 2；export 11 = agent 3（compress_memory/definition/text_schema）+ data 4（get_disclosures/get_news/get_research_reports/screen_etfs）+ memory 2（apply_summary/fallback_summary）+ episode 1（set_episode_opportunity）+ store 1（Store.get_snapshot）。`OBLIGATIONS-PROPOSAL.md` §16、`OBLIGATIONS-APPROVAL-SIMULATION.md` 第七次模拟、`OBLIGATIONS-REACHABILITY.md` 顶部已更新；真实仓库仍 **684 block = 678 uncovered + 6 family**（ledger 744，无 active bindings/decisions；`OBLIGATIONS*.json` 按 220 刷新）。
- 新增 `rust/USER-DECISIONS.md`（待用户拍板事项一页：obligations bindings/waive/attest、GitHub 主线、known-diff/边界取舍、推荐）；`rust/LIFT-BLOCKERS.md` 顶部标注 2026-12-22 快照过时；`rust/GITHUB-SYNC-REPORT.md` 更新至 08:30。第 9 批 case（ask 空问题/工具参数过长/update_working_state 空、paper run dispatch 4 类+已完成、paper create 6 类日期/日历/warmup、backtest 5 类参数/日历/warmup、episode create 3 类、episode analyze 越界）在 staging 录制中；并排查 `ask` action-mode + `plan_rebalance` 的 Python/Rust 差异。

## 更新（2026-12-23 09:40）

- `rust/app-cases` 220 → **238**：新增 18 个 case——`ask-tool-args-too-long`（非流式 ask 的 `get_news: 工具参数过长`，agent.py:885）、`ask-working-state-empty`、`paper-run-step-empty-summary`/`-bad-case-ids`/`-historical-future`（dispatch 3 类）、`paper-run-completed`（exit0 no-op：completed 盘 `generated_steps=0`）、`paper-create-reversed-dates`/`-today`/`-short-calendar`/`-no-sessions`/`-weekly-warmup`/`-60-warmup`（6）、`backtest-calendar-uncovered`、`episode-create-calendar-short`/`-no-sessions`/`-hfq-history`（3）、`episode-run-analyze-bad-symbol`、`ask-action-report-plan`（修复后 `plan_rebalance` → `## 建议：按策略调仓`/`plan_ready`，exit0）；旧 220 case 字节不变；Python/Rust 均 **238/238、fallback 0/238**，lead 复跑确认（`%TEMP%\final-replay-238.log`、`replay-report.md`）。
- **修复**：`rust/app/src/units/ask.rs::build_dispatcher` 未把 fixture `now` 注入 `BuiltinDispatcher.planning_now`（Python fixture 会 patch `planning._now`），使 `ask` 里 `plan_rebalance`/`review_plan` 工具用系统时钟 → `needs_input`/`wait` 与 Python 不一致（`ask + --portfolio + plan_rebalance` 原为 Python `## 建议：按策略调仓` vs Rust `## 建议：等待下次调仓`）；已注入 `fixture.market_time()` 并新增单测 `dispatcher_uses_fixture_clock_for_planning_tools`；app 测试 **56 unit + 11 integration**（`56 unit` 含 seam 2 单测）。
- proposed bindings 第九批（238-case 快照）：240 → **256 条**（+16 error；0 新 export；3 强化）：`run_research:工具参数过长` 1、dispatch 4（缺少当前会话状态/虚拟盘决策摘要空/只可引用检索到的案例 ID/案例查询不得越过观察时间）、paper create 6、backtest 日历 1、episode create 3、episode analyze 1；强化 export `agent.render_action_report`（ask-action-report-plan）、`paper_runner.run_session` 与 `paper.status_session`（paper-run-completed）。verify 副本 **438→422 uncovered、444→428 block**，16/16 接受。第八次全批准模拟（238 cases）：baseline **422+6=428** → 248 waive（39 组 0 跳过/0 拒绝）→ **174+6=180** → 6 family attest → 最终 **174 uncovered（error 162 + export 11 + env 1）/0 family/waived 248/attested 6 = 174 block**；账目 `744 = matched 66 + bound 256 + waived 248 + uncovered 174`；较第七次 190→174（−16）；env waiver 后 173；disclosures 宽口径 172；worker 边界剔除 175。残余 error 162：episode 50、agent 19、data 19、paper 14、store 13、materials 12、episode_runtime 9、paper_data 7、strategy 6、cli 5、planning 4、memory 3、backtest 1；export 11 = agent 3（compress_memory/definition/text_schema）+ data 4（get_disclosures/get_news/get_research_reports/screen_etfs）+ memory 2（apply_summary/fallback_summary）+ episode 1（set_episode_opportunity）+ store 1（Store.get_snapshot）；env 1。`OBLIGATIONS-PROPOSAL.md` §17、`OBLIGATIONS-APPROVAL-SIMULATION.md` 第八次模拟、`OBLIGATIONS-REACHABILITY.md` 顶部、`OBLIGATIONS-RESIDUAL-DRAFT.md` 已更新；真实仓库无 active bindings/decisions（`--check` **684 = 678 uncovered + 6 family**，ledger 744；`OBLIGATIONS*.json` 按 238 刷新）。
- 新增 `rust/OBLIGATIONS-RESIDUAL-DRAFT.md`（残余处理草案，只读/待批准）：sim7 基线 190 = **A 可关 75**（A1 14 + A2 50 + A3 11）+ **B 建议 waive 98** + **C 需用户决策 17**；190 个 id 全列、14 条可复制 `obligations waive` 命令草案（待批准未执行）。第 9 批关闭 16 后新基线 **174 = A 59（A2 48 + A3 11）+ B 98 + C 17**；A1 复核修正（`工具参数过长` 可达保留；`缺少 LLM_MODEL`/`虚拟盘已完成 raise`/`虚拟盘缺少训练截止`/`validate_frame`×4/`Price dates` 归 B；`Invalid paper session parameters` 复核可达）。若 A 全关 + B waive + C4 第 10 批关 4 + C3/C5 waive + C1/C2/C6 决策，地板约 **98–115**（保守 111–115）。
- 数据 fixture seam（第 10 批用）：`scripts/record_original.py::fake_call` 增 5 个 API 分支（`stock_info_global_em`/`stock_news_em`→`news`；`stock_individual_notice_report`→`disclosures`；`fund_announcement_report_em`→`fund_disclosures`（缺省回退 `disclosures`）；`stock_research_report_em`→`reports`；行对象用中文列名，时间列字符串、同行同列），`rust/app/src/units/fixture.rs` 增 `Fixture` 字段与 `FixtureAkSource` 7 个 AkCall 全分支（原 `_ => RuntimeError` 兜底删除）+ 2 单测；端到端 Python/Rust 输出逐字节一致（一次 ask 调 5 工具、DB 逻辑行与 tool event 全等）；`screen_etfs` 复用现有 calendar/history/quotes 实测可用；`scripts/record_original.py` 行号 +20 致 `Unknown data API` 等行漂移（已重新 `--evidence --write`：ledger 仍 744、unresolved 63、真实 678/6）。cargo test **56 unit + 11 integration**、clippy/fmt 干净。

## InfoHub/rss 与 etflab

用户确认一并 Rust 化，但当前不先动它们的目录。InfoHub 以 Rust 后端 + `info_core`/信息技能包为目标，React 桌面保留，FastAPI 后端由 Rust 服务替换；etflab 以 Rust 库/CLI 为目标，保留标准库时期的快照与回放语义。它们的单元表在各自 `rust/MAP.md` 建立后再并入同一工作区。

## 待定

- 最终仓库拓扑：qagent 单仓放大三个应用，还是新建统一 monorepo；先不动源码。
- 桌面后端是独立 Rust HTTP 服务还是 Tauri 进程内模块；以保持现有 React API 为准，后续单独评审。
- InfoHub 信息技能包与 qagent 的接线 DTO/crate 边界；见 `docs` 下的重构设计，等两边核心可编译后定。
