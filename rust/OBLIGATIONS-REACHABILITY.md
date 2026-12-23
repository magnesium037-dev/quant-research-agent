# Obligations 可达性与后续 case 批次分析（只读分析/提案，未执行）

> **302-case 快照（第 16 批，仅验收）**：+32 条非 obligations 口径 case（paper -- 形态/负 ID/>i64/非 Nd 数值/repr 文案/Unicode Nd/episode run -- 等）；288 bindings 不变，verify 390/396 且 390 id 集合与 12-1 前完全一致（new-only 0 / missing 0）；无新绑定/强化；残余 **142 = A0 + B116 + C26** 与 sim14 口径不变。
> **337-case 复核（2026-12-23 22:40；第 17/18 批 +35）**：288 bindings/390 uncovered/396 block 不变，390 id 集合与 302-case 完全一致；sim 残余 **142 = A0 + B116 + C26** 不变（337-case 副本重跑 142/0/142；账目 744=66+288+248+142）；新增 35 条仅落 argparse/help-list/已绑定 error 行（episode/paper._path/_load、Store.get_run）/ENOENT 无 obligation 行，不产生新绑定、不覆盖此前 678 uncovered；两次全量 `final-replay-337a/b.log` Python 337/337、Rust 337/337、fallback 0（lead 提供）。
> **348-case 复核（2026-12-24 00:30；第 18 批 C10 关闭）**：+9 C10 绑定（288→297）；唯一账本 entries=744、cli_cases=348；verify **390→381 uncovered / 396→387 block**（差集恰 9 C10、new-only 0）；sim **133 = A0 + B116 + C17**（error 125 + export 7 + env 1；waived 248、attested 6、block 133；账目 **744=66+297+248+133**；C10 0；C4/C6/C7/C8 已关）；边界 env→132、worker→134、allocation 严格→135、import2→131；地板 B 全 waive→C17、推荐下界≈116、保守 116–133、C9 暂缓→122–133。实现备注：材料 fixture 辅助最初在 `scripts/record_original.py` 曾产生 30 条 recorder-harness 扫描项，已移至 `rust/app/tests/material_fixture_recorder.py`（tests 不扫描），账本恢复 744；以 744 口径为准。348a/b 全量 Python/Rust 348/348、fallback 0；最终树 348c 由 case-recorder 重跑。
> **更新（第十五批后；最终闭环）**：第六至十四批（§14–§22）累计关闭 19+20+13+16+15+7+4+2+2；第十五批（§23）把最后两条“证据不足”项真正闭环：**A1 `run_research 实验预算耗尽`**（`ask-experiment-budget`：单条 assistant 消息 13 个 `run_backtest`，前 12 个 `arguments.start` 参数校验失败，第 13 个 `experiments_used`=13 > MAX_EXPERIMENTS=12 在 dispatcher 前抛；exit1 partial、stderr 空；effects events 13 / TABLE experiments 空 / runs 1 partial；**复核更正为低成本**，非高成本）与 **C8 `paper.create_session Invalid paper session parameters`**（`paper-create-invalid-calendar-params`：fixture `calendar:[{\"x\":1}]` → Python `pd.to_datetime` TypeError → :209 wrapper；Rust 工作树 `fixture.rs` 允许非字符串 JSON 直通 + `qagent-data/src/client.rs` 按 pandas 抛 `<class 'dict'> is not convertible to datetime, at position 0`（全 bool 列 `dtype bool cannot be converted...`）+ paper provider 映射对齐）；0 export/0 强化。当前 **270 cases、288 bindings、第十四次模拟最终 142（error 134 + export 7 + env 1）**；env waiver →141；worker 边界剔除 →143；allocation 严格剔除 →144；import2 绑定 →140。**最终残余 142 = A0 + B116（B1 18、B2 11、B3 9、B4 8、B5 6、B6 12、B7 13、B8 10、B9 13、B10 16）+ C26（C1 6、C2 2、C3 2、C5 1、C9 6、C10 9）**；**A1/A2/A3 全部归零**；C4/C6/C7/C8 已关闭；Too many redirects 在 B10。`OBLIGATIONS-RESIDUAL-DRAFT.md` 已重写为 **142 最终版**（142/142 id 全列；历史 190→174→159→152→148→146→144→142；第 15 批关闭；§7 独立复核更正：A1 低成本、C1 精确场景、C10 9/9 模块差分映射、C9 三处覆盖缺口、未认领回退形态/known-diff、bridge/lift 事实；16 条 waive 命令）：B 全 waive → **C26**；推荐处理下界≈**116**（仅 B116）；保守 **116–142**；C9+C10 暂缓（6+9=15）→ **131–142**。**第 16 批结论：无低成本可达项**——B116 需人工 waive 审批；C26 需决策/豁免（C10 app 级 fetch seam 9、C9 wrapper 6、C1 overflow 6、C2 import 2、C3 无调用者 2、C5 env 1）；建议收尾进入 waive/决策审批。本文正文基于 242 基线（170-case/188 bindings），恢复数字以 §14–§23/模拟稿/最终残余草案为准。

日期：2026-12-23（Asia/Taipei）。**性质：只读分析 + 提案**。本轮未改源码/case/bindings/OBLIGATIONS*.json，未 waive/attest，未 commit；未运行 `--evidence --write`（只读 `--check`/读源码/case）；未在真实仓库写任何文件（本文件除外）。临时实验均在 `%TEMP%`。

基线：第四次全批准模拟（`%TEMP%\oblig-full-sim4\repo`，170-case 快照、188 bindings、248 waiver、6 attest）最终 **242 uncovered = error-path 226 + export 15 + env 1**（waived 248、attested 6、block 242；账目 744 = 66 matched + 188 bound + 248 waived + 242 uncovered）。随后 case-recorder 已把仓库推进到 **184 cases**（新增 14 个 `ask-knowledge-*`，正好覆盖 expert 残余 14 条，见 §3）——但对 ledger 而言仍是 678 uncovered/744 entries（新 case exit 1，不自动 matched）。

## 0. 结论摘要
| 项目 | 估算 | 说明 |
|---|---:|---|
| error 226 中：可用 CLI/离线 fixture 新 case 触达（含已录待绑） | **约 143** | 模块明细见 §1；含 14 条 expert（现已录成 184 cases）、materials 本地解析、参数校验、scripted tool_call、seed DB 等 |
| error 226 中：内部/不可达/argparse 已拦截 → waive 候选 | **约 83** | 内部不变量、重复 raise、无调用者、远程会话/TUI、Feishu、argparse 先拦截、存储防御等 |
| export 15：可关（现有 case / 新 case+seam） | **约 8** | `read_material` 现有 case 即可；另 7 条需新 case/seam（见 §5） |
| export 15：困难/决策/waive | **约 7** | overflow 类 3、import 期 2、无调用者 2 |
| env 1 | **1** | `env:QAGENT_KNOWLEDGE_DIR`（录制 seam；建议 waive） |
| **建议第 6 批（0 新录；用现有 184 cases + 漏绑）** | **−19** | 14 expert + 4 漏绑 error + 1 export → 242→**223**（env 批准 waive 则 222） |
| 第 7 批（约 15 新 case：materials/参数/episode 源包/seed） | **约 −20～25** | → 约 **198–203** |
| 第 8 批（约 15 新 case：agent tool_call/stream、data/paper_data、episode 决策） | **约 −20～30** | → 约 **168–183** |
| **3 批后估算残余** | **约 165–180** | error 约 155–165 + export 约 8–12 + env 1（若 env waive 则 −1）；剩余主要是内部/不可达 + 部分 overflow/import 决策 |
| **全部可达项关闭后的“地板”** | **约 85–95** | 约 83 internal error + 2 export 无调用者 + env 1（另 3 overflow、2 import 期需决策/waive） |

> 说明：可达/不可达为逐模块源码阅读后的**估算分类**（个别边界项如 seed/大型 fixture 可达性有 ±1–3 条误差）；后续以实际录制的 case 验证为准。

## 1. 按模块：可达 vs 内部/不可达（error 226 基线）
| 模块 | 基线 | 可达估算 | 内部/不可达估算 | 关键可达项（obligation 文案 / 源码 / 触发） |
|---|---:|---:|---:|---|
| episode.py | 62 | **约 42** | 约 20 | `_validate_decision` 约 15–17 条（scripted `episode_decide` 非法 decision：A bounded rationale/hypothesis、Decision must be object/finite JSON、3..6 alternatives、Symbol outside unit、Unsupported action、buy/increase/reduce/sell、hold/wait null、target_weight 0..0.6、max_loss_pct、uncertainties、`{key} must reference currently available…`、`{name} must be an object`）；`create_episode` 直接校验（Calendar must cover range/warmup/next、Require ordered completed historical dates、Require 1..1250 sessions、`{symbol}: episode hfq history unavailable…`、episode.py:228/222-236）；`_source_snapshot` 7 条（`--source-packet` 坏 JSON：archive unavailable/超出 size/content/unique IDs/facts/source）；`_timestamp`（源包 evidence 时间）；`_opportunity`（crafted episode seed/opportunity）；`analyze_episode`（Symbol outside unit、lookback 1..120，episode_analyze 工具参数）；`search_episode_evidence`（query/limit 1..10）；`decide_episode`（attempt limit/completed/stale observation，seed/多步）；`save_episode_review`（object/requires completed，episode-run-review fixtures）；`_review`（early-outcome/partial） |
| agent.py | 34 | **约 22** | 约 12 | `validate` 剩余 7 条（array length out of range、duplicate items、expected YYYY-MM-DD、expected {kind}、invalid choice、invalid symbol、text length out of range）→ scripted tool_call + 合法工具名先触发 agent.py:181-201；`streamed_message` 4 条（模型工具请求超过预算、缺少 ID/名称、输出未完整结束、输出超过上下文预算）→ 定制 `model_responses`（tool_calls >16000/缺 id 或 name/finish_reason 非 stop 或 tool_calls/超大 content）；`client_from_env` 2 条（端口无效、缺少模型配置，`ask`/`doctor` 缺 env 或非法端口）；`run_research`：工具不在本轮白名单中（**现有 `episode-run-continue-after-partial`/`episode-run-early-outcome` 已触发**，agent.py:889）、工具参数过长、缺少 LLM_MODEL、虚拟盘已经完成/缺少固定训练案例截止时间；`dispatch`：`只可引用本轮按时间屏障检索到的案例 ID`、`案例查询不得越过本轮初始观察时间`、`缺少当前会话状态或更新字段`、`虚拟盘决策摘要不可为空`（inspect agent.py:209-250；scripted tool_call 如 get_run/get_historical_cases/update_working_state/paper_step） |
| paper.py | 22 | **约 14** | 约 8 | `create_session`：Dates must use YYYY-MM-DD（paper.py:182，用 `--start 20260420` 等可解析但非规范形式；:177 非字符串反而不经 CLI）、initial_cash must be positive（:190，**现有 `paper-create-bad-cash` 已触发**）、Paper date range must be ordered and at most six years（:185）、Paper sessions require completed historical days; today is excluded（:187）、Trading calendar must cover…（:193）、Paper date range must contain 1..1250 trading sessions（:197）、Insufficient weekly signal warmup / Insufficient 60-session weekly signal warmup（:200/:202）、`_decimal` Expected a finite number（`--initial-cash inf/nan`）；`_target` Paper session has no observable weekly signal（seed）；`step_session` audit attempt limit / changed after observation（seed）；`paper_runner.run_session` steps 1..150（`paper run --steps 0/151`） |
| materials.py | 21 | **约 11** | 约 10 | `read_material`：Local file was not explicitly authorized（**现有 `ask-file-unauthorized`**，materials.py:177）、Only authorized TXT/Markdown/PDF（**现有 `ask-file-unsupported-type`**，:180）；`_parse` 本地文件：Document contains no readable text（:152，空/空白 .md）、Extracted document exceeds text limit（:154，>1,000,000 字符 .md）、Encrypted PDF cannot be read（:120，pypdf 生成加密 PDF）、PDF has no extractable text; scanned PDFs…（:131，空白页 PDF）、Document exceeds 10 MB limit（:100，>10MB 本地文件）；`_addresses` 2 条（`http://127.0.0.1/`、带凭据 URL、私有 DNS 字面量，scripted `read_material` 远端 URL 在连接前即拒绝，无需网络）。不可达/需新 seam：`_fetch` 的 HTTP 状态/redirect/compressed/too many redirects/10MB（materials 远程抓取未被 recorder 的 fake_urlopen 覆盖，需新增 seam）、No readable HTML paragraphs（远端 HTML，需 seam）、Unsupported document type（远端/非本地后缀，需 seam）、Extracted PDF exceeds text limit（超大 PDF，成本高）、Material worker failed/`ValueError(result["error"])`（worker 包装，非独立触发）、Invalid material location（schema/入口约束，CLI 难触发） |
| data.py | 20 | **约 13** | 约 7 | 现有 fixture seam 可测：`get_calendar` Invalid trading calendar / Trading calendar unavailable（`calendar` 重复/空列表）；`get_history` ETF history is empty or missing required columns / Invalid or duplicate daily dates（`history` 行构造，data.py:405-410）；`get_etf_allocation` Insufficient 60-session / calendar cover（短 `calendar`）；`get_quotes` Specify 1..20 unique ETF symbols（scripted `get_quotes` 工具：21 个/重复 symbol，若 schema 不先拦截）；`get_disclosures` start must not exceed end（scripted `get_disclosures` start>end，早于 `_call`）；`_fetch_tencent_quotes` 动态错误（`quotes.transport_error`/`hex` 在 plan/review/get_quotes 路径）；`_fetch_tencent_daily`（quotes.hex/transport）与 `_call Unknown data API`（tool call 未接 API；或补 seam 后测新闻）。需新 seam/阻断：`get_news` Invalid news query、`screen_etfs` limit 1..5（schema enum/limit 可能先被 validate 拦截）、`get_disclosures` kind must be company or fund（schema invalid choice 先拦截）、`_symbol`/`_limit`（validate 先拦截或被其它校验覆盖）、`now must be timezone-aware`（内部调用） |
| store.py | 15 | **约 2** | 约 13 | 可达：`Store._decide_memory` `仅待确认记忆可以批准或拒绝`（`memory approve/reject` 对已批准 `mem-02`，seed 现有）；`_text` 文本须为 1–12000 字符（`memory add ""`/超长文本，store.py:21-24）。不可达：`finish_run` 无效运行状态/运行不存在（CLI 状态合法）、`get_snapshot` 快照不存在/哈希校验失败（**无 CLI 调用者**，仅导出）、`memory_add` pending 必须为布尔/无效记忆分类（CLI 无 pending 参数/argparse choices）、`memory_list` 无效记忆状态（CLI 只有 approved/pending）、`record_experiment` 状态/holdout（CLI backtest 只传 completed+valid）、`pairing_*` 4 条（Feishu，out-of-scope） |
| expert.py | 14 | **14（已录，待绑）** | 0 | 见 §3.1：14 个新 `ask-knowledge-*`（现已在 184-case 仓库）逐条对应：URL 不一致、发布时间不一致、证据记录无效、案例或来源 ID 无效、来源记录数量无效、来源记录无效×2（dict/list 两个分支）、研究资料文本无效、研究资料列表无效、`_time` 无效×2（nonstring/unparseable）、`_url` 第一个（nonstring）、案例数量无效、案例记录无效 |
| episode_runtime.py | 9 | **约 6** | 约 3 | `dispatch_episode`：交易须引用实际取得的行情指标、先实际调查材料并取得当时指标再提交决策、本轮只可复盘、机会尚在运行反事实与未来结果未开放、机会时钟已改变×2（scripted episode 工具序列/phase/seed/`--continue-after-partial`；episode_runtime.py dispatch 分支）；不可达/困难：工具不在交易机会白名单（run_research:889 先拦截）、`(payload.get("last_step")…).get("error")` 动态包装、review_projection 完整复盘超出预算（需超大 trajectory/seed） |
| paper_data.py | 7 | **约 6** | 约 1 | 现有 `quotes.hex`/`transport_error` + `paper create --source tencent`：`_parse_history` Invalid Tencent hfq OHLCV or date range / Invalid Tencent hfq daily row / Tencent hfq OHLCV unavailable；`get_tencent_history` Tencent hfq history unavailable or invalid / response exceeds size limit（大 hex，成本高）/ transport error（`quotes.transport_error`）；`Require start <= end…` 难经 CLI（create 先校验日期）、需直接调用/导出 |
| strategy.py | 6 | **约 5** | 约 1 | `validate_frame` 4 条（illegal OHLC、invalid daily dates、missing OHLCV columns、nonfinite/nonpositive price or zero volume）→ backtest `--symbols/--start/--end` + `history` fixture 坏行（backtest.py:104 `_validate_frame`）；`rotation_targets` Price dates must follow the trading calendar → 日历/历史错配 fixture（backtest.py:113）；`Invalid momentum schedule` → CLI argparse `--lookback/--top-k/--rebalance` choices 先拦截，内部/不可达 |
| cli.py | 5 | **约 3** | 约 2 | `_position` `--position 格式为 CODE:QUANTITY:AVAILABLE…`（`plan --position bad`，cli.py:160-163）；`main` 来源包超过大小上限（`episode create --source-packet` 超大文件，cli.py:239 读入前）；`main` 待确认记忆 ID 不存在或不唯一（chat `/approve` 交互，需 stdin/TUI 路径，可能不可达）；`_chat_run` 会话 ID 不唯一/不存在（TUI/聊天交互）；`write_report` 无效的运行 ID（内部生成 ID 恒有效） |
| planning.py | 5 | **约 1** | 约 4 | `review_plan` 该运行没有已留档的行动方案（`review <seeded-run-without-plan>`；planning.py:review_plan；seed run 需无 action_plans）；`build_plan` ArithmeticError、`_prices` bare×2、`validate_portfolio` bare → 内部不变量/防御性 raise |
| memory.py | 3 | **约 1** | 约 2 | `_snapshot` 会话摘要格式无效（seed run 的 `working_memory.summary` 坏结构，或从坏状态恢复）；`apply_summary` 摘要须为 1–4000 字符/无效摘要方法 → 需 overflow/compression 或内部调用，难经 CLI（与 export apply/fallback 同源） |
| backtest.py | 2 | **约 1** | 约 1 | `Trading calendar does not cover requested range and next session`（backtest.py:92；short/mismatched `calendar` fixture，新 case 可直接触发）；`Invalid momentum parameters`（backtest.py:80；`--lookback`/`--top-k` argparse choices 已拦截，CLI 不可达） |
| paper_runner.py | 1 | **1** | 0 | `run_session` steps must be an integer in 1..150（paper_runner.py:9；`paper run <id> --steps 0` 或 151，argparse int 放行） |
| **合计** | **226** | **约 143** | **约 83** | — |

### 1.1 不可达/内部候选的主要类别（约 83 条，waive 候选）

1. **内部不变量/防御性 raise**：episode `_audit_value`(2)、`_load`(3)、`_persist`(1)、`attach_episode_audit`(3)、`set_episode_opportunity`(2，无调用者)、`_validate_decision` 纯防御（1–2）、`create_episode` bare×2/Injected histories/history_source；planning `_prices`(2)、`build_plan` ArithmeticError、`validate_portfolio` bare；store `get_snapshot`(2，无调用者)、`finish_run`(2)、`record_experiment`(2)、`memory_add` pending/无效分类、`memory_list` 无效状态、`pairing_*`(4，Feishu out-of-scope)；agent `dispatch` 白名单/内部动态错误、`framework_section`(2)、`render_report` bare、`run_research` 一次运行只能绑定一个模拟账户/实验预算耗尽；paper `_load`(2)、create_session bare×2、Injected histories、Invalid paper session parameters；data `_symbol`/`_limit`/`now` 等；cli `_chat_run`/`write_report`；memory apply_summary 无效方法等。
2. **argparse/schema 已拦截**：backtest `Invalid momentum parameters`；paper `Dates must use YYYY-MM-DD` 非字符串分支、`history_source must be akshare or tencent`；episode `history_source must be tencent or akshare`；strategy `Invalid momentum schedule`；agent `未知方法库章节`、data `get_disclosures kind`、`screen_etfs limit` 等（validate 先报 invalid choice/out of range）。
3. **仅远程/交互/TUI/Feishu 路径**：agent `仅可召回当前远程会话的历史`、`仅可复盘当前远程会话的方案`、`远程会话不开放本机长期记忆管理`；cli `_chat_run`/待确认记忆 ID（`/approve` 交互）；store `pairing_*`。
4. **需特殊状态/大 fixture（可做但成本高，暂列不可达/缓做）**：agent `compress_memory` 两条与 memory `apply_summary`/`fallback_summary`（需 overflow/压缩）；episode `_opportunity` 部分、`_timestamp` 部分；paper `_target`/`step_session` 需 seed DB；episode_runtime `review_projection` 需超大 trajectory；materials 远端 `_fetch` 需新 seam；data 新闻/公告/研报/筛选需新 seam。

## 2. 触发设计与现有 fixture/seam 能力

### 2.1 `scripts/record_original.py` 现有 seam（已核对 L85–140、L190–215）

- `QAGENT_APP_FIXTURE` 支持的离线数据：
  - `calendar: [...]`、`calendar_error: "ConnectionError"`（patch `data._call` 的 `tool_trade_date_hist_sina`）；
  - `history: {symbol: [rows...]}`、`history_errors: {symbol: "ConnectionError"}`（patch `data._call` 的 `fund_etf_hist_em`）——可构造空表/缺列/非法 OHLC/重复日期/零成交量/日期不符/行情错误；
  - `quotes: {transport_error: "TimeoutError"|"URLError"|其它, hex: "<hex>"}`（同时 patch `data.urlopen` 与 `paper_data.urlopen`）——可驱动 `_fetch_tencent_quotes`、`paper_data.get_tencent_history`/`_parse_history`；`transport_error` 可测超时/网络错误；`hex` 可喂任意 Tencent 响应字节；
  - `model_responses`（scripted OpenAI client）：可指定 `content`、`reasoning_content`、`tool_calls`（含缺少 id/name/超长 arguments/未知工具名）、`finish_reason`；已用于 episode/paper/ask 的每一条 tool_call 路径；
  - `episode_sources`、`paper_session_id`、`QAGENT_HOME` seed DB、`QAGENT_KNOWLEDGE_DIR`（patch expert `KNOWLEDGE/PROTOCOL_PATH/CASES_PATH`）、`--file` 授权本地文件（`.in` 内文件随 case 复制）。
- **不支持/需新增 seam 的点**：
  - `data._call` 仅实现 `tool_trade_date_hist_sina` 与 `fund_etf_hist_em`，**其它 API 一律 `Unknown data API`**；因此 `get_news` / `get_research_reports` / `get_disclosures`（`stock_news_em`、研报、公告 API）/ `screen_etfs` 的**正常数据**及各自 data 校验需要通过新增 `fake_call` 分支 + fixture 数据集（`news`/`reports`/`disclosures`/`screen` 等）才能测得；`get_disclosures` 的 `start must not exceed end` 在调 `_call` 前抛出，可先不依赖新分支；`get_quotes` 的 1..20 校验也在取数前。
  - `materials` 的远端抓取未接入 `fake_urlopen`（record_original 只 patch `data.urlopen` 与 `paper_data.urlopen`）——本地文件（`--file`）完全不需新 seam；远端 HTTP 状态/redirect/压缩/HTML 需新增 materials urlopen seam；`_addresses` 私有/凭据 URL 在连接前拒绝，可不联网触发。
  - 新 akshare/数据功能与 Rust 侧 `rust/app/src/fixture.rs` 需同步（否则 replay 的 Rust 端无法模拟新 fixture）；`rust/qagent-materials` 已实现与 Python 一致的错误文案常量（`model.rs` ERR_TEXT_LIMIT/ERR_NOT_AUTHORIZED/ERR_LOCAL_KIND/ERR_NO_TEXT/ERR_PDF_ENCRYPTED 等），本地 materials 新 case 应可直接 replay，但需确认 pypdf/lopdf 边界行为一致、超大文件/加密 PDF fixture 的 Rust 解析一致。
  - `quotes.hex` 可覆盖 paper_data，但超大响应（>size limit）需要数 MB hex（fixture 体积大）；可用较小 payload 覆盖 `_parse_history` 各类解析错误。

### 2.2 materials 本地可触发（重点）

- 现有 cases 即可绑：`ask-file-unauthorized`（`read_material: Local file was not explicitly authorized with --file`，stdout `未完成事项`/effects result.error；`ask-file-unsupported-type` 同理 `Only authorized TXT, Markdown and PDF files are supported`）；**export `materials.py#read_material` 可由现有 `ask-file-read-material` 绑定**（exit 0，stdout `[调用工具] read_material`、`已通过 read_material 读取授权文件 [S1]…`，effects 有 read_material tool event）——前几批未绑的原因是 §10 时只检查了 `chat-file-fixture`（模型无 tool_calls），漏掉了后来加入的 `ask-file-read-material`（高价值发现，见 §3.2）。
- 可新建本地文件 case（无需新 seam，fixture 文件放 `.in/`，`args=["ask","看看材料","--file","<file>"]` + scripted model 调 `read_material`，或直接用 `read_material` tool_call）：
  - 空/纯空白 `.md` → materials.py:152 `Document contains no readable text`（`_parse`；注意 `_parse` 对文本文件按空段落过滤后 items 为空才抛，需内容确为空白；若 `--file` 为空文件先经 `_parse`，大小 0 通过 10MB 检查）。
  - >1,000,000 字符 `.md`（如 1,000,001 个 `a`）→ materials.py:154 `Extracted document exceeds text limit`（MAX_TEXT=1,000,000；文件需 <10MB）。
  - 加密 PDF（pypdf `PdfWriter.encrypt(...)`，哪怕空密码，pypdf 6.19.0 会抛加密）→ materials.py:120 `Encrypted PDF cannot be read`；需在 `.in/` 放生成的二进制 PDF。
  - 空白/无文字 PDF（PdfWriter 空白页）→ materials.py:131 `PDF has no extractable text; scanned PDFs require OCR, which is not supported`。
  - 超大本地文件（>10MB `.md`）→ materials.py:100（或本地读路径的同类）`Document exceeds 10 MB limit`（fixture 大，成本高，可放最后）。
  - 远端 URL（scripted read_material tool call，无需网络）：`http://127.0.0.1/x`、`http://user:pass@example.test/x`、`http://10.0.0.1/x` → `_addresses` 两条 `Only public HTTP(S) URLs without credentials are allowed` / `Private, reserved, loopback, or mixed-public DNS addresses are blocked`（materials.py:24/29；注意 worker 线程返回 error 后由 read_material:171 `ValueError(result["error"])` 重抛，工具循环捕获为 result.error）。
  - 其余需新 seam/高成本：远端 404/压缩/redirect/10MB/HTML 无段落/远端不支持类型/超大 PDF 提取 → 建议暂缓或后续 materials urlopen seam。

### 2.3 参数校验类（backtest/paper/episode/planning/strategy）

- **backtest**：`Invalid momentum parameters`（backtest.py:80）需 `lookback∉{20,60,120}` 或 `top_k∉{1,2}`，而 CLI 这两个 argparse choices 已拦截（`argparse-invalid-choice` 已有 case）→ **CLI 不可达**；`Trading calendar does not cover requested range and next session`（:92）→ `calendar` fixture 短/不含 next session，可直接新 case；`strategy.validate_frame` 4 条 → history fixture 坏行（非法 OHLC、重复/缺失日期、缺列、NaN/负价/零量）；`rotation_targets` Price dates must follow the trading calendar → history 日期与 calendar 错配 fixture；`Invalid momentum schedule` 同被 argparse 拦截。
- **paper**：`Dates must use YYYY-MM-DD`（:182）→ `--start 20260420`（`date.fromisoformat` 接受 basic 格式但 `isoformat()!=start`；`paper-create-bad-date` 的 `bad-date` 走 `Invalid isoformat string` 不命中该文案）；`:177`（非字符串）CLI 不可达；`initial_cash must be positive…`（:190）→ **现有 `paper-create-bad-cash` 已触发（漏绑）**；date range ordered/at most six years（:185）→ start>end 或 >6 年；today excluded（:187）→ end 为 fixture `now` 当天；calendar cover（:193）/1..1250 sessions（:197）/weekly warmup（:200）/60-session warmup（:202）→ `calendar` fixture 对应缺口/太短/周末区间；`_decimal` Expected a finite number → `--initial-cash inf`/`nan`（argparse float 接受）；`_target`/`step_session` audit/changed → seed DB 需特定 paper 状态（比普通 fixture 复杂，可放后）；`paper_runner.run_session` steps → `paper run --steps 0`（argparse int 放行）。
- **planning**：`review_plan` 无已留档方案 → `review <seeded-run>`（现有 `review-success-fixture` 有方案；新建无方案 seed run）；其余 `_prices`/`build_plan`/`validate_portfolio` bare 为内部不变量。`as_of`、`_number`、`parse_portfolio` 已绑（`_number` 新 label 通过 ask --portfolio fee_bps/cash 等已覆盖同模板；as_of 现有 `ask-invalid-portfolio-asof-naive` 已强化）。
- **episode**：`create_episode` 的 `Require ordered completed historical dates…`（start>end/>6y）、`Require 1..1250 execution sessions`（周末/超长）、`Calendar must cover range, warmup, and next session`（短 calendar）、`{symbol}: episode hfq history unavailable…`（history_errors/坏行）→ CLI+fixture 可达；`history_source` 被 argparse choices 拦截、`Injected histories…` 非 CLI 参数；`--source-packet` 坏 JSON 触发 `_source_snapshot` 7 条 + `_timestamp`（archive unavailable 找不到文件、超大小、超内容、重复/缺 ID/标题、非法 facts、非法 source、时间格式）；`_validate_decision` 用 episode_decide tool args；`_opportunity` 用 crafted episode seed/opportunity；`_audit_value`/`_persist`/`_load`/`set_episode_opportunity`/`attach_episode_audit` 内部；`_review`/decide clock 需 seed/序列。
- **strategy**：见 backtest；`rotation_targets` 2 条 + `validate_frame` 4 条（其中 missing/unexpected 已绑，其余 4 个 validate_frame + 1 rotation_targets Calendar 可达；Invalid momentum schedule 被 argparse 拦截）。

### 2.4 memory / store

- `memory approve <已批准 id>`（现有 seed `mem-02`，如 `memory-delete-seeded-fixture` 的 qhome）→ `Store._decide_memory` `仅待确认记忆可以批准或拒绝`；`memory reject <pending id>` → 成功并行使 **export `Store.memory_reject`**（现有 `memory-pending-seeded-fixture` 的 pending 记忆可直接用/新增 case）；`memory approve <pending id>` 成功也可（不必）。
- `memory add ""` 或超长（>12000）文本 / `memory edit` 同 → `Store._text` `文本须为 1–12000 字符`（store.py:21；CLI argv 可为空串/长串）。
- `memory list --status` 不存在（CLI 仅 list/pending 两子命令），`invalid status` 不可达；`memory add --category` choices 拦截 `无效记忆分类`；`pending` 参数 CLI 不暴露；`finish_run`/`record_experiment`/`get_snapshot` 见 §1；`get_snapshot` 在 `src/qagent` 中无调用者（只导出），仅能单元测试/waive；`record_experiment` 失败分支需直接调用（backtest 恒 completed+snapshot+holdout）；`pairing_*` Feishu out-of-scope。
- 相关 export：`Store.memory_reject` 可达（1 case）；`Store.get_snapshot` 无调用者（waive）；`memory.apply_summary`/`fallback_summary` 需 overflow（见 §5）。

### 2.5 agent 34

- **validate 7**：scripted tool_call 触发且无需数据 seam（schema 校验在 dispatch 前）：如 `get_quotes` symbols 21 个/重复 → array length/duplicate items；`get_disclosures` start="2026/04/20" → expected YYYY-MM-DD；kind="x" → invalid choice；`get_quotes` symbols=["abc"] → invalid symbol；`get_news` keyword 超长 / `get_research_reports` limit 不符 → text length out of range / expected {kind}（注意 schema 约束；个别消息可能由 schema 先以另一种文案触发，需录制时确认路径）。
- **streamed_message 4**：定制 `model_responses`：tool_calls arguments >16000 或 >MAX_TOOL_CALLS → 模型工具请求超过预算；tool_call 缺 id/name → 缺少 ID/名称；finish_reason="length"/缺 → 输出未完整结束；超大 content/reasoning >MAX_CONTEXT → 输出超过上下文预算（fixture 文件较大但可行）。
- **run_research / dispatch**：`工具不在本轮白名单中` 已由现有 `episode-run-continue-after-partial`/`episode-run-early-outcome` 触发（漏绑）；`工具参数过长` 可由 scripted 长参数（若未先在 streamed_message 触发预算）；`缺少 LLM_MODEL` 用 `ask` + 缺 `LLM_MODEL` env；`虚拟盘已经完成`/`缺少固定训练案例截止时间` 需 paper seed/fixture 状态（可后）；`只可引用本轮按时间屏障检索到的案例 ID`（scripted `get_run` 旧/未检索 run）、`案例查询不得越过本轮初始观察时间`（scripted `get_historical_cases` as_of 超过 cutoff）、`缺少当前会话状态或更新字段`（scripted `update_working_state` 参数结构）、`虚拟盘决策摘要不可为空`（scripted `paper_step` 空 summary）→ 各可 1 case；`仅可召回…`/`仅可复盘…`/`远程会话不开放…` 需 remote 会话（离线不可达）；`实验预算耗尽` 需大量 tool_calls（重，可缓）；`一次运行只能绑定一个模拟账户`/dispatch 内部动态/`render_report` bare/`framework_section` 2 条 → 内部/不可达；`compress_memory` 2 条需 overflow（与 memory 同）。
- `client_from_env` 2：`ask`/`doctor --online` 配 `LLM_BASE_URL=https://example.test:99999/v1`（端口无效）或 env 缺 `LLM_MODEL`/`LLM_API_KEY`（缺少模型配置）→ 可新 case（现有 doctor 环境完整/缺配置返回码路径不同，录制时确认文案）。

### 2.6 data 20 / paper_data 7 / episode_runtime 9

- **data**：见 §2.1；现有 seam 可测 calendar/history/quotes 三类；`get_quotes`/`get_disclosures` 参数校验在 `_call` 前；新闻/研报/公告/筛选需新 `fake_call` 分支与 fixture 数据（同时 Rust fixture + 可能的 qagent-data 实现）；`screen_etfs`/`get_news`/`get_disclosures kind` 的 data 自身校验可能先被 agent.validate 的 schema 拦截（须在录制时按实际输出归属，不要误绑到 data 层）。
- **paper_data**：`paper create --source tencent` + `quotes` fixture：`transport_error` → transport 动态错误/`Tencent hfq history unavailable or invalid`；`hex` 小载荷构造 `_parse_history` 三类错误；size limit 需大 hex（成本高）；`Require start <= end…` 难经 CLI（create 先校验日期）。
- **episode_runtime**：scripted `episode_*` 工具序列：决策中调用 `episode_outcome` → 机会尚在运行/本轮只可复盘（视 phase/时间）；`episode_search` 在决策后 → 本轮只可复盘/机会时钟（需与 episode 状态/seed 对齐）；`episode_decide` 带交易但无 metric_refs → 交易须引用实际取得的行情指标；决策前未调研直接 decide → 先实际调查材料并取得当时指标；`episode_outcome` 在 phase=decision → 机会尚在运行…；`机会时钟已改变` ×2 需 observation 与当前时钟错配（`--continue-after-partial`/seed 时钟/多步）；`工具不在交易机会白名单` 会被 agent.run_research 白名单先拦截；`review_projection` 预算需超大复盘/种子。

## 3. 高价值发现：现有 cases（含 recorder 新录 184）已可关闭但尚未绑定

当前真实仓库已 **184 cases**（比 170 快照多 14 个 `ask-knowledge-*`）。以下 **19 条**（18 error + 1 export）无需再录新 case，可直接在第六批绑定；这也是模拟 242 → 223 的来源。

### 3.1 14 条 expert residual（14 个新 `ask-knowledge-*` 已存在）
| obligation | case | 触发输入/证据 |
|---|---|---|
| `_evidence` 证据与来源 URL 不一致 | `ask-knowledge-evidence-url-mismatch` | evidence.url=`…/s2` vs source.url=`…/s1`；expert.py:109-111 |
| `_evidence` 证据与来源发布时间不一致 | `ask-knowledge-evidence-time-mismatch` | evidence.published_at=2026-04-21 vs source 04-20；expert.py:112-119 |
| `_evidence` 证据记录无效 | `ask-knowledge-evidence-record-invalid` | evidence[0]=`"S1"`（非对象）；expert.py:104 |
| `_identifier` 案例或来源 ID 无效 | `ask-knowledge-identifier-invalid` | cases[0].id=`bad id`；expert.py:45-47 |
| `_sources` 来源记录数量无效 | `ask-knowledge-source-count-invalid` | source_records=`"S1"`（非 list）；expert.py:89 |
| `_sources` 来源记录无效（第一个） | `ask-knowledge-source-record-invalid-dict` | source_records 是 dict 且 value 非 dict；expert.py:86 |
| `_sources` 来源记录无效~2 | `ask-knowledge-source-record-invalid-list` | source_records 列表含字符串；expert.py:93 |
| `_text` 研究资料文本无效 | `ask-knowledge-text-invalid` | evidence/title 文本非法；expert.py:53 |
| `_texts` 研究资料列表无效 | `ask-knowledge-texts-invalid` | alternatives/counterevidence 非文本列表；expert.py:59 |
| `_time` `label+"无效"`（非字符串） | `ask-knowledge-time-nonstring` | decision_at 非字符串（输出 `案例决策时间无效`）；expert.py:33 |
| `_time` `label+"无效"` from exc | `ask-knowledge-time-unparseable` | decision_at 无法解析（同文案）；expert.py:37 |
| `_url` 第一个 raise | `ask-knowledge-url-nonstring` | source url=123（非字符串，走 :65 第一分支而非 `~2` scheme 分支）；expert.py:65 |
| `get_historical_cases` 案例数量无效 | `ask-knowledge-cases-count-invalid` | cases=`"CASE"`（非 list）；expert.py:168 |
| `get_historical_cases` 案例记录无效 | `ask-knowledge-case-record-invalid` | cases[0]=`"CASE-1"`（非对象）；expert.py:173 |

证据：stdout `未完成事项：- get_historical_cases: <文案>`、`.effects` tool event（get_historical_cases）result.error；exit 1、stderr 空。**这 14 条与 §13 已绑的 12 条合计覆盖 expert 26 条完整集合**；映射按源码 raise 行与输入结构区分（尤其 `source_records` dict/list 两分支、`_time` nonstring/unparseable 两分支、`_url` 两分支）。

### 3.2 其余 5 条漏绑（4 error + 1 export；均在 184 之前已存在）
| 类型 | obligation / export | case | 证据 |
|---|---|---|---|
| error | `materials.py#read_material: Local file was not explicitly authorized with --file` | `ask-file-unauthorized` | stdout `未完成事项：- read_material: Local file was not explicitly authorized with --file`；effects result.error；exit 1（materials.py:177） |
| error | `materials.py#read_material: Only authorized TXT, Markdown and PDF files are supported` | `ask-file-unsupported-type` | stdout/effects 同文案；`--file data.csv`；exit 1（materials.py:180） |
| error | `paper.py#create_session: initial_cash must be positive and at most 1000000000` | `paper-create-bad-cash` | stderr=`错误: initial_cash must be positive and at most 1000000000`；exit 1（paper.py:190） |
| error | `agent.py#run_research: 工具不在本轮白名单中` | `episode-run-continue-after-partial`（或 `episode-run-early-outcome`） | effects tool event result.error=`工具不在本轮白名单中`（episode_bogus），exit 1；agent.py:889 |
| **export** | `materials.py#read_material` | `ask-file-read-material` | exit 0；stdout `[调用工具] read_material`、`已通过 read_material 读取授权文件 [S1]…`；effects 含 read_material tool event；**前几批只查了 chat-file-fixture（无 tool_calls）而漏掉此 case** |

> 未绑原因/排除：`paper-create-bad-date` 报 `Invalid isoformat string`（不命中 `Dates must use`）；`episode-run-unobserved-metric`/`paper-create-history-error` 已在早批绑定；`agent.validate expected/invalid choice` 命中 argparse 属碰撞排除；`paper_runner steps` 命中 episode-run 属误配；`store.finish_run 运行不存在` 命中 runs-show/memory-state（实际调 get_run）；`data.get_disclosures start>end` 命中 backtest-start-after-end 属跨模块误配。

## 4. 建议后续 3 个 case 批次（按收益/成本排序）

### 第 6 批（0 新录；约 19 条绑定）— 最高性价比

- 绑定 §3 全部：14 expert + 2 materials error + paper initial_cash + agent run_research whitelist = **18 error**；+ `export:src/qagent/materials.py#read_material` = **1 export**。
- 用例：`ask-knowledge-*` 14、`ask-file-unauthorized`、`ask-file-unsupported-type`、`paper-create-bad-cash`、`episode-run-continue-after-partial`（或 early-outcome）、`ask-file-read-material`。
- 需要：仅等 recorder 的 14 个 case/文件落定 + `--evidence` 更新（若它们尚未入 184/evidence）；**无新 fixture/seam、无需 Rust 改动**（read_material 已有 Rust crate 实现，ask-file cases 已 replay）。预期：242 → **223**（env `QAGENT_KNOWLEDGE_DIR` 若获准 waive → **222**）。

### 第 7 批（约 14–15 个新 case，低成本本地/参数类）— 预计 −20～26
| 候选 case 名 | 目标 obligation / export | fixture/seam 需求 |
|---|---|---|
| `ask-material-empty-md` | `_parse Document contains no readable text`（materials.py:152） | `.in/empty.md`（空/空白）；`--file` + scripted read_material tool call；无新 seam；Rust 已有错误常量 |
| `ask-material-large-md` | `_parse Extracted document exceeds text limit`（:154） | `.in/big.md` >1,000,000 字符；同上 |
| `ask-material-encrypted-pdf` | `_parse Encrypted PDF cannot be read`（:120） | `.in/enc.pdf`（pypdf `PdfWriter.encrypt` 生成）；Rust lopdf 行为需 replay 验证 |
| `ask-material-scanned-pdf` | `_parse PDF has no extractable text…`（:131） | `.in/blank.pdf`（PdfWriter 空白页）；Rust 验证 |
| `ask-material-private-url`（或 + credentials） | `_addresses` Private… / Only public HTTP(S)…（:24/:29） | scripted read_material tool call `http://127.0.0.1/…` / `http://user:pass@…`；连接前拒绝，无需网络/新 seam |
| `episode-create-source-archive-bad`（2–3 cases） | `_source_snapshot` archive unavailable/Exceeds size/Exceeds content/unique IDs/facts/source（7 条中 5–6）+ `_timestamp`（evidence 时间） | `--source-packet` 坏 JSON 本地文件（大小/重复 ID/非法 facts/source/时间）；无需新 seam |
| `episode-create-bad-ordered-dates` | `create_episode Require ordered completed historical dates…` | `--start`> `--end`（或跨度>6 年）；无需新 seam |
| `paper-create-basic-date` | `create_session Dates must use YYYY-MM-DD`（:182） | `--start 20260420 --end 20260424`；无需新 seam |
| `paper-run-steps-zero` | `paper_runner.run_session steps must be 1..150` | `paper run <id> --steps 0`（或 151），seed 现有 paper session |
| `paper-create-calendar-short` / `paper-create-today` | `create_session Trading calendar must cover…`、`Paper sessions require completed historical days…`、`Paper date range must contain 1..1250…`、weekly/60-session warmup | `calendar` 短/缺 next session、end=fixture now 当天、周末区间；现有 calendar seam |
| `backtest-calendar-uncovered` | `backtest Trading calendar does not cover requested range and next session`（:92） | `calendar` 短/不含 next session；现有 seam |
| `backtest-history-<frame-errors>`（可 2–3 cases 合并） | `strategy.validate_frame` illegal OHLC / invalid daily dates / missing OHLCV columns / nonfinite, nonpositive price or zero volume；`rotation_targets Price dates must follow…` | `history` 坏行（缺列/重复日期/NaN/负价/零量/日期错配）；现有 seam |
| `review-no-plan-fixture` | `planning.review_plan 该运行没有已留档的行动方案` | seed 一个无 plan 的 run（`review <id>`）；需 seed fixture（现有 review-success seed 改动/新 seed） |
| `memory-approve-approved` | `Store._decide_memory 仅待确认记忆可以批准或拒绝` | 现有 seed `mem-02`（已批准）+ `memory approve mem-02`；无新 seam |
| `memory-reject-pending` | 成功 + **export `Store.memory_reject`** | 现有 pending seed + `memory reject <id>`；无新 seam |
| `memory-add-empty-text` | `Store._text 文本须为 1–12000 字符` | `memory add ""`（或 >12000 字符）；无新 seam |

（按成本可优先：materials 本地 4 + private-url 1、episode source packet 2、paper basic-date/steps 2、memory 3、backtest/strategy 2、review 1、paper calendar 1 ≈ 15–16 个 case；预计关闭 error 约 22–26 + export 1（memory_reject）+ 可能 render_action_report/framework_section 若放入本批。剩余约 **198–203**。）

### 第 8 批（约 14–15 个新 case；agent tool_call/stream + data/paper_data + episode 决策）— 预计 −20～30
| 候选 case | 目标 obligation/export | fixture/seam |
|---|---|---|
| `ask-tool-bad-array` / `ask-tool-bad-date` / `ask-tool-bad-choice` / `ask-tool-bad-kind` / `ask-tool-bad-symbol` / `ask-tool-bad-text`（可合并到 5–6 cases） | `agent.validate` 7 条（array length out of range、duplicate items、expected YYYY-MM-DD、expected {kind}、invalid choice、invalid symbol、text length out of range） | scripted `model_responses` tool_calls 调 get_quotes/get_disclosures/get_news/get_research_reports/run_backtest；校验先于取数，**无需新 seam** |
| `ask-tool-unknown`（+ `ask-tool-args-too-long`） | `run_research 工具不在本轮白名单中`（已有机会复验）/工具参数过长 | 未知工具名 scripted tool_call；长 arguments >16000 |
| `ask-stream-truncated` / `ask-stream-missing-tool-id` / `ask-stream-budget` | `streamed_message` 输出未完整结束 / 缺少 ID 或名称 / 工具请求超过预算（+ 可选 输出超上下文预算） | 定制 `model_responses`（finish_reason、tool_calls 缺字段/超长、超大 content）；无需新 seam，fixture 稍大 |
| `ask-missing-model` / `ask-bad-port` | `client_from_env` 缺少模型配置 / 端口无效 | env 缺 LLM_MODEL/API_KEY 或 `LLM_BASE_URL=https://example.test:99999/v1`；现有 env.add |
| `ask-run-recalled-id` / `ask-knowledge-cutoff` / `ask-working-state-bad` / `ask-paper-empty-summary` | `dispatch` 只可引用本轮按时间屏障检索到的案例 ID / 案例查询不得越过本轮初始观察时间 / 缺少当前会话状态或更新字段 / 虚拟盘决策摘要不可为空 | scripted tool_calls（get_run 旧 id、get_historical_cases as_of 超 cutoff、update_working_state 参数、paper_step 空 summary）；需按实际 schema/校验路径确认，部分可能被 validate 先行拦截 |
| `ask-get-disclosures-range` / `ask-get-quotes-many` / `ask-quotes-transport-error` | `data.get_disclosures start must not exceed end`、`data.get_quotes Specify 1..20 unique ETF symbols`（若 schema 不拦）、`data._fetch_tencent_quotes` 动态错误 | scripted tool_calls；quotes `transport_error`；无需新 seam（get_disclosures 校验在取数前；get_quotes 取决于 schema） |
| `paper-create-tencent-bad-hex`（1–2 cases） | `paper_data._parse_history` Invalid Tencent hfq OHLCV or date range / Invalid daily row / OHLCV unavailable；`get_tencent_history` transport error | `paper create --source tencent` + `quotes.hex`（小坏载荷）/`transport_error`；现有 seam |
| `episode-run-bad-decision-*`（2–3 cases） | `episode._validate_decision` 多条（Unsupported action、target_weight >0.6（若未被 validate 拦）、buy/increase/reduce/sell 条件、alternatives 3..6、max_loss_pct、uncertainties、evidence_refs 等）+ `dispatch_episode` 交易须引用实际取得的行情指标 / 先实际调查材料… / 本轮只可复盘 / 机会尚在运行… | scripted episode_decide/episode_outcome/episode_search 工具；seed 现有 episode；无需新 seam |
| `ask-action-report` / `ask-framework-section`（export） | **export** `agent.render_action_report`、`agent.framework_section` | ask 用 `--portfolio` + 问题「调仓」/scripted `plan_rebalance` 工具 → action_mode；scripted `get_opportunity_framework` 合法 section → framework_section；无需新 seam |
| （可选，需新 seam）`ask-news` / `ask-reports` / `ask-disclosures` / `ask-screen` | **export** `data.get_news` / `get_research_reports` / `get_disclosures` / `screen_etfs` + 其 data 层校验（Invalid news query 等） | 需在 `record_original.py` 的 `fake_call` 增加对应 akshare API 分支 + fixture 数据（news/reports/disclosures/screen）+ Rust `fixture.rs`/qagent-data 同步；**放在本批最后或单独批** |

（预计：validate 5–7 + stream 3–4 + client 2 + dispatch/run 3–4 + data/paper_data 4–5 + episode 2–3 = 约 15–20 个 case，关闭 error 约 20–30；exports render_action_report/framework_section 2（+ 若新 seam 完成则 data 4）。剩余约 **168–183**。）

### 第 6 批之外，若继续做（第 9 批以后）

- 剩余可达项：materials `_fetch`/HTML/远端（需新 seam，约 5–6）；data 新闻/公告/研报/筛选数据层（需 seam，4–8）；agent 其余 run/dispatch（虚拟盘完成/截止、实验预算耗尽等，约 3–5）；episode `_opportunity`/timestamp/decide/stale/clock（约 6–8）；paper seed 类（_target/step audit，约 3）；`review_projection` 预算（1）等。
- 全关后进入“地板”：约 83 internal error + 2 export 无调用者 + env 1（+ 3 overflow 与 2 import 期的用户决策）→ 约 **85–95** 只能 waive/attest/决策。

## 5. export 15 的关闭路径
| export | 关闭路径 | case/fixture | 需 recorder/Rust 改动？ |
|---|---|---|---|
| `materials.read_material` | **现有 `ask-file-read-material` 可直接绑定** | exit 0；effects read_material；无新 fixture | 无（Rust qagent-materials 已实现；ask-file 已 replay） |
| `agent.render_action_report` | 新 ask action-mode case | 如问题「调仓」+ `--portfolio`（route_intent rebalance_plan）或 scripted `plan_rebalance` 工具 → action_mode→render_action_report（agent.py:984） | 无新 seam；可能需 fixture tool_call |
| `agent.framework_section` | 新 ask + scripted `get_opportunity_framework`（合法 section） | `model_responses` tool_call；dispatch 走 `get_opportunity_framework` → framework_section（agent.py:254） | 无新 seam |
| `data.get_news` | 新 ask + scripted `get_news` tool_call | 需 `fake_call` 新增新闻 API 分支 + fixture（否则 Unknown data API） | 需 recorder + Rust fixture（及 qagent-data 实现） |
| `data.get_research_reports` | 同上（研报 API） | 同上 | 同 |
| `data.get_disclosures` | 同上（公告 API） | 同上 | 同 |
| `data.screen_etfs` | 同上（screen API） | 同上 | 同 |
| `store.Store.memory_reject` | 新 CLI case `memory reject <pending id>` | 现有 pending seed（`memory-pending-seeded-fixture` 同级）；无新 seam | 无（Store 已有 Rust 实现？需确认 `qagent` app 桥接；memory reject 路径） |
| `memory.apply_summary`、`memory.fallback_summary` | overflow/compression 路径 | 需先构造超窗口 memory（seed run/long previous state）再触发压缩；`apply_summary` 由 agent.py:651/655/757/975 调用 | 需 seed/大 fixture，成本高；可延后或 waive |
| `agent.compress_memory` | 同上（overflow 且摘要校验失败） | 同上；需 scripted summary/model 不完整 | 成本高；可延后或 waive |
| `agent.definition`、`agent.text_schema` | **import 期** `TOOLS` 构造（agent.py:127-155；cli.py:8 导入即执行） | 任一 CLI case 都执行；前批按“运行期 case 行使”口径未绑；若接受 import 期证明可绑定（如 `cli:doctor-env-complete`/`ask-fixture`） | 无；需用户/审阅口径决定（静态证明，非 trace） |
| `store.Store.get_snapshot` | **无调用者**（`src/qagent` grep 仅定义；只被导出） | 仅单元测试；无 CLI case 可真实行使 | 建议 waive |
| `episode.set_episode_opportunity` | **无调用者**（`src/qagent` grep 仅定义） | 仅单元/导出；无 CLI case | 建议 waive |

## 6. 结论与风险

- **三批后估算**：第 6 批（0 新录，19 条）→ **223**（env waive 则 222）；第 7 批（约 15 新 case）→ 约 **198–203**；第 8 批（约 15 新 case）→ 约 **168–183**；取中约 **170–180**。届时残余主要为：internal/不可达约 80–90（含 83 内部 error + 2 无调用者 export + env 1，另 3 overflow、2 import 期决策），以及 2–5 条边界项。
- **只能 waive/attest**：§1.1 约 83 条（内部不变量、重复 raise、无调用者、argparse 先拦截、远程/Feishu、存储防御）；export 的 `Store.get_snapshot`、`episode.set_episode_opportunity`；env `QAGENT_KNOWLEDGE_DIR`（录制 seam，建议 waive）；overflow 3 条（apply_summary/fallback_summary/compress_memory）与 import 期 2 条（definition/text_schema）需用户决策（可 waive 或接受静态/复杂 fixture 证明）。family 6 个仍需 attest（248 waive 集合保持不变；任何 ledger 变化后需重新 attest）。
- **高价值**：① recorder 已完成的 14 个 `ask-knowledge-*` 覆盖 expert 残余 14 条（184 cases），第六批可零录制关闭；② 4 条漏绑现有 case（materials×2、paper initial_cash、agent whitelist）+ export `read_material`（`ask-file-read-material`）也是零录制；合计 **19 条**。③ `env:QAGENT_KNOWLEDGE_DIR` 不应绑到 exit1 的 ask-knowledge case（qagent 不读、仅录制 harness 读），建议 waive。
- **风险/边界**：a) 可达/不可达为估算，实际录制时以 `--check` 与 case 输出为准；b) 新 `fake_call` akshare 分支需 recorder + Rust `fixture.rs`/qagent-data 同步，否则 Rust replay 会 fallback/失败；c) materials 本地 PDF/大文件需生成 fixture 并确认 Rust lopdf/pypdf 行为一致；d) 许多“可达”依赖 scripted tool_call/seed，录制时需核实是 schema/validate 先拦截还是目标 raise 真正到达（不可误绑）；e) 184 新 case 仍在工作树（recorder 尚未提交/可能继续增）；f) `unit:` 行号、CLI case 名、ledger 指纹变化需复核；g) 本报告只读分析，未改变任何实际绑定/模拟结果；所有模拟数字仍以 `sim4`（170 快照、188 binds、242/0/242）与真实 `--check`（684/678）为准。
