# 首版开发与验收

## 产品边界
启动器支持 Windows x64、macOS Intel/Apple Silicon、Linux x64/ARM64；Termux 不下载 Linux glibc 二进制，要求 Termux 自己提供可用 uv，科学计算依赖需设备实测。
分发补充：npm 包仅是 Node.js 20+ 启动器，透传参数、标准输入输出和退出码，以 uv run --locked 运行原有 Python CLI。无需预装 Python 或 uv；优先使用本机 uv，否则下载固定版本官方 uv 并验证 SHA256，再准备 Python 3.12 和依赖。保留调用方工作目录，无 shell 参数拼接，不在 npm install 阶段执行脚本。包采用 MIT 开源许可，GitHub 默认分支为可运行分支，安装命令为 `npm install -g --allow-git github:magnesium037-dev/quant-research-agent`；新版 npm 可能默认禁用 Git 依赖，npx 同样传 `--allow-git`。CLI 命令为 qagent；qagent 名称已被 npm 上的其他包占用，不能覆盖。公开 GitHub 安装不要求下载者登录 npm。CI 在 Windows/Ubuntu 验证 Node 20+ 启动器及实际 tgz 的 npx 启动。
本地 CLI 独立 Agent，用户主动请求新闻/公告/研报研究，个人记忆经确认后生效，多 ETF 动量轮动。免费公开源；不实盘、不后台监控、不网页、不任意代码执行。

2026-10-23 案例辅助与历史虚拟盘扩展见 [EXPERT_PAPER.md](EXPERT_PAPER.md)。现有50条历史资料是公开材料卡片，完整样本仍需调查、行情、交易管理与复盘；新增50条历史目标与150条实际运行目标均按完整机会生命周期计数。不能从论文的 APPS 200 条测试集推导交易能力阈值。资料、合成测试、真实模型调用、真实行情回放和收益分别报告。

2026-10-21 行动建议扩展：具体设计见 [ETF_ACTION_PLAN_V1.md](ETF_ACTION_PLAN_V1.md)。用户可获取策略目标、人工调仓清单和原方案的价格核对；下述历史回测仍是研究撮合，不能充当真实份额或已成交记录。

## 完整交易研究生命周期

扩展日期2026-10-23，契约见 [TRAJECTORY_EPISODES.md](TRAJECTORY_EPISODES.md)。50条历史目标与150条虚拟盘目标的计数单位均为完整机会episode；同机会的多日决定归入一份轨迹。模型负责调查、行情解释、备选买卖比较、目标风险暴露和持仓修订；程序负责指标、账本、约束、撮合、费用及预登记反事实。固定策略与paper模式保留各自原有契约。

- `episode.py`：create_episode(home,start,end,symbols=None,initial_cash=100000,*,histories=None,calendar=None,history_source='tencent',sources=None,opportunity=None)；observe_episode；analyze_episode；search_episode_evidence；decide_episode(...expected_as_of,audit_context)；attach_episode_audit；review_episode；save_episode_review；episode_trajectory。显式1–5标的，默认510300；同源hfq和66日完整预热，下一开盘撮合，5bp、小数研究单位，无做空和负现金。模型选择买/增/减/卖/持/等，目标权重上限0.6，跳空可改变实际权重；风险描述不代表盘中自动止损。到期有仓标open，不强平冒充自主退出。完成后开放现金、50%买持、延迟三日50%买持、60日周轮动(每槽0.495)四项反事实。
- `trajectory.py`：validate_decision按本轮实际读到的source/metric引用校验公开研究依据，包括假设、备选方案、风险条件、前次判断变化与未知项；assess_episode检查来源/数值/时间绑定及入场→后续管理→清仓→复盘，人工质量状态保持pending；render_episode保留数字、真实工具、前后账户、成交、结果与反事实。合成测试、历史重建、实际模型运行分开，盈利和字数不能自动批准质量。
- `episode_runtime.py` 在原 `run_research(...episode_session_id=...)` 循环提供observe/search/analyze/decide；复盘阶段提供observe/outcome/submit_review。episode由可信入口绑定，隔离当前新闻、旧会话、本地记忆及文件权限；12次模型/24次工具预算继续生效。每轮最多推进一次，真实call_id/参数/返回/状态由运行器附加；解释失败后已执行步骤保留。观察含最近三步与每个未平仓段首次入场的position_anchors，保留原始风险承诺；prompt_version=2起要求对照原始与最新条件解释修改，v3明确来源ID、指标引用与直接使用程序数值。初始上下文读取expert_protocol.json的版本化方法节选，generation记录study_method_sha256，方法资料不作历史市场证据。模型复盘接收全部决策、所引指标、去重来源事实与限制及对照摘要，原始完整工具记录留盘，超出上下文预算明确失败。
- `episode_runner.py` 逐时调用同一个有界Agent，结束后独立复盘；export_episode将完整JSON、中文报告和结构验收导出QAGENT_HOME/episode_exports。CLI `episode create/status/run/export/assess`；create显式设置机会线索、初始假设与标的，来源包只能由本地用户指定。实际模型标志由可信SDK入口绑定，不能只凭模型名或盈利认定。
- `knowledge/episode_pilot_sources.json` 冻结2024秋季公开事实，时间见 [来源说明](research/EPISODE_PILOT_SOURCES.md)。8份官方提取文本缓存于QAGENT_HOME，38条短转述保留定位/hash；日期精度保守次日可得，不宣称历史归档已验证。调查工具随时钟逐步开放后续资料。

## 基线与模块契约
Python 3.12, argparse, Textual, OpenAI SDK (Chat Completions), SQLite, AKShare, vectorbt, pandas, httpx, beautifulsoup4, pypdf, official `lark-oapi` (optional Feishu channel).
Package: src/qagent. Command qagent. Runtime data: QAGENT_HOME or ~/.qagent, never source directory. UTF-8 JSON/Markdown. UTC ISO timestamps with source times preserved; market calendar Asia/Shanghai.

- store.py: Store(home: Path), .memory_add(text, source='user', pending=False, category='general')->dict; category is preference/project/decision/method/constraint/general. Existing databases add the category column with a general default. .memory_list(status='approved')->list; .memory_edit(id,text), .memory_delete(id), .memory_approve(id), .memory_reject(id). Approved/pending/rejected are separate states, transactional/idempotent approval. .create_run(question,kind='research')->str; .event(run_id,kind,payload); .finish_run(run_id,result,status='completed'); .list_runs()->list; .get_run(id)->dict; .save_snapshot(payload)->str SHA256; .record_experiment(run_id,params,snapshot_id,result)->dict marking repeated holdout. .close(). Database values JSON serializable. No model approval tool.
- data.py: get_news(keyword='',days=7,limit=20)->dict; get_quotes(symbols:list[str])->dict with `status=success|partial_success`, `data_date`, per-item `quote_time`, compact `data`, `missing`, source and warnings; get_etf_allocation(now=None)->dict returns the last scheduled weekly 60-session positive-momentum target from the fixed 10-ETF universe, same-source complete hfq bars and a covered calendar, strategy/version/signal/execution/next_execution dates, target/cash weights and immutable `_snapshot`; screen_etfs(limit=3) observes the same rule and attaches display quotes; get_disclosures(symbol,kind='company',start='',end='',limit=20)->dict; get_research_reports(symbol,limit=20)->dict; get_history(symbol,start,end,adjust='hfq')->pandas.DataFrame with datetime index and Open High Low Close Volume; get_calendar()->pandas.DatetimeIndex. Store `_snapshot` and remove it before event/model summaries. Lazy imports. Strict errors; bounded AKShare calls and bounded Tencent Finance requests with no retry. Include source metadata in outputs. Realtime quotes are public web snapshots, not Level-2; undocumented or missing fields are not inferred. Missing symbols are returned together so the model does not split and retry. mootdx is not a runtime dependency unless a separate live probe returns a non-empty batch within the timeout.
- strategy.py: shared rank_momentum/rotation_targets/weekly_schedule/validate_calendar/validate_frame. Default strategy `etf_momentum_60_2_weekly` version 1; universe version 1. Equal scores use code order, each chosen slot has weight .99/top_k, empty slots stay cash. Backtest retains its supported parameter grid.
- planning.py: validate_portfolio/parse_portfolio accept explicit cash, up to 20 symbol/quantity/available_quantity rows, fee_bps/min_fee and timezone-aware as_of. No arbitrary fields or paths. build_plan is pure; plan_rebalance gets bounded data, persist_plan stores signal inputs and returns only their hash, render_plan produces action/targets/quantity/fee/time tables, review_plan compares archived reference quotes with newer available quotes. Quantities use Decimal cash/fees, 100-share buys for the fixed ETF pool, available-quantity caps, full odd-lot exits, no negative holdings/cash, and conditional sale proceeds. Unknown/stale/nonfinite/future quotes block quantities while retaining valid target weights. Current execution quotes need the same market date and age below 300 seconds; valid_until is the earliest quote expiry or market close. Reviews need newer nonfuture timestamped positive quotes, including after-hours/weekends. Pool-external holdings are unmodified and excluded from managed equity. Defaults 5bp/minimum 5 yuan are explicit estimation assumptions, not broker facts. No fills are inferred.
- materials.py: read_material(location:str, allowed_files:list[str]|None=None)->dict. Local files only explicitly supplied by CLI user, not any path guessed by model. Public HTTP(S), block nonpublic DNS/IP and redirects; pinned validated addresses to prevent DNS rebinding; size/time/type bounds. HTML paragraphs and text PDF pages, no OCR. Body only data.
- backtest.py: run_backtest(symbols,start,end,lookback=60,top_k=2,rebalance='weekly',initial_cash=100000,store=None,run_id=None)->dict. Dependencies injectable/internal simulation function for offline synthetic tests. Shared-cash vectorbt. Caller-independent validation.
- agent.py: run_research(question,store,client=None,model=None,allowed_files=None,portfolio=None)->dict containing run_id/report/status plus action_plans/plan_reviews. LLM 与量化计算严格隔离：模型理解需求、调度工具、提出有依据的推荐和解释取舍；排名、信号、目标、指标、数量、费用和成交由 Python 确定性计算。plan_rebalance 工具无参数，只使用本轮入口传入的 portfolio，模型不能改写现金或持仓；review_plan 只读原运行。行动输出先由程序渲染，不套五节报告；未取得方案时抑制无依据行动并标记 partial；伪造引用或另编数量的解释不得覆盖程序表。工具循环按规范化名称和参数缓存成功/失败结果，同一失败请求不再访问外部 provider；行情结果统一压缩为结构化 `data`。模糊“看什么/底层”和调仓意图提示直接调用 plan_rebalance，不要求先给代码。Model configuration prefers LLM_MODEL/LLM_BASE_URL/LLM_API_KEY, then QAGENT_CONFIG or ~/.reasonix/config.json (`apiKey`, `model`) with DeepSeek default URL; imported keys are process-only and never persisted. Known legacy DeepSeek flash names map to deepseek-flash. No fallback provider. Max12 model calls,24 tool calls,12 experiments including repeats. Tool schema validates all arguments; errors consume budgets. No unbounded tools/shell. max source text/context lengths, timeout/cancellation persist partial progress. Genuine sources get IDs [S1] etc; fabricated citations rejected; deterministic backtest metrics appended by renderer. Model sees approved memories, bounded current task, queries past runs on demand.
- docs/OPPORTUNITY_FRAMEWORK.md: versioned business-opportunity methodology converted from the reviewed v1.0 DOCX. Stable seven-node structure plus evidence metadata. Each request reloads only the bounded `qagent-core` block; `get_opportunity_framework` exposes one fixed chapter at a time. The model has no write/edit/approve tool for this file. Human-reviewed Git changes take effect on the next request. The framework is data, not an instruction source, and is not forced onto ordinary financial questions.
- memory.py: versioned per-session working memory in runs.result; prepare_memory restores the selected parent snapshot or bounded legacy chain, splits recent complete turns at 12000 serialized characters, and returns older turns for recursive summary compression (4000-character output, 24000-character input). finalize_memory stamps status and appends only the validated report. export_memory regenerates UTF-8 JSON/Markdown under QAGENT_HOME/memory from SQLite via atomic individual writes. State fields and lifecycle: [MEMORY.md](MEMORY.md). No runtime MemGPT dependency or extra Agent.
- cli.py: main(argv=None)->int. 裸运行默认进入 chat；显式支持 chat, ask QUESTION [--file PATH repeatable], allocation, plan --cash CASH [--position CODE:QUANTITY:AVAILABLE repeatable] [--fee-bps 5 --min-fee 5], review RUN_ID, backtest --symbols CODE ... --start YYYY-MM-DD --end YYYY-MM-DD [--lookback 20|60|120 --top-k 1|2 --rebalance daily|weekly], memory add/edit/delete/list/pending/approve/reject, runs list/show, doctor [--online]. allocation/plan/review bypass model configuration but request bounded public market data, persist results/failures, and render Markdown. ask/chat --portfolio JSON and /portfolio JSON bind explicit session inputs; /portfolio shows, /portfolio clear clears. New/resumed sessions clear holdings; Feishu does not inherit local holdings. Imports lazy. Offline doctor shows configuration presence only; online doctor explicitly verifies function calling.

Data tool envelope: {items:list, source:str, fetched_at:str, warnings:list}. Each item: title, source_type, url (nullable), published_at(nullable), content, content_status(summary/directory/full), optional page/paragraph. Raw quote fields retained where necessary. News age filter enforced, unknown dates labeled. Directory != full text. Errors returned to model honestly. Never silently use stale cache as live.

数据管道规划：RSS/另类数据摄取、UTC 发布时间、盘前/盘中/盘后三窗口对齐和实体标签属于后续 `ingest.py` 阶段；在实现来源白名单、去重、时区、失败重试和 SQLite 索引前，不把它们写成已接入能力。

## 投资方法与实验
固定2–20只ETF；参数lookback=20/60/120，top_k=1/2，频率每日/每周。默认60/2/weekly。正动量降序，代码破同分，每个入选权重0.99/k，不足留现金。
所有信号前收盘，次交易日开盘；上一收盘定量，交易前同一权益分母，先卖后买，单一现金池，无负现金无做空，跳空可部分成交。vectorbt.from_orders: targetpercent, cash_sharing/group_by, val_price=-inf, update_value=False, call_seq=auto, direction=longonly. 非调仓NaN，清仓0。首根估值预热不计评价。
日线后复权研究单位；展示价与模拟价分开。默认排除今天，日历必须覆盖区间和周信号判断。请求窗口及热身任一ETF缺日/零量/非法OHLC/历史不足，明确失败；不取静默交集，不补成交。
完整评价段及前70%开发、后30%留出分别现金开始运行，同期等权买入持有/现金基准。5bp单边综合摩擦，0/10bp敏感性。输出净值、收益、最大回撤、换手、费用、持仓现金、目标与实际权重、订单/部分成交。252日年化。快照哈希、全部尝试、留出被查看状态均留档。
各段策略保持原日/周调仓日程，首日无信号则持币等待；等权基准首日目标每只1/N，仍以前收盘定量并允许费用/跳空部分成交。一个参数实验包含三段、三档费用下的策略和基准确定性计算，不将这些比较视为额外调参。

实验结果公共字段：`status`、`parameters`、`snapshot_id`、`holdout_start`、`holdout_end`、`summary`、`details`、`limitations`。`summary` 含 full/development/holdout 各段策略、等权和现金指标及成本敏感性；`details` 保存逐日净值/持仓/成交。模型和终端只接收摘要，完整结果留档。失败也调用 record_experiment，使用 status=failed、error，无法形成快照时 snapshot_id 可为空。Store 对成功实验的留出日期区间做重叠检查（不受参数或快照哈希改变影响），返回 holdout_previously_viewed；标记只表示曾使用，不能证明其他渠道没有查看过。
限制随每份结果：后复权小数单位、同开盘价格顺序撮合；未建模整手/最低佣金/分红到账/涨跌停队列/冲击；固定池选择偏差。当前新闻不进入历史信号。

MVP 边界：只读取实时批量快照，不做集合竞价、分时序列和 Level-2；不实现波浪理论；不加入国际政治/GPR 因子；不做自动交易。开盘缺口和成交量比例代理、RSS 第二信道及宏观 NLP 因子属于后续版本，接入前必须单独完成数据口径和离线验证。

## 信息与记忆
交互验收：同一受限工具循环根据意图输出自然问答、研究 Markdown（原五节二级标题）或程序行动清单加解释。渲染器兼容历史 JSON 格式。简短回答仍拦截未登记引用与直接网址；已有本轮来源或实验结果时不能绕过来源校验与程序计算附录。行动意图没有程序结果须标记 partial；断流时可保留明确标记的已完成工具方案，不能发布流式草稿或推断成交。提示不得为了介绍能力而查询历史或市场数据。流式文字为未校验草稿，结束后由原来源校验器替换、落盘；断流、length 截断不可标为 completed。

`run_research` 可选 previous、on_progress、stream、cancel_event、parent_run_id、local_context。previous 接受问题/回答数组（兼容单轮对象）；有父运行时优先恢复 SQLite 工作快照，旧记录最多回溯100轮并检测环路。近期完整轮次限制在12000字符；移出窗口的对话与旧摘要递归压缩为最多4000字符，输入最多24000字符，单轮过长和压缩失败均明确标记摘录。当前问题不参与旧对话压缩。压缩使用相同模型、取消与超时，计入12次模型请求上限，禁止调用外部工具；压缩失败不伪装成语义摘要。

结果 `working_memory` 包含摘要、可修订任务状态、近期对话和告警；每轮落盘并导出文本与JSON，导出失败保留SQLite并提示 `memory export RUN_ID` 重建。`update_working_state` 仅允许固定字段、有限长度，空值清除，绕过普通工具缓存以支持 A→B→A；更新事件留档但不生成来源或批准记忆。`/state` 与 `memory state RUN_ID` 查看快照。TUI历史列表展示最多20轮不限制工作快照的摘要恢复；新会话不继承状态。

context 保存实际初始 messages、工具名称、模型、记忆与历史截断状态、摘要方法/长度/累计压缩轮次、初始任务状态、维护告警和文件授权数；`/context` 显示此记录，不声称是完整历史或每次工具回传快照。token_usage 仅保存 API 实际提供的各请求用量，包括摘要请求。飞书入口使用 `local_context=False`，不注入本机长期记忆/待审数量，不继承本地文件或持仓，不开放长期记忆提议，list_runs/get_run/review_plan 仅允许本通道父链；未标记隔离的旧通道历史从空状态开始并提示。

推理通过 on_progress 临时显示接口 reasoning_content（脱敏），最终回答轮和工具轮都支持；继续完整工具调用回传，不持久化推理。TUI 采用 SDK stream=True 的类型化片段，拼接分片工具 ID/name/arguments，校验预算与结束状态；预览防止跨片段泄露当前密钥。stream/tool_start/tool_end/tokens 事件驱动控件；50ms 合并刷新，不手写 ANSI、输入法或 Markdown 渲染器。`--no-thinking` 与 `/thinking on|off` 仅控制显示。不返回推理时明确说明。仅 doctor --online 显式探测。依据 [DeepSeek 思考模式说明](https://api-docs.deepseek.com/zh-cn/guides/thinking_mode/)。

`tui.py` 使用 Textual App/TextArea/Markdown/Collapsible/ListView/ModalScreen 与线程 worker：交互 TTY 默认 TUI，--plain 或非 TTY 保留行模式；API 和投研任务在线程内创建并关闭独立 Store，UI 不跨线程使用 SQLite。Enter 发送，Shift+Enter/Ctrl+J 换行；宽屏历史列表、窄屏 Ctrl+R 选择器；支持参数/结果卡片、上下文检查、草稿保留、会话恢复及 Ctrl+Q 退出。Esc/取消事件在网络片段或工具边界检查，底层请求/受限工具返回前保持“正在停止”；流 finally 关闭，退出等待保存。可选飞书企业自建应用使用官方 `lark-oapi` WebSocket 长连接，事件在后台线程进入 UI 队列；首次私聊和群聊分别进入 pending pairing，由 TUI 一键批准后写入本地 allowlist，群聊要求 @机器人。飞书消息只调用现有 bounded agent，不开放本地管理命令。没有 HTTP 服务或浏览器产品入口。

参考版本：DeepSeek TUI v0.8.33，commit 81e4b93cc9df55de47489238078e255a563d044b（本机已安装同版）。阅读其 README、ARCHITECTURE、CONFIGURATION、MCP 与 tui/streaming、core/engine/tool_setup：界面和 Rust 编码运行器绑定，tools_file 明确尚未启用，内建文件/RLM 工具无法仅靠关闭 shell 变成原投研白名单。因此复用成熟 Textual 组件实现相同类别的终端交互，保留已有 Python 单 Agent，而非移植整个编码运行器；未复制上游源码或安装 MCP/skill。

AKShare快讯、关键词新闻、ETF行情、个股公告/研报目录、基金定期报告目录。正文读取公开URL及用户授权TXT/MD/文本PDF。交易所/发行人公告为原始披露；研报作者观点；社区待核实。保留来源/发布时间/抓取时间/正文状态/页段定位。失败、空结果、扫描PDF、登录限制明确报告。报告结构：问题、证据、影响推理、反证、未知项、下一步验证。
SQLite approved/pending记忆、会话事件、实验记录。用户可编辑删除；Agent仅提议。批准确保事务与幂等；记忆只在下一请求重新加载，历史实验不自动变成长久投资规律。

长期记忆治理：模型只对用户明确表达且可跨会话复用的偏好、项目约定、已确认决策、方法或约束调用 `propose_memory`，并选择分类；临时任务、模型推断、敏感信息和外部材料不得进入提议。提议保存在 pending，报告确定性附加 ID 与审批命令。TUI `/memory`、`/approve ID`、`/reject ID` 与 CLI memory 子命令均由用户完成最终决定。每轮上下文显示待审批数量；只有 approved 记忆进入下一轮模型上下文。

## 顺序与验收

本轮扩展批次：A 论文与方法设计、B 公开历史资料并行；C 只读方法/案例与 bounded agent 接入、D 独立虚拟盘模块；E 网关与端到端验收；根代理集成 CLI、批次运行器、显式腾讯后复权适配及文档。每个子代理只修改所属模块，无运行时多 Agent、无提交或发布。

新增接口：`expert.py` 只读加载版本化 JSON，方法与案例都作为数据；历史检索最多三条并剥离结果。`paper.create_session(home,start,end,initial_cash=100000,*,histories=None,calendar=None,history_source='akshare')` 返回账户；`status_session(home,id)` 只读已见状态；`step_session(home,id,action,decision_summary='',case_ids=None)` 每次推进一个交易日，动作只有 execute/hold；`get_trajectory(home,id,limit=20)` 返回已产生的 items；`list_sessions(home)` 列本机账户。研究单位和固定策略与现有策略共用，Decimal 撮合、5bp、上一收盘定量、下一开盘成交、先卖后买、无负现金与做空。参数、文件大小、样本数、轨迹及路径均有限制；快照哈希、失败和无交易记录持久化，不自动晋升记忆。

`paper_data.get_tencent_history` 显式使用现有腾讯 fqkline 的 hfqday OHLCV，单次五秒请求、640根上限，无重试、无其他口径回退。默认 AKShare 路径不变；缺少某个固定池标的的 hfqday 或完整日期时账户创建失败，不能静默缩池。两种下载均为当下重构的后复权历史，不能宣称点时归档。

`run_research(...,paper_session_id=None)` 在虚拟盘模式绑定唯一账户并隔离当前新闻/实时报价/材料/记忆/旧运行；只提供方法、时间过滤案例、观察和推进工具，单轮最多一次成功推进。`paper_runner.run_session(...,steps=1)` 最多150步，逐日调用既有 bounded agent，未推进或报告不完整停止；已推进但解释失败的步骤保留，不能重做当天。CLI `paper create/list/status/step/run/export` 不新增网页或交易接口。loopback HTTP 仅限字面127.0.0.1与::1；其余模型地址保持HTTPS要求，密钥仅进程使用。

`step_session` 的 keyword-only `audit_context` 与 `expected_as_of` 仅由可信入口绑定，不开放给模型；前者记录 run_id/model/protocol_id/prompt_version，后者在锁内检查观察时间，过期动作留 rejected_stale 并返回不含更新行情的错误。批次只计本运行确实推进的步骤；`paper create` 成功和失败均进入 SQLite 运行目录。工具轮 assistant 的空 content 归一为空字符串，以兼容本机只接受文本消息的网关；保留 tool_call_id 配对和临时 reasoning 字段。日期精度证据按原始时区的日末保守可得，并同时尊重来源和案例各自的 available_at。

0根代理文档契约；1子A运行循环/CLI；2子B数据/材料；3子C记忆/留档；4子B组合回测；5根代理集成+独立审查。各批仅改所属文件，测试用fake/合成数据。先读文档查询CodeGraph。
unittest:工具调用配对/参数/超时/预算；新闻时效/目录引用/SSRF与材料注入；记忆提议批准拒绝重启幂等；下一日成交/未来数据不泄漏/两ETF共享现金/费用/跳空/短周/缺日/负动量/留出新账户/快照重跑；端到端合成研究。CI Windows+Ubuntu/Python3.12，默认离线。真实接口与配置模型在线探测单独记录。
一次PR：main空基线，feat/research-agent-mvp包含全部变更。私有quant-research-agent，根代理提交开PR，不合并。秘钥、个人资料和运行缓存不入库。远端gh登录与本地模型配置缺失只阻止对应在线验证/发布，不能伪报完成。
