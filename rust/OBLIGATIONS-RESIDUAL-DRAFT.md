# Obligations 残余 190 处理草案（只读分析；待用户批准，未执行）

日期：2026-12-23（Asia/Taipei）。**性质：分析/提案，未执行**。依据 `%TEMP%\oblig-full-sim7\repo`（220-case、active **240 bindings + 248 waive + 6 attest**）的 `obligations --check --json`：**190 blocking id = error-path 178 + export 11 + env 1**（families 0、waived 248、attested 6、block 190；账目 744 = 66 matched + 240 bound + 248 waived + 190 uncovered）。本文件**不修改** bindings/proposal/toml/evidence，不激活/不 waive/不 attest、不 commit；真实仓库仅新增本文件。

> 口径：A=第 9/10 批可关闭（保留，不 waive）；A1=第 9 批（lead staging 预期），A2=第 10 批/低成本新 case，A3=延后/高成本/待确认（可能转入 B 或 C）。B=建议 waive（内部/不可达，精确 id + 分组 reason + 可复制命令草案）。C=需用户决策（不能自动 waive）。

## 0. 数字校验

| 校验 | 数字 |
|---|---:|

| sim7 check blocking（total） | **190** |
| error-path / export / env | **178 / 11 / 1** |
| family blockers | 0（6 attested） |
| waived / attested | 248 / 6 |
| A 可关（A1+A2+A3；基线 190） | **75**（A1 14 + A2 50 + A3 11） |
| 第 9 批已关 | **16**（A1 14 全部 + A2 2；`工具参数过长` B6→A1 更正） |
| 新基线剩余（174） | A **59**（A2 48 + A3 11）+ B **98** + C **17** = **174** |
| B 建议 waive（基线 190） | **98**（B6 12；`工具参数过长` 已移出至 A1 并关闭） |
| C 需决策 | **17** |
| **A+B+C** | **75+98+17 = 190** ✓（第 9 批 −16 → 新基线 174 = A59 + B98 + C17） |

> 边界变体（不影响 A/B/C 主计数）：若剔除第七批 worker 边界 `read_material:raise ValueError(result["error"])` → 191（+1）；若宽口径绑定 `export:data.get_disclosures` → 189（−1）；若接受 import 期 `definition`/`text_schema` 绑定（C2）→ 188（−2）；三者组合可解释“188/190”：**worker 剔除(+1) + import 2 绑定(−2) + disclosures export(−1) = 188**（或仅 import2 → 188 若 worker 边界不计则 191−2=189，需按用户口径）。本草案主口径为 190（worker 已含、disclosures 不绑、import 待决策）。

### 0.1 复核与第 9 批验证记录（只读复核；依据源码行/CLI 路径/第 9 批 18 个 case；未执行任何变更）

| 复核项 | 结论 | 处理 |
|---|---|---|
| 1a. strategy.validate_frame 4 条（illegal OHLC / invalid daily dates / missing OHLCV columns / nonfinite） | **不可见/被前置遮蔽**：backtest 先走 data.get_history（data.py:385-411 同类检查），通过后才到 _validate_frame（backtest.py:104）；paper/episode 的 validate_frame 异常被 except Exception 换成 `{symbol}: paper/episode hfq history unavailable…` 包装（paper.py:229/episode.py:247）；injected histories 仅内部/单元测试。 | **A1→B10**（4 条） |
| 1b. rotation_targets Price dates must follow the trading calendar | **不可达/遮蔽**：仅 backtest.py:113；close.index 经 validate_frame.equals(expected) 绑定 calendar 连续切片，next_day 与 close.index[i+1] 恒相等。 | **A1→B10**（1 条） |
| 2. run_research `缺少 LLM_MODEL`（agent.py:749） | **不可达**：model_config 对 model 恒回落 `deepseek-flash`（agent.py:77-78）；client 为空时 client_from_env 先报 `缺少模型配置: LLM_MODEL`（agent.py:89-91）；仅 internal 直传 model="" 可达。 | **A1→B6**（1 条） |
| 3. run_research `虚拟盘缺少固定训练案例截止时间`（agent.py:715） | **不可达**：paper._public 对任何合法 session 恒设 start/training_cutoff = evaluation_dates[0]（paper.py:326-327）；paper_runner 只调该路径；仅畸形/手工 initial 可触发。 | **A1→B6**（1 条） |
| 4. run_research `虚拟盘已经完成，没有可推进的决策时点` | **不可达/遮蔽**：paper_runner.py:12-14 每次 run 前 status_session；completed 即 break，不进 run_research（第 9 批 `paper-run-completed` exit0 no-op 实测证实）。 | **A1→B6**（1 条） |
| 5. run_research `工具参数过长`（agent.py:885-886） | **可达（A1 更正）**：非流式 `ask` 的 `ask-tool-args-too-long`：`get_news` arguments>16000 → agent.py:885-886 抛 `工具参数过长`（stdout `- get_news: 工具参数过长`；effects 同文案；exit1 partial）；streamed_message:411-412 的 `模型工具请求超过预算` 仅 stream 模式。第 9 批已关闭。 | **B6→A1→第9批关闭**（1 条） |
| 6. agent.dispatch `缺少当前会话状态或更新字段`（:250）、`虚拟盘决策摘要不可为空`（:231） | **可达**：update_working_state schema 无 required，`{}` 过 validate → dispatch :250（第 9 批 `ask-working-state-empty` 已关）；paper_step `decision_summary="   "` 纯空白过 schema minLength=1、strip 空 → dispatch :231（`paper-run-step-empty-summary` 已关；空串会被 validate 拦）。 | A1（第9批已关 2） |
| 7. paper Dates；`Invalid paper session parameters` | :182 已绑 batch7；A1 的 6 条 create_session 为 ordered/1..1250/completed days/calendar cover/weekly/60 warmup，无重复；:177 仍 B8。`Invalid paper session parameters` 仍 A2（未关）：异常 calendar fixture 如 `[{"x":1}]` 使 pd.to_datetime 抛 TypeError → create_session except → wrapper（pandas 实测）。 | 无误移；invalid params 留 A2 |
| 8. backtest bare / simulate ArithmeticError / Invalid momentum | `run_backtest:raise`(bare) 与 `simulate ArithmeticError` 已在 248 internal waive（不在 190）；`Invalid momentum parameters`/`Invalid momentum schedule` 在 B10（CLI choices + 工具 schema enum + 前置校验）。第 9 批 `backtest-calendar-uncovered` 关闭 Trading calendar 条。 | 已关/已在 B10 |
| 9. `paper-run-completed` / `ask-action-report-plan` | `paper-run-completed` exit0 no-op：runner status_session→completed→break（paper_runner.py:12-14），不进 run_research；无 error id；强化 export run_session/status_session。`ask-action-report-plan` exit0 plan_ready：plan_rebalance{} 由程序生成 plan；render_action_report 走 plans 分支不追加 failure；强化 export render_action_report（验证 45f531e）。 | 无新 id；强化 3 export |

### 0.2 第 9 批关闭与 190→174 对应

第 9 批 238-case 快照（`%TEMP%\oblig-full-sim8\repo`，256 bindings）关闭本草案基线 190 中的 **16 条**：**A1 14 全部**（`工具参数过长` + 2 dispatch + backtest calendar + episode analyze + episode create 3 + paper create 6）+ **A2 2**（`只可引用本轮…案例 ID`、`案例查询不得越过本轮初始观察时间`）。新基线 **174 = A59（A2 48 + A3 11）+ B98 + C17**，与 sim8 最终 174（error 162 + export 11 + env 1）一致；`paper-run-completed` 为 exit0 no-op（强化 run_session/status_session），无 error 义务；`ask-action-report-plan` 强化 render_action_report。

### 0.3 边界变体（新口径 172/174）

- 主口径：190 − 16 = **174**；若剔除第七批 worker 边界 `read_material:result["error"]`（当前含在 256 bindings）→ **175**（+1）；若宽口径绑定 `export:data.get_disclosures` → **173**（−1）；若接受 import 期 `definition`/`text_schema` 绑定（C2）→ **172**（−2）；组合 worker(+1)+import2(−2)+disclosures(−1) = **172**。
- 旧的 **188/190** 是第 9 批前口径（190 基线下的组合 −2）；第 9 批后对应 **172/174**。

## 1. A 类：第 9/10 批可关闭（75 条基线；第 9 批已关 16 → 余 59，保留不 waive）

### 1.1 A1 — 第 9 批（14 条；第 9 批已全部关闭 = 13 条 + `工具参数过长` 更正）

- `error:src/qagent/agent.py#dispatch:raise ValueError("缺少当前会话状态或更新字段")` — 第9批—scripted update_working_state {} / paper_step decision_summary="   "（纯空白；空串被 schema minLength=1 拦，strip 空才到 dispatch） — **第9批已关**（`ask-working-state-empty`）
- `error:src/qagent/agent.py#dispatch:raise ValueError("虚拟盘决策摘要不可为空")` — 第9批—scripted update_working_state {} / paper_step decision_summary="   "（纯空白；空串被 schema minLength=1 拦，strip 空才到 dispatch） — **第9批已关**（`paper-run-step-empty-summary`）
- `error:src/qagent/agent.py#run_research:raise ValueError("工具参数过长")` — 第9批—ask-tool-args-too-long（非流式 ask；get_news 参数>16000→agent.py:885-886；已关） — **第9批已关**（`ask-tool-args-too-long`）
- `error:src/qagent/backtest.py#run_backtest:raise ValueError("Trading calendar does not cover requested ` — 第9批—calendar fixture 不含 next session/范围 — **第9批已关**（`backtest-calendar-uncovered`）
- `error:src/qagent/episode.py#analyze_episode:raise ValueError("Symbol is outside the explicit episode uni` — 第9批—episode analyze（symbol 越出 unit） — **第9批已关**（`episode-run-analyze-bad-symbol`）
- `error:src/qagent/episode.py#create_episode:raise ValueError("Calendar must cover range, warmup, and nex` — 第9批—episode create（calendar/warmup/session/hfq 输入） — **第9批已关**（`episode-create-calendar-short`）
- `error:src/qagent/episode.py#create_episode:raise ValueError("Require 1..1250 execution sessions")` — 第9批—episode create（calendar/warmup/session/hfq 输入） — **第9批已关**（`episode-create-no-sessions`）
- `error:src/qagent/episode.py#create_episode:raise ValueError(f"{symbol}: episode hfq history unavailable` — 第9批—episode create（calendar/warmup/session/hfq 输入） — **第9批已关**（`episode-create-hfq-history`）
- `error:src/qagent/paper.py#create_session:raise ValueError("Insufficient 60-session weekly signal warm` — 第9批—paper create 日期/日历/warmup（ordered/1..1250/completed days/calendar cover/warmup） — **第9批已关**（`paper-create-60-warmup`）
- `error:src/qagent/paper.py#create_session:raise ValueError("Insufficient weekly signal warmup")` — 第9批—paper create 日期/日历/warmup（ordered/1..1250/completed days/calendar cover/warmup） — **第9批已关**（`paper-create-weekly-warmup`）
- `error:src/qagent/paper.py#create_session:raise ValueError("Paper date range must be ordered and at mo` — 第9批—paper create 日期/日历/warmup（ordered/1..1250/completed days/calendar cover/warmup） — **第9批已关**（`paper-create-reversed-dates`）
- `error:src/qagent/paper.py#create_session:raise ValueError("Paper date range must contain 1..1250 trad` — 第9批—paper create 日期/日历/warmup（ordered/1..1250/completed days/calendar cover/warmup） — **第9批已关**（`paper-create-no-sessions`）
- `error:src/qagent/paper.py#create_session:raise ValueError("Paper sessions require completed historica` — 第9批—paper create 日期/日历/warmup（ordered/1..1250/completed days/calendar cover/warmup） — **第9批已关**（`paper-create-today`）
- `error:src/qagent/paper.py#create_session:raise ValueError("Trading calendar must cover the requested ` — 第9批—paper create 日期/日历/warmup（ordered/1..1250/completed days/calendar cover/warmup） — **第9批已关**（`paper-create-short-calendar`）

### 1.2 A2 — 第 10 批 / 低成本新 case（50 条；第 9 批已关 2 → 余 48）

- `error:src/qagent/agent.py#dispatch:raise ValueError("只可引用本轮按时间屏障检索到的案例 ID")` — 第10批—scripted get_run 未检索 id / get_historical_cases as_of 超 cutoff — **第9批已关**（`paper-run-step-bad-case-ids`）
- `error:src/qagent/agent.py#dispatch:raise ValueError("案例查询不得越过本轮初始观察时间")` — 第10批—scripted get_run 未检索 id / get_historical_cases as_of 超 cutoff — **第9批已关**（`paper-run-historical-future`）
- `error:src/qagent/agent.py#streamed_message:raise ValueError("模型工具请求超过预算")` — 第10批—定制 model_responses（finish_reason/缺 id/超预算/超大 content）
- `error:src/qagent/agent.py#streamed_message:raise ValueError("模型工具调用缺少 ID 或名称")` — 第10批—定制 model_responses（finish_reason/缺 id/超预算/超大 content）
- `error:src/qagent/agent.py#streamed_message:raise ValueError("模型输出未完整结束（截断或连接中断），草稿未发布")` — 第10批—定制 model_responses（finish_reason/缺 id/超预算/超大 content）
- `error:src/qagent/agent.py#streamed_message:raise ValueError("模型输出超过上下文预算")` — 第10批—定制 model_responses（finish_reason/缺 id/超预算/超大 content）
- `error:src/qagent/cli.py#_position:raise ValueError("--position 格式为 CODE:QUANTITY:AVAILABLE，例如 ` — 第10批—`plan --position bad`
- `error:src/qagent/data.py#_fetch_tencent_quotes:raise ValueError(f"Tencent realtime quotes failed ({type(exc` — 第10批—quotes.transport_error/hex（get_quotes/plan/review）
- `error:src/qagent/data.py#get_calendar:raise ValueError("Invalid trading calendar")` — 第9/10批—calendar/history fixture（空/重复/坏行/短 calendar）
- `error:src/qagent/data.py#get_calendar:raise ValueError("Trading calendar unavailable")` — 第9/10批—calendar/history fixture（空/重复/坏行/短 calendar）
- `error:src/qagent/data.py#get_etf_allocation:raise ValueError("Trading calendar has insufficient 60-sessi` — 第9/10批—calendar/history fixture（空/重复/坏行/短 calendar）
- `error:src/qagent/data.py#get_etf_allocation:raise ValueError("Trading calendar must cover the previous a` — 第9/10批—calendar/history fixture（空/重复/坏行/短 calendar）
- `error:src/qagent/data.py#get_history:raise ValueError("ETF history is empty or missing required c` — 第9/10批—calendar/history fixture（空/重复/坏行/短 calendar）
- `error:src/qagent/data.py#get_history:raise ValueError("Invalid or duplicate daily dates")` — 第9/10批—calendar/history fixture（空/重复/坏行/短 calendar）
- `error:src/qagent/episode.py#_opportunity:raise ValueError("Opportunity requires a hypothesis or thesi` — 第10批—`episode create --event ""`/`--hypothesis ""`（空线索/空假设）
- `error:src/qagent/episode.py#_opportunity:raise ValueError("Opportunity requires an event, trigger or ` — 第10批—`episode create --event ""`/`--hypothesis ""`（空线索/空假设）
- `error:src/qagent/episode.py#_validate_decision:raise ValueError("A bounded decision rationale is required")` — 第10批—episode_decide：schema 放行的语义分支（rationale/symbol 越界/买卖约束/refs/大 JSON）
- `error:src/qagent/episode.py#_validate_decision:raise ValueError("Decision must be finite JSON within 30000 ` — 第10批—episode_decide：schema 放行的语义分支（rationale/symbol 越界/买卖约束/refs/大 JSON）
- `error:src/qagent/episode.py#_validate_decision:raise ValueError("Symbol is outside the explicit episode uni` — 第10批—episode_decide：schema 放行的语义分支（rationale/symbol 越界/买卖约束/refs/大 JSON）
- `error:src/qagent/episode.py#_validate_decision:raise ValueError("buy requires no position and a positive ta` — 第10批—episode_decide：schema 放行的语义分支（rationale/symbol 越界/买卖约束/refs/大 JSON）
- `error:src/qagent/episode.py#_validate_decision:raise ValueError("increase requires a position and a higher ` — 第10批—episode_decide：schema 放行的语义分支（rationale/symbol 越界/买卖约束/refs/大 JSON）
- `error:src/qagent/episode.py#_validate_decision:raise ValueError("reduce requires a position and a lower tar` — 第10批—episode_decide：schema 放行的语义分支（rationale/symbol 越界/买卖约束/refs/大 JSON）
- `error:src/qagent/episode.py#_validate_decision:raise ValueError("sell requires a position and target_weight` — 第10批—episode_decide：schema 放行的语义分支（rationale/symbol 越界/买卖约束/refs/大 JSON）
- `error:src/qagent/episode.py#_validate_decision:raise ValueError(f"{key} must reference currently available ` — 第10批—episode_decide：schema 放行的语义分支（rationale/symbol 越界/买卖约束/refs/大 JSON）
- `error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("交易须引用实际取得的行情指标")` — 第10批—episode solve 序列（交易无指标/未调查即决策）；时钟两条需 stale fixture（延后确认）
- `error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("先实际调查材料并取得当时指标，再提交决策")` — 第10批—episode solve 序列（交易无指标/未调查即决策）；时钟两条需 stale fixture（延后确认）
- `error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("机会时钟已改变，请从新观察重新运行")` — 第10批—episode solve 序列（交易无指标/未调查即决策）；时钟两条需 stale fixture（延后确认）
- `error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("机会时钟已改变，请从新观察重新运行")~2` — 第10批—episode solve 序列（交易无指标/未调查即决策）；时钟两条需 stale fixture（延后确认）
- `error:src/qagent/materials.py#_fetch:raise ValueError("Compressed transfer unsupported; request a` — 第10批—materials 本地/远端（fetch seam 或本地大文件；见分组）
- `error:src/qagent/materials.py#_fetch:raise ValueError("Document exceeds 10 MB limit")` — 第10批—materials 本地/远端（fetch seam 或本地大文件；见分组）
- `error:src/qagent/materials.py#_fetch:raise ValueError("Document exceeds 10 MB limit")~2` — 第10批—materials 本地/远端（fetch seam 或本地大文件；见分组）
- `error:src/qagent/materials.py#_fetch:raise ValueError("Missing redirect target or too many redire` — 第10批—materials 本地/远端（fetch seam 或本地大文件；见分组）
- `error:src/qagent/materials.py#_fetch:raise ValueError("Too many redirects")` — 第10批—materials 本地/远端（fetch seam 或本地大文件；见分组）
- `error:src/qagent/materials.py#_fetch:raise ValueError(f"Document unavailable: HTTP {response.stat` — 第10批—materials 本地/远端（fetch seam 或本地大文件；见分组）
- `error:src/qagent/materials.py#_parse:raise ValueError("Document exceeds 10 MB limit")` — 第10批—materials 本地/远端（fetch seam 或本地大文件；见分组）
- `error:src/qagent/materials.py#_parse:raise ValueError("Extracted PDF exceeds text limit")` — 第10批—materials 本地/远端（fetch seam 或本地大文件；见分组）
- `error:src/qagent/materials.py#_parse:raise ValueError("No readable HTML paragraphs; page may requ` — 第10批—materials 本地/远端（fetch seam 或本地大文件；见分组）
- `error:src/qagent/materials.py#_parse:raise ValueError("Unsupported document type; use HTML, TXT, ` — 第10批—materials 本地/远端（fetch seam 或本地大文件；见分组）
- `error:src/qagent/materials.py#read_material:raise ValueError("Invalid material location")` — 第10批—materials 本地/远端（fetch seam 或本地大文件；见分组）
- `error:src/qagent/memory.py#_snapshot:raise ValueError("会话摘要格式无效，已从运行原文恢复")` — 第10批—seed 损坏 working_memory.summary（或转 C）
- `error:src/qagent/paper.py#_decimal:raise ValueError("Expected a finite number")` — 第10批—paper create --initial-cash nan/inf（需确认命中 3 条中哪一条；其余可能内部）
- `error:src/qagent/paper.py#_decimal:raise ValueError("Expected a finite number") from None` — 第10批—paper create --initial-cash nan/inf（需确认命中 3 条中哪一条；其余可能内部）
- `error:src/qagent/paper.py#_decimal:raise ValueError("Expected a finite number")~2` — 第10批—paper create --initial-cash nan/inf（需确认命中 3 条中哪一条；其余可能内部）
- `error:src/qagent/paper.py#create_session:raise ValueError("Invalid paper session parameters") from No` — 第10批—paper create + 异常 calendar fixture（如 [{'x':1}] → pd.to_datetime TypeError → except→wrapper；复核更正：可达）
- `error:src/qagent/paper_data.py#_parse_history:raise ValueError("Invalid Tencent hfq OHLCV or date range")` — 第10批—quotes.hex/transport_error（tencent 历史解析错误）
- `error:src/qagent/paper_data.py#_parse_history:raise ValueError("Invalid Tencent hfq daily row")` — 第10批—quotes.hex/transport_error（tencent 历史解析错误）
- `error:src/qagent/paper_data.py#_parse_history:raise ValueError("Tencent hfq OHLCV unavailable; no other pr` — 第10批—quotes.hex/transport_error（tencent 历史解析错误）
- `error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Tencent hfq history unavailable or invalid` — 第10批—quotes.hex/transport_error（tencent 历史解析错误）
- `error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Tencent history response exceeds the size ` — 第10批—quotes.hex/transport_error（tencent 历史解析错误）
- `error:src/qagent/paper_data.py#get_tencent_history:raise ValueError(f"Tencent hfq history failed ({type(exc).__` — 第10批—quotes.hex/transport_error（tencent 历史解析错误）

### 1.3 A3 — 延后 / 高成本 / 待确认（11 条；确认不可达可转 B，成本高可转 C）

- `error:src/qagent/agent.py#run_research:raise ValueError("实验预算耗尽")` — 延后—需超 MAX_EXPERIMENTS 的 scripted 多次 run_backtest（高成本）
- `error:src/qagent/cli.py#main:raise ValueError("来源包超过大小上限")` — 延后—`episode create --source-packet` >2MB 文件（fixture 大）；或第9批 episode create
- `error:src/qagent/data.py#fetch:raise ValueError(f"{symbol}: expected hfq research prices")` — 延后—需 history attrs fixture 扩展（当前 fake_call 不设 attrs）；或转 C
- `error:src/qagent/episode.py#_opportunity:raise ValueError("Opportunity must be bounded finite JSON") ` — 第10批—`episode create --event ""`/`--hypothesis ""`（空线索/空假设）
- `error:src/qagent/episode.py#_review:raise ValueError("Result and counterfactual review requires ` — 延后/待确认—需构造 completed 但无 review 的 seed；可能转入 waive
- `error:src/qagent/episode.py#decide_episode:raise ValueError("Episode attempt limit reached")` — 延后—需 seed/多轮失败（attempt limit）或 stale observation 时钟 fixture
- `error:src/qagent/episode.py#decide_episode:raise ValueError("Stale episode observation; no action execu` — 延后—需 seed/多轮失败（attempt limit）或 stale observation 时钟 fixture
- `error:src/qagent/episode_runtime.py#review_projection:raise ValueError("完整复盘超出单轮上下文预算，需要分段审阅；未截取成已完成复盘")` — 延后—需超大复盘/seed（高成本）
- `error:src/qagent/paper.py#_target:raise ValueError("Paper session has no observable weekly sig` — 延后—需 paper seed（无 weekly signal / attempts / observation 变化）；或第9批 paper run 扩展
- `error:src/qagent/paper.py#step_session:raise ValueError("Paper session audit attempt limit reached"` — 延后—需 paper seed（无 weekly signal / attempts / observation 变化）；或第9批 paper run 扩展
- `error:src/qagent/paper.py#step_session:raise ValueError("Paper session changed after observation; s` — 延后—需 paper seed（无 weekly signal / attempts / observation 变化）；或第9批 paper run 扩展

> A 类基线 75（A1 14 + A2 50 + A3 11）：第 9 批已关 16（A1 14 + A2 2）→ 余 A 59（A2 48 + A3 11）；190 → 174 = A59 + B98 + C17。

## 2. B 类：建议 waive 的精确 id（98 条；B6 12；`工具参数过长` 已移出；其余不变；第二批 waive 草案，待用户批准，未执行）
第二批 waive 草案，待用户批准，未执行）

> 以下每条均为 sim7 `--check` blocking id；按组给 reason 与可复制命令草案（PowerShell 单引号；`<repo>` 替换绝对路径）。**本组未执行**；用户可按组批准/剔除。

### B1（10 条）

```text
error:src/qagent/episode.py#_validate_decision:raise ValueError
error:src/qagent/episode.py#_validate_decision:raise ValueError("A bounded hypothesis is required")
error:src/qagent/episode.py#_validate_decision:raise ValueError("A trade requires a symbol")
error:src/qagent/episode.py#_validate_decision:raise ValueError("Decision must be an object")
error:src/qagent/episode.py#_validate_decision:raise ValueError("Require 3..6 alternatives with actions and
error:src/qagent/episode.py#_validate_decision:raise ValueError("Unsupported episode action")
error:src/qagent/episode.py#_validate_decision:raise ValueError("max_loss_pct must be a percentage in 0..10
error:src/qagent/episode.py#_validate_decision:raise ValueError("target_weight must be in 0..0.6")
error:src/qagent/episode.py#_validate_decision:raise ValueError("uncertainties must be a bounded string lis
error:src/qagent/episode.py#_validate_decision:raise ValueError(f"{name} must be an object")
```

Reason 草案：episode `_validate_decision` 被 agent JSON-schema/validate 先拦截的 10 条（Decision 必须 object、Unsupported action 枚举、A bounded hypothesis、A trade requires symbol、Require 3..6 alternatives、max_loss_pct 0..100 被 schema max30 覆盖、uncertainties bounded list、`{name} must be an object`、target_weight 0..0.6 被 schema 覆盖、bare 防御 raise）：scripted episode_decide 参数先经 agent.validate（agent.py:170-201），这些分支在 `_validate_decision` 之前已由 expected/object/enum/range/text/unknown 等模板拒绝；无 CLI 可绕过路径。

```powershell
rust-anything obligations waive 'error:src/qagent/episode.py#_validate_decision:raise ValueError' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("A bounded hypothesis is required")' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("A trade requires a symbol")' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("Decision must be an object")' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("Require 3..6 alternatives with actions and' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("Unsupported episode action")' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("max_loss_pct must be a percentage in 0..10' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("target_weight must be in 0..0.6")' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("uncertainties must be a bounded string lis' 'error:src/qagent/episode.py#_validate_decision:raise ValueError(f"{name} must be an object")' --reason 'episode `_validate_decision` 被 agent JSON-schema/validate 先拦截的 10 条（Decision 必须 object、Unsupported action 枚举、A bounded hypothesis、A trade requires symbol、Require 3..6 alternatives、max_loss_pct 0..100 被 schema max30 覆盖、uncertainties bounded list、`{name} must be an object`、target_weight 0..0.6 被 schema 覆盖、bare 防御 raise）：scripted episode_decide 参数先经 agent.validate（agent.py:170-201），这些分支在 `_validate_decision` 之前已由 expected/object/enum/range/text/unknown 等模板拒绝；无 CLI 可绕过路径。' --repo '<repo>'
```

### B2（11 条）

```text
error:src/qagent/episode.py#_opportunity:raise ValueError
error:src/qagent/episode.py#_opportunity:raise ValueError("Opportunity must be an object")
error:src/qagent/episode.py#_source_snapshot:raise ValueError("Episode evidence archive unavailable; expl
error:src/qagent/episode.py#_source_snapshot:raise ValueError("Evidence archive exceeds size limit")
error:src/qagent/episode.py#_source_snapshot:raise ValueError("Evidence archive exceeds size limit")~2
error:src/qagent/episode.py#_timestamp:raise ValueError
error:src/qagent/episode.py#create_episode:raise ValueError
error:src/qagent/episode.py#create_episode:raise ValueError("Injected histories must exactly cover the 
error:src/qagent/episode.py#create_episode:raise ValueError("history_source must be tencent or akshare"
error:src/qagent/episode.py#create_episode:raise ValueError~2
error:src/qagent/episode.py#create_episode:raise ValueError~3
```

Reason 草案：episode create 内部/被 CLI 前置拦截：`create_episode` 的 bare/~2/~3 为 try/except 内部控制流 bare raise（外部只见 Dates must use / hfq unavailable 包装）；Injected histories 仅内部参数（CLI 无 `--histories`）；history_source 被 argparse `--source` choices 拦截；`_source_snapshot` 三条只用于默认内嵌 archive（缺失/大于2MB；CLI `--source-packet` 走 cli.main 的 2MB 上限，且不经过该默认分支）；`_timestamp` bare 防御；`_opportunity` object/bare（CLI create 恒构造 dict；bare 在 try 内被自身捕获）。

```powershell
rust-anything obligations waive 'error:src/qagent/episode.py#_opportunity:raise ValueError' 'error:src/qagent/episode.py#_opportunity:raise ValueError("Opportunity must be an object")' 'error:src/qagent/episode.py#_source_snapshot:raise ValueError("Episode evidence archive unavailable; expl' 'error:src/qagent/episode.py#_source_snapshot:raise ValueError("Evidence archive exceeds size limit")' 'error:src/qagent/episode.py#_source_snapshot:raise ValueError("Evidence archive exceeds size limit")~2' 'error:src/qagent/episode.py#_timestamp:raise ValueError' 'error:src/qagent/episode.py#create_episode:raise ValueError' 'error:src/qagent/episode.py#create_episode:raise ValueError("Injected histories must exactly cover the ' 'error:src/qagent/episode.py#create_episode:raise ValueError("history_source must be tencent or akshare"' 'error:src/qagent/episode.py#create_episode:raise ValueError~2' 'error:src/qagent/episode.py#create_episode:raise ValueError~3' --reason 'episode create 内部/被 CLI 前置拦截：`create_episode` 的 bare/~2/~3 为 try/except 内部控制流 bare raise（外部只见 Dates must use / hfq unavailable 包装）；Injected histories 仅内部参数（CLI 无 `--histories`）；history_source 被 argparse `--source` choices 拦截；`_source_snapshot` 三条只用于默认内嵌 archive（缺失/大于2MB；CLI `--source-packet` 走 cli.main 的 2MB 上限，且不经过该默认分支）；`_timestamp` bare 防御；`_opportunity` object/bare（CLI create 恒构造 dict；bare 在 try 内被自身捕获）。' --repo '<repo>'
```

### B3（9 条）

```text
error:src/qagent/episode.py#_audit_value:raise ValueError
error:src/qagent/episode.py#_load:raise ValueError
error:src/qagent/episode.py#_load:raise ValueError~2
error:src/qagent/episode.py#_persist:raise ValueError("Episode storage limit reached; state was n
error:src/qagent/episode.py#attach_episode_audit:raise ValueError("Episode tool audit is immutable")
error:src/qagent/episode.py#attach_episode_audit:raise ValueError("Unknown episode step")
error:src/qagent/episode.py#attach_episode_audit:raise ValueError("tool_log must be a bounded list")
error:src/qagent/episode.py#set_episode_opportunity:raise ValueError("Episode opportunity is immutable")
error:src/qagent/episode.py#set_episode_opportunity:raise ValueError("Opportunity must be set before the first d
```

Reason 草案：episode 审计/存储防御/无调用者：`attach_episode_audit` 三条（finalize_context 内部审计不变量）、`_audit_value`、`_load`×2、`_persist`（状态损坏/存储上限防御）、`set_episode_opportunity`×2（CLI 无调用者，仅导出/单元测试；run 的 create 内联构造 opportunity）。

```powershell
rust-anything obligations waive 'error:src/qagent/episode.py#_audit_value:raise ValueError' 'error:src/qagent/episode.py#_load:raise ValueError' 'error:src/qagent/episode.py#_load:raise ValueError~2' 'error:src/qagent/episode.py#_persist:raise ValueError("Episode storage limit reached; state was n' 'error:src/qagent/episode.py#attach_episode_audit:raise ValueError("Episode tool audit is immutable")' 'error:src/qagent/episode.py#attach_episode_audit:raise ValueError("Unknown episode step")' 'error:src/qagent/episode.py#attach_episode_audit:raise ValueError("tool_log must be a bounded list")' 'error:src/qagent/episode.py#set_episode_opportunity:raise ValueError("Episode opportunity is immutable")' 'error:src/qagent/episode.py#set_episode_opportunity:raise ValueError("Opportunity must be set before the first d' --reason 'episode 审计/存储防御/无调用者：`attach_episode_audit` 三条（finalize_context 内部审计不变量）、`_audit_value`、`_load`×2、`_persist`（状态损坏/存储上限防御）、`set_episode_opportunity`×2（CLI 无调用者，仅导出/单元测试；run 的 create 内联构造 opportunity）。' --repo '<repo>'
```

### B4（6 条）

```text
error:src/qagent/episode.py#analyze_episode:raise ValueError("lookback must be 1..120")
error:src/qagent/episode.py#decide_episode:raise ValueError("Episode is completed")
error:src/qagent/episode.py#decide_episode:raise ValueError("tool_log must be a list")
error:src/qagent/episode.py#save_episode_review:raise ValueError("Public episode review must be an object")
error:src/qagent/episode.py#save_episode_review:raise ValueError("Public review requires a completed episode
error:src/qagent/episode.py#search_episode_evidence:raise ValueError("Require bounded query and limit 1..10")
```

Reason 草案：episode 其余被 schema/运行器遮蔽：`analyze_episode` lookback 被 schema 60..120 收窄（1..120 分支不可达）；`decide_episode` Episode is completed（completed 时进入 review phase，episode_decide 被 whitelist 排除）、tool_log must be list（内部 list）；`save_episode_review` object（schema review object 先拦截）、requires completed（review phase/outcome 门控后 cursor 必为完成）；`search_episode_evidence` 边界被 schema query<=200/limit1..8 收窄。

```powershell
rust-anything obligations waive 'error:src/qagent/episode.py#analyze_episode:raise ValueError("lookback must be 1..120")' 'error:src/qagent/episode.py#decide_episode:raise ValueError("Episode is completed")' 'error:src/qagent/episode.py#decide_episode:raise ValueError("tool_log must be a list")' 'error:src/qagent/episode.py#save_episode_review:raise ValueError("Public episode review must be an object")' 'error:src/qagent/episode.py#save_episode_review:raise ValueError("Public review requires a completed episode' 'error:src/qagent/episode.py#search_episode_evidence:raise ValueError("Require bounded query and limit 1..10")' --reason 'episode 其余被 schema/运行器遮蔽：`analyze_episode` lookback 被 schema 60..120 收窄（1..120 分支不可达）；`decide_episode` Episode is completed（completed 时进入 review phase，episode_decide 被 whitelist 排除）、tool_log must be list（内部 list）；`save_episode_review` object（schema review object 先拦截）、requires completed（review phase/outcome 门控后 cursor 必为完成）；`search_episode_evidence` 边界被 schema query<=200/limit1..8 收窄。' --repo '<repo>'
```

### B5（4 条）

```text
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("工具不在交易机会白名单")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("本轮只可复盘")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("机会尚在运行，反事实与未来结果未开放")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError((payload.get("last_step") or {}).get("error
```

Reason 草案：episode_runtime dispatch 被 run_research 白名单/阶段遮蔽：`工具不在交易机会白名单`（agent.py:889 白名单先拒）、`本轮只可复盘`（review phase available_tools 只含 observe/outcome/submit_review，decide 不可用）、`机会尚在运行，反事实与未来结果未开放`（decision phase 白名单不含 episode_outcome；early-outcome case 即被 889 拦截）、`(payload…).get("error")` 内部动态包装。

```powershell
rust-anything obligations waive 'error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("工具不在交易机会白名单")' 'error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("本轮只可复盘")' 'error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("机会尚在运行，反事实与未来结果未开放")' 'error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError((payload.get("last_step") or {}).get("error' --reason 'episode_runtime dispatch 被 run_research 白名单/阶段遮蔽：`工具不在交易机会白名单`（agent.py:889 白名单先拒）、`本轮只可复盘`（review phase available_tools 只含 observe/outcome/submit_review，decide 不可用）、`机会尚在运行，反事实与未来结果未开放`（decision phase 白名单不含 episode_outcome；early-outcome case 即被 889 拦截）、`(payload…).get("error")` 内部动态包装。' --repo '<repo>'
```

### B6（12 条）

```text
error:src/qagent/agent.py#dispatch:raise ValueError("仅可召回当前远程会话的历史")
error:src/qagent/agent.py#dispatch:raise ValueError("仅可复盘当前远程会话的方案")
error:src/qagent/agent.py#dispatch:raise ValueError("工具不在白名单中")
error:src/qagent/agent.py#dispatch:raise ValueError("远程会话不开放本机长期记忆管理")
error:src/qagent/agent.py#dispatch:raise ValueError((result.get("last_step") or {}).get("error"
error:src/qagent/agent.py#framework_section:raise ValueError("方法库章节缺失")
error:src/qagent/agent.py#framework_section:raise ValueError("未知方法库章节")
error:src/qagent/agent.py#render_report:raise ValueError()
error:src/qagent/agent.py#run_research:raise ValueError("一次运行只能绑定一个模拟账户")
error:src/qagent/agent.py#run_research:raise ValueError("缺少 LLM_MODEL")
error:src/qagent/agent.py#run_research:raise ValueError("虚拟盘已经完成，没有可推进的决策时点")
error:src/qagent/agent.py#run_research:raise ValueError("虚拟盘缺少固定训练案例截止时间")
```

Reason 草案：agent 内部/远程/遮蔽：`仅可召回当前远程会话的历史`、`仅可复盘当前远程会话的方案`、`远程会话不开放本机长期记忆管理`（远程会话/TUI 路径，离线 CLI 无 remote 会话；TUI 不移植）；`dispatch:工具不在白名单中`（run_research:889 先做 available_tools 白名单）；dispatch 动态 error 包装；`framework_section` 未知章节被 schema enum 拦截、章节缺失为仓库固定方法库内部错误；`render_report` bare 防御；`run_research:一次运行只能绑定一个模拟账户`（同时绑定 paper+episode 为内部/CLI 不可达）。。 **复核更正（lead 指正 + 第9批实证）**：`工具参数过长` 在**非流式 ask** 可达（`ask-tool-args-too-long`：stdout `- get_news: 工具参数过长`；agent.py:885-886），streamed_message:411 的 `模型工具请求超过预算` 只在 stream 模式；该项已从 B6 移回 A1 并由第 9 批关闭，本组不含。其余三条（缺少 LLM_MODEL、虚拟盘已完成、缺训练截止）仍不可达/被更早拦截。

```powershell
rust-anything obligations waive 'error:src/qagent/agent.py#dispatch:raise ValueError("仅可召回当前远程会话的历史")' 'error:src/qagent/agent.py#dispatch:raise ValueError("仅可复盘当前远程会话的方案")' 'error:src/qagent/agent.py#dispatch:raise ValueError("工具不在白名单中")' 'error:src/qagent/agent.py#dispatch:raise ValueError("远程会话不开放本机长期记忆管理")' 'error:src/qagent/agent.py#dispatch:raise ValueError((result.get("last_step") or {}).get("error"' 'error:src/qagent/agent.py#framework_section:raise ValueError("方法库章节缺失")' 'error:src/qagent/agent.py#framework_section:raise ValueError("未知方法库章节")' 'error:src/qagent/agent.py#render_report:raise ValueError()' 'error:src/qagent/agent.py#run_research:raise ValueError("一次运行只能绑定一个模拟账户")' 'error:src/qagent/agent.py#run_research:raise ValueError("缺少 LLM_MODEL")' 'error:src/qagent/agent.py#run_research:raise ValueError("虚拟盘已经完成，没有可推进的决策时点")' 'error:src/qagent/agent.py#run_research:raise ValueError("虚拟盘缺少固定训练案例截止时间")' --reason 'agent 内部/远程/遮蔽：`仅可召回当前远程会话的历史`、`仅可复盘当前远程会话的方案`、`远程会话不开放本机长期记忆管理`（远程会话/TUI 路径，离线 CLI 无 remote 会话；TUI 不移植）；`dispatch:工具不在白名单中`（run_research:889 先做 available_tools 白名单）；dispatch 动态 error 包装；`framework_section` 未知章节被 schema enum 拦截、章节缺失为仓库固定方法库内部错误；`render_report` bare 防御；`run_research:一次运行只能绑定一个模拟账户`（同时绑定 paper+episode 为内部/CLI 不可达）。。 **复核更正（lead 指正 + 第9批实证）**：`工具参数过长` 在**非流式 ask** 可达（`ask-tool-args-too-long`：stdout `- get_news: 工具参数过长`；agent.py:885-886），streamed_message:411 的 `模型工具请求超过预算` 只在 stream 模式；该项已从 B6 移回 A1 并由第 9 批关闭，本组不含。其余三条（缺少 LLM_MODEL、虚拟盘已完成、缺训练截止）仍不可达/被更早拦截。' --repo '<repo>'
```

### B7（12 条）

```text
error:src/qagent/data.py#_call:raise ValueError("Unknown data API")
error:src/qagent/data.py#_fetch_tencent_daily:raise ValueError("Tencent adjusted daily history unavailable
error:src/qagent/data.py#_fetch_tencent_daily:raise ValueError(f"Tencent daily history failed ({type(exc).
error:src/qagent/data.py#_limit:raise ValueError("limit must be 1..50")
error:src/qagent/data.py#_symbol:raise ValueError("symbol must be a six digit code")
error:src/qagent/data.py#get_disclosures:raise ValueError("kind must be company or fund")
error:src/qagent/data.py#get_etf_allocation:raise ValueError("now must be a timezone-aware datetime")
error:src/qagent/data.py#get_history:raise ValueError("Require start <= end and hfq research pric
error:src/qagent/data.py#get_news:raise ValueError("Invalid news query")
error:src/qagent/data.py#get_quotes:raise ValueError("Specify 1..20 unique ETF symbols")
error:src/qagent/data.py#screen_etfs:raise ValueError("limit must be 1..5")
error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Require start <= end and hfq research pric
```

Reason 草案：data 被 schema/调用方前置或内部守卫：`_call Unknown data API`（APIS allow-list；所有 CLI 调用均为已知 API）；`_fetch_tencent_daily`×2（src 内无调用者）；`get_history Require start <= end and hfq research prices`（backtest/etf_allocation/episode/paper 调用前已校验顺序与 hfq）；`get_etf_allocation now must be timezone-aware`（CLI 内部注入 aware now）；`get_quotes Specify 1..20 unique ETF symbols`（SYMBOLS schema min1/max20/uniqueItems/pattern 先拦截）；`get_disclosures kind`（schema enum 先拦截）；`get_news Invalid news query`（schema keyword<=100/days 1..365/limit 1..50 先拦截）；`screen_etfs limit`（schema 1..5 先拦截）；`_limit`/`_symbol`（schema LIMIT 1..50 / pattern 六位先拦截）。

```powershell
rust-anything obligations waive 'error:src/qagent/data.py#_call:raise ValueError("Unknown data API")' 'error:src/qagent/data.py#_fetch_tencent_daily:raise ValueError("Tencent adjusted daily history unavailable' 'error:src/qagent/data.py#_fetch_tencent_daily:raise ValueError(f"Tencent daily history failed ({type(exc).' 'error:src/qagent/data.py#_limit:raise ValueError("limit must be 1..50")' 'error:src/qagent/data.py#_symbol:raise ValueError("symbol must be a six digit code")' 'error:src/qagent/data.py#get_disclosures:raise ValueError("kind must be company or fund")' 'error:src/qagent/data.py#get_etf_allocation:raise ValueError("now must be a timezone-aware datetime")' 'error:src/qagent/data.py#get_history:raise ValueError("Require start <= end and hfq research pric' 'error:src/qagent/data.py#get_news:raise ValueError("Invalid news query")' 'error:src/qagent/data.py#get_quotes:raise ValueError("Specify 1..20 unique ETF symbols")' 'error:src/qagent/data.py#screen_etfs:raise ValueError("limit must be 1..5")' 'error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Require start <= end and hfq research pric' --reason 'data 被 schema/调用方前置或内部守卫：`_call Unknown data API`（APIS allow-list；所有 CLI 调用均为已知 API）；`_fetch_tencent_daily`×2（src 内无调用者）；`get_history Require start <= end and hfq research prices`（backtest/etf_allocation/episode/paper 调用前已校验顺序与 hfq）；`get_etf_allocation now must be timezone-aware`（CLI 内部注入 aware now）；`get_quotes Specify 1..20 unique ETF symbols`（SYMBOLS schema min1/max20/uniqueItems/pattern 先拦截）；`get_disclosures kind`（schema enum 先拦截）；`get_news Invalid news query`（schema keyword<=100/days 1..365/limit 1..50 先拦截）；`screen_etfs limit`（schema 1..5 先拦截）；`_limit`/`_symbol`（schema LIMIT 1..50 / pattern 六位先拦截）。' --repo '<repo>'
```

### B8（7 条）

```text
error:src/qagent/paper.py#_load:raise ValueError
error:src/qagent/paper.py#_load:raise ValueError~2
error:src/qagent/paper.py#create_session:raise ValueError
error:src/qagent/paper.py#create_session:raise ValueError("Dates must use YYYY-MM-DD")
error:src/qagent/paper.py#create_session:raise ValueError("Injected histories must cover the fixed te
error:src/qagent/paper.py#create_session:raise ValueError("history_source must be akshare or tencent"
error:src/qagent/paper.py#create_session:raise ValueError~2
```

Reason 草案：paper/paper_data 被 argparse/调用方/内部守卫：create_session 第一条 `Dates must use YYYY-MM-DD`（paper.py:177 非字符串分支，CLI argv 恒 str；:182 已绑）、bare/`~2`（try/except 控制流，外部见包装错误）、Injected histories（非 CLI 参数）、Invalid paper session parameters（仅 injected histories/calendar 的 TypeError/Overflow 包装）、history_source（argparse choices）；`_load`×2（原子写入状态损坏防御）；paper_data `Require start <= end…`（create_session 已校验日期顺序且 provider 以 expected 有序日期调用，仅直接调用可出现）。 **复核更正**：`Invalid paper session parameters` 已由本组移入 A2（异常 calendar fixture 如 [{'x':1}] 可使 data.get_calendar 的 pd.to_datetime 抛 TypeError，被 create_session paper.py:176-208 的 except (TypeError, OverflowError) 捕获 → 该 wrapper；pandas 已实测，见 §0.1）；本组不再含该项。

```powershell
rust-anything obligations waive 'error:src/qagent/paper.py#_load:raise ValueError' 'error:src/qagent/paper.py#_load:raise ValueError~2' 'error:src/qagent/paper.py#create_session:raise ValueError' 'error:src/qagent/paper.py#create_session:raise ValueError("Dates must use YYYY-MM-DD")' 'error:src/qagent/paper.py#create_session:raise ValueError("Injected histories must cover the fixed te' 'error:src/qagent/paper.py#create_session:raise ValueError("history_source must be akshare or tencent"' 'error:src/qagent/paper.py#create_session:raise ValueError~2' --reason 'paper/paper_data 被 argparse/调用方/内部守卫：create_session 第一条 `Dates must use YYYY-MM-DD`（paper.py:177 非字符串分支，CLI argv 恒 str；:182 已绑）、bare/`~2`（try/except 控制流，外部见包装错误）、Injected histories（非 CLI 参数）、Invalid paper session parameters（仅 injected histories/calendar 的 TypeError/Overflow 包装）、history_source（argparse choices）；`_load`×2（原子写入状态损坏防御）；paper_data `Require start <= end…`（create_session 已校验日期顺序且 provider 以 expected 有序日期调用，仅直接调用可出现）。 **复核更正**：`Invalid paper session parameters` 已由本组移入 A2（异常 calendar fixture 如 [{''x'':1}] 可使 data.get_calendar 的 pd.to_datetime 抛 TypeError，被 create_session paper.py:176-208 的 except (TypeError, OverflowError) 捕获 → 该 wrapper；pandas 已实测，见 §0.1）；本组不再含该项。' --repo '<repo>'
```

### B9（13 条）

```text
error:src/qagent/store.py#Store.finish_run:raise ValueError("无效运行状态")
error:src/qagent/store.py#Store.finish_run:raise ValueError("运行不存在")
error:src/qagent/store.py#Store.get_snapshot:raise ValueError("快照不存在")
error:src/qagent/store.py#Store.get_snapshot:raise ValueError("快照哈希校验失败")
error:src/qagent/store.py#Store.memory_add:raise ValueError("pending 必须为布尔值")
error:src/qagent/store.py#Store.memory_add:raise ValueError("无效记忆分类")
error:src/qagent/store.py#Store.memory_list:raise ValueError("无效记忆状态")
error:src/qagent/store.py#Store.pairing_decide:raise ValueError("无效配对决定")
error:src/qagent/store.py#Store.pairing_decide:raise ValueError("配对请求不存在")
error:src/qagent/store.py#Store.pairing_decide:raise ValueError("配对请求已过期或已处理")
error:src/qagent/store.py#Store.pairing_list:raise ValueError("无效配对状态")
error:src/qagent/store.py#Store.record_experiment:raise ValueError("实验状态须为 completed 或 failed")
error:src/qagent/store.py#Store.record_experiment:raise ValueError("成功实验需要快照和有效留出区间")
```

Reason 草案：store 内部/防御/Feishu：`finish_run` 无效状态/运行不存在（CLI 只传合法 status 且 run 刚 create）；`get_snapshot` 快照不存在/哈希校验失败（src 内无调用者；导出项另见 C）；`memory_add` pending bool/无效分类（CLI 无 pending 参数、category argparse choices）；`memory_list` 无效状态（CLI 无 --status，只有 list/pending 两子命令）；`record_experiment` 状态/holdout（backtest 恒 completed+snapshot+holdout）；`pairing_decide`×3/`pairing_list`（Feishu 通道，ADR-001 不移植、CLI 无入口）。

```powershell
rust-anything obligations waive 'error:src/qagent/store.py#Store.finish_run:raise ValueError("无效运行状态")' 'error:src/qagent/store.py#Store.finish_run:raise ValueError("运行不存在")' 'error:src/qagent/store.py#Store.get_snapshot:raise ValueError("快照不存在")' 'error:src/qagent/store.py#Store.get_snapshot:raise ValueError("快照哈希校验失败")' 'error:src/qagent/store.py#Store.memory_add:raise ValueError("pending 必须为布尔值")' 'error:src/qagent/store.py#Store.memory_add:raise ValueError("无效记忆分类")' 'error:src/qagent/store.py#Store.memory_list:raise ValueError("无效记忆状态")' 'error:src/qagent/store.py#Store.pairing_decide:raise ValueError("无效配对决定")' 'error:src/qagent/store.py#Store.pairing_decide:raise ValueError("配对请求不存在")' 'error:src/qagent/store.py#Store.pairing_decide:raise ValueError("配对请求已过期或已处理")' 'error:src/qagent/store.py#Store.pairing_list:raise ValueError("无效配对状态")' 'error:src/qagent/store.py#Store.record_experiment:raise ValueError("实验状态须为 completed 或 failed")' 'error:src/qagent/store.py#Store.record_experiment:raise ValueError("成功实验需要快照和有效留出区间")' --reason 'store 内部/防御/Feishu：`finish_run` 无效状态/运行不存在（CLI 只传合法 status 且 run 刚 create）；`get_snapshot` 快照不存在/哈希校验失败（src 内无调用者；导出项另见 C）；`memory_add` pending bool/无效分类（CLI 无 pending 参数、category argparse choices）；`memory_list` 无效状态（CLI 无 --status，只有 list/pending 两子命令）；`record_experiment` 状态/holdout（backtest 恒 completed+snapshot+holdout）；`pairing_decide`×3/`pairing_list`（Feishu 通道，ADR-001 不移植、CLI 无入口）。' --repo '<repo>'
```

### B10（14 条）

```text
error:src/qagent/backtest.py#run_backtest:raise ValueError("Invalid momentum parameters")
error:src/qagent/cli.py#write_report:raise ValueError("无效的运行 ID")
error:src/qagent/materials.py#read_material:raise ValueError("Material worker failed; document unavailab
error:src/qagent/memory.py#apply_summary:raise ValueError("无效摘要方法")
error:src/qagent/planning.py#_prices:raise ValueError()
error:src/qagent/planning.py#_prices:raise ValueError()~2
error:src/qagent/planning.py#build_plan:raise ArithmeticError("计划违反现金或只做多约束")
error:src/qagent/planning.py#validate_portfolio:raise ValueError()
error:src/qagent/strategy.py#rotation_targets:raise ValueError("Invalid momentum schedule")
error:src/qagent/strategy.py#rotation_targets:raise ValueError("Price dates must follow the trading calend
error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: illegal OHLC")
error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: invalid daily dates")
error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: missing OHLCV columns")
error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: nonfinite, nonpositive price or
```

Reason 草案：其它内部/被前置拦截/无调用者：planning `_prices`×2、`build_plan` ArithmeticError、`validate_portfolio` bare（内部不变量，CLI portfolio 校验先于 build_plan）；`run_backtest Invalid momentum parameters`（argparse lookback choices 20/60/120、top-k choices 1/2、rebalance choices 先拦截）；`rotation_targets Invalid momentum schedule`（同上/backtest 前置）；`memory.apply_summary 无效摘要方法`（内部 method 仅即时/摘录两种，无 CLI 入参）；`cli.write_report 无效的运行 ID`（运行 ID 由 uuid 生成恒有效）；`materials Material worker failed`（子进程非零退出防御，正常 URL 错误走 result.error）。 **本轮复核新增（原 A1→B）**：`validate_frame` 4 条（illegal OHLC / invalid daily dates / missing OHLCV columns / nonfinite/nonpositive）——backtest 先经 data.get_history（data.py:385-411 同类检查）才到 _validate_frame（backtest.py:104）；paper/episode 的 validate_frame 异常被 except Exception 换成 `{symbol}: paper/episode hfq history unavailable…`（paper.py:229/episode.py:247），injected histories 仅内部/单元测试；`rotation_targets Price dates must follow the trading calendar`——close.index 经 validate_frame.equals(expected) 绑定 calendar 连续切片，恒相等（backtest.py:113）；`Invalid momentum schedule` 被 argparse choices + run_backtest 前置校验/工具 schema enum 拦截。另 `run_backtest:raise`(bare) 与 `simulate ArithmeticError` 已在 248 internal waive（不在 190）。

```powershell
rust-anything obligations waive 'error:src/qagent/backtest.py#run_backtest:raise ValueError("Invalid momentum parameters")' 'error:src/qagent/cli.py#write_report:raise ValueError("无效的运行 ID")' 'error:src/qagent/materials.py#read_material:raise ValueError("Material worker failed; document unavailab' 'error:src/qagent/memory.py#apply_summary:raise ValueError("无效摘要方法")' 'error:src/qagent/planning.py#_prices:raise ValueError()' 'error:src/qagent/planning.py#_prices:raise ValueError()~2' 'error:src/qagent/planning.py#build_plan:raise ArithmeticError("计划违反现金或只做多约束")' 'error:src/qagent/planning.py#validate_portfolio:raise ValueError()' 'error:src/qagent/strategy.py#rotation_targets:raise ValueError("Invalid momentum schedule")' 'error:src/qagent/strategy.py#rotation_targets:raise ValueError("Price dates must follow the trading calend' 'error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: illegal OHLC")' 'error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: invalid daily dates")' 'error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: missing OHLCV columns")' 'error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: nonfinite, nonpositive price or' --reason '其它内部/被前置拦截/无调用者：planning `_prices`×2、`build_plan` ArithmeticError、`validate_portfolio` bare（内部不变量，CLI portfolio 校验先于 build_plan）；`run_backtest Invalid momentum parameters`（argparse lookback choices 20/60/120、top-k choices 1/2、rebalance choices 先拦截）；`rotation_targets Invalid momentum schedule`（同上/backtest 前置）；`memory.apply_summary 无效摘要方法`（内部 method 仅即时/摘录两种，无 CLI 入参）；`cli.write_report 无效的运行 ID`（运行 ID 由 uuid 生成恒有效）；`materials Material worker failed`（子进程非零退出防御，正常 URL 错误走 result.error）。 **本轮复核新增（原 A1→B）**：`validate_frame` 4 条（illegal OHLC / invalid daily dates / missing OHLCV columns / nonfinite/nonpositive）——backtest 先经 data.get_history（data.py:385-411 同类检查）才到 _validate_frame（backtest.py:104）；paper/episode 的 validate_frame 异常被 except Exception 换成 `{symbol}: paper/episode hfq history unavailable…`（paper.py:229/episode.py:247），injected histories 仅内部/单元测试；`rotation_targets Price dates must follow the trading calendar`——close.index 经 validate_frame.equals(expected) 绑定 calendar 连续切片，恒相等（backtest.py:113）；`Invalid momentum schedule` 被 argparse choices + run_backtest 前置校验/工具 schema enum 拦截。另 `run_backtest:raise`(bare) 与 `simulate ArithmeticError` 已在 248 internal waive（不在 190）。' --repo '<repo>'
```

## 3. C 类：需用户决策（17 条；不能自动 waive）

### C1 overflow/压缩高成本（6 条）

```text
export:src/qagent/agent.py#compress_memory
error:src/qagent/agent.py#compress_memory:raise ValueError("摘要为空")
error:src/qagent/agent.py#compress_memory:raise ValueError("摘要输出未完整结束或请求了工具")
export:src/qagent/memory.py#apply_summary
export:src/qagent/memory.py#fallback_summary
error:src/qagent/memory.py#apply_summary:raise ValueError("摘要须为1–4000字符")
```

说明：compress_memory 2 条错误 + apply_summary 摘要校验 1 条 error，及对应 3 条 export（compress_memory、apply_summary、fallback_summary）。

若用户批准 waive（替代方案：C1 加 overflow case / C2 接受 import 绑定 / C6 加 stdin case）：

```powershell
rust-anything obligations waive 'export:src/qagent/agent.py#compress_memory' 'error:src/qagent/agent.py#compress_memory:raise ValueError("摘要为空")' 'error:src/qagent/agent.py#compress_memory:raise ValueError("摘要输出未完整结束或请求了工具")' 'export:src/qagent/memory.py#apply_summary' 'export:src/qagent/memory.py#fallback_summary' 'error:src/qagent/memory.py#apply_summary:raise ValueError("摘要须为1–4000字符")' --reason 'compress_memory 2 条错误 + apply_summary 摘要校验 1 条 error，及对应 3 条 export（compress_memory、apply_summary、fallback_summary）（用户批准的替代处理）' --repo '<repo>'
```

### C2 import 期 export（2 条）

```text
export:src/qagent/agent.py#definition
export:src/qagent/agent.py#text_schema
```

说明：definition、text_schema：agent.py:127-155 模块级 TOOLS 构造时执行；可按 import 期静态证明绑定（−2）或 waive。

若用户批准 waive（替代方案：C1 加 overflow case / C2 接受 import 绑定 / C6 加 stdin case）：

```powershell
rust-anything obligations waive 'export:src/qagent/agent.py#definition' 'export:src/qagent/agent.py#text_schema' --reason 'definition、text_schema：agent.py:127-155 模块级 TOOLS 构造时执行；可按 import 期静态证明绑定（−2）或 waive（用户批准的替代处理）' --repo '<repo>'
```

### C3 无调用者 export（2 条）

```text
export:src/qagent/store.py#Store.get_snapshot
export:src/qagent/episode.py#set_episode_opportunity
```

说明：Store.get_snapshot、episode.set_episode_opportunity：src 内无调用者，仅导出/单元测试；建议 waive。

若用户批准 waive（替代方案：C1 加 overflow case / C2 接受 import 绑定 / C6 加 stdin case）：

```powershell
rust-anything obligations waive 'export:src/qagent/store.py#Store.get_snapshot' 'export:src/qagent/episode.py#set_episode_opportunity' --reason 'Store.get_snapshot、episode.set_episode_opportunity：src 内无调用者，仅导出/单元测试；建议 waive（用户批准的替代处理）' --repo '<repo>'
```

### C4 data export 需 fake_call+成功 case（4 条）

```text
export:src/qagent/data.py#get_disclosures
export:src/qagent/data.py#get_news
export:src/qagent/data.py#get_research_reports
export:src/qagent/data.py#screen_etfs
```

说明：get_disclosures、get_news、get_research_reports、screen_etfs：需 record_original.py fake_call 增加对应 akshare 分支 + fixture 数据 + 成功 case（第10批/后续）。

处理选项：第 10 批加 case/seam 关闭（C4 需 `fake_call` + fixture + 成功 case；C6 需 stdin seam）或用户批准 waive。

### C5 env 录制 seam（1 条）

```text
env:QAGENT_KNOWLEDGE_DIR
```

说明：QAGENT_KNOWLEDGE_DIR：仅 scripts/record_original.py:192 录制 harness 读取，qagent 运行期不读；建议 out-of-scope waive（190→189）。

若用户批准 waive（替代方案：C1 加 overflow case / C2 接受 import 绑定 / C6 加 stdin case）：

```powershell
rust-anything obligations waive 'env:QAGENT_KNOWLEDGE_DIR' --reason 'QAGENT_KNOWLEDGE_DIR：仅 scripts/record_original.py:192 录制 harness 读取，qagent 运行期不读；建议 out-of-scope waive（190→189）（用户批准的替代处理）' --repo '<repo>'
```

### C6 交互 chat 命令路径（2 条）

```text
error:src/qagent/cli.py#_chat_run:raise ValueError("会话 ID 不唯一或不存在")
error:src/qagent/cli.py#main:raise ValueError("待确认记忆 ID 不存在或不唯一")
```

说明：cli._chat_run 会话 ID、main 待确认记忆 ID：chat 交互 `/open`/`/approve` 路径；可加 stdin seam 新 case（第10批延后）或 waive。

处理选项：第 10 批加 case/seam 关闭（C4 需 `fake_call` + fixture + 成功 case；C6 需 stdin seam）或用户批准 waive。

## 4. 分组计数与“地板”估算

| 类别 | 组 | 条数 |
|---|---|---:|

| A | A1 | 14 |

| A | A2 | 50 |

| A | A3 | 11 |

| B | B1 | 10 |

| B | B2 | 11 |

| B | B3 | 9 |

| B | B4 | 6 |

| B | B5 | 4 |

| B | B6 | 12 |

| B | B7 | 12 |

| B | B8 | 7 |

| B | B9 | 13 |

| B | B10 | 14 |

| C | C1 | 6 |

| C | C2 | 2 |

| C | C3 | 2 |

| C | C4 | 4 |

| C | C5 | 1 |

| C | C6 | 2 |

| **基线合计** | — | **190** |
| **第 9 批已关** | A1 14 + A2 2 | **16** |
| **新基线剩余** | A59 + B98 + C17 | **174** |


- **若 A 全部关闭（基线 75；第 9 批已关 16，余 59）**：剩余 **115 = B98 + C17**（第 9 批后新基线 174 = A59 + B98 + C17）。
- **B 获准全部 waive（98）**：剩余 C17；其中 C4 data exports 4 若第 10 批补 fake_call+成功 case 关闭 → **13**；C5 env waive → 12；C2 import2 若接受绑定 → 10；C1 overflow6 若补 overflow case → 4；C3 无调用者2 waive → 2（C6 chat2 若 stdin case 关闭 → 0）。
- **估算地板**：若 A 全关 + B 全 waive + C 按推荐（C4 补 case、C3/C5 waive、C1/C2 按 waive 或补 case 决策、C6 延后）→ 约 **98–115**（保守按 C 全部需 waive/决策 = **111–115**：B98 + C13～C17；若 C1 overflow 6、C2 import2、C4 4、C6 2 全部关闭且 C3/C5 waive → ≈**98**；仅 C4 关闭、其余决策 → **104–111**）。
- **与可达性报告 85–95 的差异**：最终 B=**98**（较初稿 91 +7 净：A1→B +9、B→A2 −1、B→A1 −1（`工具参数过长` 更正）；仍含：episode `_validate_decision` schema 遮蔽 10 条、create/create_session 前置拦截与 bare 控制流、store/internal 等），C 高成本/无调用者/import/chat 13–17 条；故真实地板比 85–95 高约 **3–20**（B98 下界≈98、保守 111–115），除非用户接受 import 期绑定（−2）、overflow 单 case 关 6（−6）、data seam+成功 case 关 4（−4）等额外处理。**188/190**：若用户同时接受 C2 import 绑定（−2）、宽口径 disclosures export（−1）、并剔除 worker 边界（+1）→ 188（见 §0）。
- **必须 waive/attest 才能清零的部分**：B 98（内部/不可达/遮蔽/远程/TUI/Feishu/存储防御/argparse 前置）；C 的 C3 无调用者 2、C5 env1、C1 overflow 6（或补 overflow case）、C2 import2（或接受绑定）、C6 chat2（或 stdin case）、C4 data exports4（或 fake_call+成功 case）；C 类中仅 data exports 有明确后续 case 路径，其余多为“waive 或额外决策”。family 6 已 attest（248 waive 集合不变；ledger 变化后需重跑/重 attest）。
- **未纳入 B 的边界项**：`read_material:raise ValueError(result["error"])` 已在 256 bindings 中（worker 子进程包装层，materials.py:171；Rust 进程内无该层），本清单不计入 174；若审阅剔除 → 175（+1）。`export:data.get_disclosures` 当前不绑（仅校验路径），若宽口径接受 → 173（−1）。`paper.create_session Invalid paper session parameters` 留 A2（可达但第 9 批未关；第 10 批 calendar fixture 验证）。

## 5. 待用户批准的命令草案（汇总）

- B1–B10 各组命令见 §2（共 98 ids；每组独立；**未执行**）。
- C1/C2/C3/C5 的 waive 备用命令见 §3（**未执行**，仅在用户决定 waive 时使用）；C4/C6 建议先走第 10 批 case/seam。
- 执行任一 waive 前：重跑 `obligations --evidence --write` + `--check` 复核 id 仍是 blocking（已被绑定/自动匹配的 id 会被工具以 `nothing to waive: … has a recorded case` 拒绝）；`attest` 始终在 ledger 稳定后最后执行。

## 6. 风险

- 本文件为基于 sim7 的只读分类；A/B/C 为估算/分组判断，个别边界项（A3、B 的 bare raise/遮蔽项）可随用户口径/新 fixture 调整；若把“源码 raise 被执行但外部被包装”的 bare/worker 项计入，则部分 B/A3 可转绑定。
- B 组 waive 理由依赖当前源码行/白名单/schema；代码变更后需复核。C4 需 `record_original.py` 的 `fake_call` 新增新闻/公告/研报/筛选分支 + Rust `fixture.rs`/qagent-data 同步；C1 需构造超窗口/压缩 fixture；C6 需 stdin seam。第 9 批已关闭 A1 14 + A2 2；`paper-run-completed` 为 exit0 no-op（强化 run_session/status_session）；残余基线 190→174。
- `QAGENT_KNOWLEDGE_DIR` env 为录制 seam（scripts/record_original.py:192），建议 waive；`env` 条为 C5。
- 220→238 case 的 Python/Rust 全量 replay 收尾、新 case 重录/改名、ledger 行号变化均可能影响 id；执行前以最新 `--check` 为准。
