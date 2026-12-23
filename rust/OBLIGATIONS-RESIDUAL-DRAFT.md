# Obligations 残余 144 处理草案（最终版；2026-12-23；第十三次模拟基线；第 14 批后；只读分析；待用户批准，未执行）

**性质：分析/提案，未执行**。依据 `%TEMP%\oblig-full-sim9\repo`（253-case、active **271 bindings + 248 waive + 6 attest**）的 `obligations --check --json`：**159 blocking id = error-path 151 + export 7 + env 1**（families 0、waived 248、attested 6、block 159；账目 744 = 66 matched + 271 bound + 248 waived + 159 uncovered）。本文件**不修改** bindings/proposal/toml/evidence，不激活/不 waive/不 attest、不 commit；真实仓库仅修改本文件。

## 0. 数字校验与基线

| 校验 | 数字 |
|---|---:|
| sim13 check blocking（total） | **144** |
| error-path / export / env | **136 / 7 / 1** |
| family blockers | 0（6 attested） |
| waived / attested | 248 / 6 |
| A 可关（A1 only） | **1**（run_research 实验预算耗尽；A2/A3 归零） |
| B 建议 waive | **116** |
| C 需决策/后续 | **27** |
| **A+B+C** | **1+116+27 = 144** ✓ |

| 历史基线 | 构成 | 说明 |
|---|---|---|

| 初始 sim7 | **190** = A75（A1 14 + A2 50 + A3 11）+ B98 + C17 | error 178 + export 11 + env 1（220-case/240 binds） |

| 第 9 批后 sim8 | **174** = A59（A2 48 + A3 11）+ B98 + C17 | 第 9 批关闭 16；238-case/256 binds |

| 第 10 批后 sim9 | **159** = A34（A2 23 + A3 11）+ B101 + C24 | 第 10 批关闭 15；F/G 重分类 |

| 复核后（第 11 批前） | **159** = A13（A2 3 + A3 10）+ B112 + C34 | 复核移动（_validate_decision/clock/read_material/data.fetch/materials） |

| 第 11 批后 sim10 | **152** = A10（A3 10；A2 0）+ B112 + C30 | 第 11 批关闭 7（A2 3 + C7 4） |

| 第 12 批后 sim11 | **148** = A3（A2 1 + A3 2）+ B115 + C30 | 第 12 批关闭 4 A3；A3 复核（attempt→A2、_review/stale×2→B、review_projection/预算→A3） |

| 第 13 批后 sim12 | **146** = A1（run_research 实验预算）+ B115 + C30 | 第 13 批关闭 2（attempt limit + review_projection）；A2/A3 归零 |

| **第 14 批后 sim13（最终版）** | **144** = A1（run_research 实验预算）+ B116 + C27 | 第 14 批关闭 C6 chat 2（`_chat_run`、`main` pending memory；stdin `/open`、`/approve`）；**Too many redirects 复核 C10→B10**（死代码）；C10 10→9、C 28→27、B 115→116；0 export/0 强化；268-case/286 binds |

**边界变体**：主口径 **144**；env waiver → **143**；worker 边界剔除 → **145**；allocation 严格剔除 → **146**；import2 绑定 → **142**；第 15 批已无低成本可达项（A1 实验预算需 13 次 backtest、effects 大；建议保留 A 或转 C/waive；C27 需决策/waive）。

## 0.1 本轮只读复核结论（逐条）

1. **`episode._validate_decision` 余 7 条 → B1（全部被前置）**：`dispatch_episode` 在 :167 先做 `analysis_seen/search_seen` 检查，随后 :171 调 `trajectory.validate_decision(proposed, symbols=initial.symbols, evidence_ids=set(context.evidence), metric_refs=set(context.metrics), portfolio=initial.account)`，再于 :177/:183 做首次买入证据≥2 与交易 metrics 检查；`episode.decide_episode` 才于 :586 调 `_validate_decision`。逐项：`A bounded decision rationale`—trajectory `_text` 要求 strip 后非空且 ≤3000（schema 先拦类型/长度），episode 的 strip/长度检查被先拦；`Symbol outside universe`—trajectory `result['symbol'] not in symbols`（symbols=initial.symbols）先拦；`buy requires no position and positive target`—trajectory 对已有仓位 reject buy、要求 weight>0/非 None；`increase/reduce/sell`—trajectory 用 `_position`（initial.account 含 `actual_weights`，由 `_account_view` 生成，episode.py:283-294）对仓位/实际权重做同值校验，episode 重复；`{key} must reference currently available`—trajectory `_refs`（`_texts` 长度/唯一/未观测/≤160）先拦；其余 schema/对象/枚举/范围项亦被 schema/trajectory 先拦。**注**：increase/reduce 存在 trajectory float `actual_weights` vs episode Decimal `actual` 的极窄舍入边界理论差异，但同一 state/account 同值、CLI 无实际触发，按语义重复归 B。`Decision must be finite JSON within 30000` 已在 B1（16k 参数预算）。→ B1 由 11→**18**。
2. **`dispatch_episode` 余 4 条 → A2 2 + B5 2**：`交易须引用实际取得的行情指标`（有 search+analyze 后 buy/加仓/减仓/卖出 metric_refs=[]，且 buy evidence_ids≥2、weight>0）**可达**；`先实际调查材料并取得当时指标，再提交决策`（fresh episode 首调 episode_decide；:171 检查在 trajectory 之前，schema 允许空 evidence_ids/metric_refs 数组）**可达** → 保留 A2（第 11 批 2 个新 case）。`机会时钟已改变`×2（:153/:165 search/analyze payload.as_of != context.as_of）→ **B5**：search/analyze 仅 decision phase 且 steps 为空可用（steps 非空先报“本轮决策已执行…”；review phase 白名单无 search/analyze）；context.as_of 来自 make_context 的 observe_episode 初始观察，decide 前 state 不变，payload.as_of 恒等；仅外部并发改写 state 可触发（防御性并发守卫，单进程 CLI 不可达）。**`本轮只可复盘` 未绑**（residual 中在 B5；review phase available_tools 只含 observe/outcome/submit_review，agent.py:704-706，episode_decide 被前拒；不改白名单/直调不可达）。→ A2 23→**3**（memory1 + dispatch2）；B5 4→**6**。
3. **`materials` → B10 1 + C10 10**：`read_material: Invalid material location`—`read_material` tool schema `text_schema(2000)`（agent.py:117-118：string、minLength=1、maxLength=2000、location required），空串/非字符串/超长均被 agent.validate 先拦；read_material 只在 dispatch 调用，CLI/tool 不可达；仅 direct Python 调用 → **B10**（A2→B）。其余 10 条 → **C10**：`_fetch` 6（compressed/10MB×2/missing redirect/too many redirects/HTTP status）+ `_parse` 3（No readable HTML paragraphs / Unsupported document type / Extracted PDF exceeds text limit）需远端 HTML/PDF fetch seam（当前无）；`_parse: Document exceeds 10 MB limit` 本地需 >10MB 文件（≥10MB fixture 成本高）。→ A2 materials 11→0；B10 14→15；C 24→34。
4. **`data.py#fetch: expected hfq research prices` → B7（A3→B）**：`fetch` 为 `get_etf_allocation` 内嵌函数（data.py:276-280），仅线程池调用；`get_history` 恒设 `attrs.adjust=adjust='hfq'`（data.py:410-411），`frame.attrs.get('adjust','hfq') != 'hfq'` 恒 false；无 CLI/tool 直接调用者。**`get_etf_allocation: now must be timezone-aware` 已在 B7（确认）**：`get_etf_allocation(now=None)` 由 `_now()` 恒注入 aware UTC，CLI 无 now 入参。→ A3 11→**10**；B7 12→**13**。
5. **`episode._opportunity: Opportunity must be bounded finite JSON` 保留 A3**：仅 `--event`+`--hypothesis` 拼成 opportunity >30000 字节触发；Windows argv 上限 32767，`--event` 约 30k 字符的 case 可能超限/不可靠 → 留 A3（观感成本高；可转 C/waive，已在 §1.2 注明）。
6. **第 11 批关闭（159→152，−7）**：A2 3 条（`memory._snapshot` 摘要格式；`dispatch_episode` 先实际调查、交易须引用行情指标；对应 `memory-export-bad-summary`、`episode-run-decide-without-research`、`episode-run-trade-without-metrics`）与 C7 4 条（`streamed_message`：输出未完整结束/缺 tool ID/工具预算/上下文预算；`a77db5c` chunks 对齐后录 `episode-run-stream-*`；证据在 effects run report `## 运行缺口`，无 tool error、无 usage）全部关闭；**A2 归零、C7 归零**；残余 152 = A10（A3 only）+ B112 + C30。

7. **A3 余 6 条复核（第 12 批后，已并入 148 分类）**：① `episode.decide_episode: Episode attempt limit reached` **可达 → A2（第 13 批低成本）**：`_load` 仅拒 `len(attempts)>2500`（episode.py:108），seed `attempts`=2500 个 `{}` 可通过；`decide_episode` :577 `if len(state["attempts"]) >= 2500: raise`（:578）；dispatch 经 observe→search→analyze→合法 decide 后由 episode.decide_episode 抛出（tool error、run partial）→ 新 case `episode-run-attempt-limit`（seed 复制现有 episode seed + attempts 2500 `{}`，重算 snapshot_id；低风险）。② `episode._review: Result and counterfactual review requires a completed episode` **不可达 → B4**：`_review` 仅由 `review_episode`（episode_outcome，dispatch 仅 review phase 可调）与 `episode_trajectory` 的 `if completed` 调用（episode.py:723）；review phase 由 make_context 的 `initial.status==completed` 判定；active episode 不会进 `_review`。③ `decide_episode: Stale episode observation…` **不可达 → B4**：dispatch 传 `expected_as_of=context["as_of"]`（来自本次 observe 的初始观察）；单 CLI run 内 decide 前 state 不变（decide 后 steps 非空，research 先报“本轮决策已执行…”）；仅并发外部写者可触发，单进程/`_locked` 下无路径。④ `paper.step_session: Paper session changed after observation…` **不可达 → B8**：`expected_as_of` 来自本轮 paper observe 的 `as_of`；`step_session` 在 `_locked` 内重载 state 后比较（paper.py:447-452）；单 run 无并发写者，恒等。⑤ `episode_runtime.review_projection: 完整复盘超出单轮上下文预算…` **留 A3（第 13 批可选）**：`review_projection` 在 `json.dumps(projected)` >110,000 时抛（episode_runtime.py:232-233）；seed 可复制 completed review seed 并膨胀 steps（`_load` 限制 len(steps)==cursor==len(execution_dates)、文件 ≤50MB、snapshot_id 重算；execution_dates 长度在 `_load` 未额外上限，可 seed 约 12–20 步×每步 ~10KB 决策/证据达到阈值；成本中高，但可行）→ 第 13 批可选 case `episode-run-review-projection-over-budget`；若不做则留 A3 或转 C/waive。⑥ `run_research: 实验预算耗尽` **留 A3（延后/高成本）**：`experiments_used > MAX_EXPERIMENTS`（agent.py:883-884；MAX_EXPERIMENTS=12）需 >12 次 run_backtest 工具调用；scripted 13 次可行但 effects/fixture 体积与耗时较大；本轮不做，保留 A3。另 `本轮只可复盘` 仍未绑、在 B5。→ 新计数 **148 = A3（A2 1 + A3 2）+ B115 + C30**。

8. **第 13 批关闭（148→146，−2；A2/A3 归零）**：① `episode.decide_episode: Episode attempt limit reached` ← `episode-run-attempt-limit`（seed `attempts`=2500 `{}`；`_load` 仅拒 >2500 放行；observe→search→analyze→合法 decide 后 :577-578 抛；effects episode_decide result.error、exit1 partial、stdout `本轮未执行新决策…`）；② `episode_runtime.review_projection: 完整复盘超出单轮上下文预算…` ← `episode-run-review-projection-over-budget`（completed seed cursor=1=steps=execution_dates；steps[0].evidence `big-ev` content=110000 字符、decision.evidence_ids=["big-ev"]；base projection 6,744→116,987 >110,000；effects episode_outcome result.error、exit1 partial、stdout `结果与反事实复盘尚未完整保存。`）。残余 **146 = A1（run_research 实验预算耗尽；原 A3 延后/高成本）+ B115 + C30**；**A2/A3 归零**。第 14 批无低成本可达项：A1 实验预算需 >12 次 run_backtest（MAX_EXPERIMENTS=12；agent.py:883-884；effects/fixture 大、耗时），建议保留 A/转 C/waive；C30 为决策/waive（C1 6、C2 2、C3 2、C5 1、C6 2、C8 1、C9 6、C10 10）。

9. **第 14 批关闭（146→144，−2）与最终复核**：① `cli._chat_run: 会话 ID 不唯一或不存在` ← `chat-open-missing-session`（`chat --plain` + `.stdin` `/open zzz-missing`；QAGENT_HOME=rust/qa-seed 无历史 run → 0 匹配；cli.py:146-150 `_chat_run` :149 抛；stderr `错误: 会话 ID 不唯一或不存在`；exit1；effects 仅 DB 元信息）；② `cli.main: 待确认记忆 ID 不存在或不唯一` ← `chat-approve-missing-memory`（`.stdin` `/approve zzz-no-such`；qa-seed pending 无匹配 → 0 个；cli.py:375-382 :380 抛；stderr 同文案；exit1）。→ **C6 归零**。③ **`materials._fetch: Too many redirects` 复核：死代码/不可达 → C10→B10**：`_fetch`（materials.py:52-96）`for hop in range(4)`（hop=0..3）；redirect 分支在 `hop == 3` 时先于 `continue` 抛 `Missing redirect target or too many redirects`（:67），非 redirect 分支只会 `return` 或继续 `raise`；循环不可能正常结束到 :96，故 `raise ValueError("Too many redirects")`（:95）不可达；C10 10→9、C 28→27、B 115→116。→ **最终 144 = A1（run_research 实验预算耗尽）+ B116 + C27**；A 全关（1）→ **143 = B116 + C27**；B 全 waive → **C27**；推荐处理下界≈**116**（仅 B116）；保守 **116–143**；C8+C9+C10 暂缓（1+6+9=16）→ **132–143**。**第 15 批结论：无低成本可达项**；C10 需远端 fetch seam（9）、C9 paper_data wrapper（6）/C8 Rust fixture（1）需宽口径/fixture、C1 overflow（6）、C2 import（2）/C3 无调用者（2）/C5 env（1）决策、A1 高成本（13 次 backtest）；建议收尾进入 waive/决策审批。

## 1. A 类：可关（1 条；仅 A1：run_research 实验预算耗尽；A2/A3 归零）

### 1.1 A1 — 延后/高成本（1 条；建议保留 A 或转 C/waive）

- `error:src/qagent/agent.py#run_research:raise ValueError("实验预算耗尽")` — 延后—需超 MAX_EXPERIMENTS 的 scripted 多次 run_backtest（高成本）

> A 类仅 1 条（A1：run_research `实验预算耗尽`；A2/A3 已归零）。**第 15 批结论：无低成本可达项**——该条需 >12 次 run_backtest（MAX_EXPERIMENTS=12；agent.py:883-884），scripted 13 次可行但 effects/fixture 体积与耗时大；建议保留 A 或转 C/waive。若 A 全关（1）→ **143 = B116 + C27**；B 全 waive → **C27**；C 按推荐处理/waive → 下界≈**116**，保守 **116–143**（C8+C9+C10 暂缓 16 → 132–143）。

## 2. B 类：建议 waive 的精确 id（116 条；第二批 waive 草案，待用户批准，未执行）

> 每条均为 sim9 `--check` blocking id；按组给 reason 与可复制命令（PowerShell 单引号；`<repo>` 替换绝对路径）。**本组未执行**；用户可按组批准/剔除。

### B1（18 条）

```text
error:src/qagent/episode.py#_validate_decision:raise ValueError
error:src/qagent/episode.py#_validate_decision:raise ValueError("A bounded decision rationale is required")
error:src/qagent/episode.py#_validate_decision:raise ValueError("A bounded hypothesis is required")
error:src/qagent/episode.py#_validate_decision:raise ValueError("A trade requires a symbol")
error:src/qagent/episode.py#_validate_decision:raise ValueError("Decision must be an object")
error:src/qagent/episode.py#_validate_decision:raise ValueError("Decision must be finite JSON within 30000 
error:src/qagent/episode.py#_validate_decision:raise ValueError("Require 3..6 alternatives with actions and
error:src/qagent/episode.py#_validate_decision:raise ValueError("Symbol is outside the explicit episode uni
error:src/qagent/episode.py#_validate_decision:raise ValueError("Unsupported episode action")
error:src/qagent/episode.py#_validate_decision:raise ValueError("buy requires no position and a positive ta
error:src/qagent/episode.py#_validate_decision:raise ValueError("increase requires a position and a higher 
error:src/qagent/episode.py#_validate_decision:raise ValueError("max_loss_pct must be a percentage in 0..10
error:src/qagent/episode.py#_validate_decision:raise ValueError("reduce requires a position and a lower tar
error:src/qagent/episode.py#_validate_decision:raise ValueError("sell requires a position and target_weight
error:src/qagent/episode.py#_validate_decision:raise ValueError("target_weight must be in 0..0.6")
error:src/qagent/episode.py#_validate_decision:raise ValueError("uncertainties must be a bounded string lis
error:src/qagent/episode.py#_validate_decision:raise ValueError(f"{key} must reference currently available 
error:src/qagent/episode.py#_validate_decision:raise ValueError(f"{name} must be an object")
```

Reason 草案：episode `_validate_decision` 全部 18 条被 agent JSON-schema + `trajectory.validate_decision`（episode_runtime.py:171；trajectory 先校验 action/symbol/target_weight/持仓动作约束/_text strip/_refs/alternatives（3..6 distinct）/risk_plan/management/uncertainties）+ `run_research` 16000 工具参数预算（Decision finite JSON 30000 先被 :886 拦）前置：逐项对应——rationale 空白/长度被 trajectory `_text`（strip 后非空、≤3000）先拦；symbol 越界被 trajectory `symbol not in symbols` 先拦；buy 的仓位/正权重被 trajectory（已有仓位 reject buy、weight≤0 reject）先拦；increase/reduce/sell 的仓位与目标权重被 trajectory `_position`（initial.account 含 actual_weights，`_account_view` episode.py:283-294 提供）同值比较先拦；`{key} must reference…` 被 trajectory `_refs`（unseen/duplicate/长度≤160）先拦；其余对象/枚举/类型/范围/替代项/不确定性/管理字段均被 schema/validate 或 trajectory 先拦。注：increase/reduce 的 trajectory 用 actual_weights float、episode 用 Decimal actual 计算，存在极窄舍入边界理论差异，但同一 state/account 同值、CLI 无实际触发路径；按语义重复归 B。

```powershell
rust-anything obligations waive 'error:src/qagent/episode.py#_validate_decision:raise ValueError' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("A bounded decision rationale is required")' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("A bounded hypothesis is required")' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("A trade requires a symbol")' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("Decision must be an object")' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("Decision must be finite JSON within 30000 ' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("Require 3..6 alternatives with actions and' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("Symbol is outside the explicit episode uni' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("Unsupported episode action")' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("buy requires no position and a positive ta' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("increase requires a position and a higher ' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("max_loss_pct must be a percentage in 0..10' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("reduce requires a position and a lower tar' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("sell requires a position and target_weight' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("target_weight must be in 0..0.6")' 'error:src/qagent/episode.py#_validate_decision:raise ValueError("uncertainties must be a bounded string lis' 'error:src/qagent/episode.py#_validate_decision:raise ValueError(f"{key} must reference currently available ' 'error:src/qagent/episode.py#_validate_decision:raise ValueError(f"{name} must be an object")' --reason 'episode `_validate_decision` 全部 18 条被 agent JSON-schema + `trajectory.validate_decision`（episode_runtime.py:171；trajectory 先校验 action/symbol/target_weight/持仓动作约束/_text strip/_refs/alternatives（3..6 distinct）/risk_plan/management/uncertainties）+ `run_research` 16000 工具参数预算（Decision finite JSON 30000 先被 :886 拦）前置：逐项对应——rationale 空白/长度被 trajectory `_text`（strip 后非空、≤3000）先拦；symbol 越界被 trajectory `symbol not in symbols` 先拦；buy 的仓位/正权重被 trajectory（已有仓位 reject buy、weight≤0 reject）先拦；increase/reduce/sell 的仓位与目标权重被 trajectory `_position`（initial.account 含 actual_weights，`_account_view` episode.py:283-294 提供）同值比较先拦；`{key} must reference…` 被 trajectory `_refs`（unseen/duplicate/长度≤160）先拦；其余对象/枚举/类型/范围/替代项/不确定性/管理字段均被 schema/validate 或 trajectory 先拦。注：increase/reduce 的 trajectory 用 actual_weights float、episode 用 Decimal actual 计算，存在极窄舍入边界理论差异，但同一 state/account 同值、CLI 无实际触发路径；按语义重复归 B。' --repo '<repo>'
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

Reason 草案：episode create 内部/被 CLI 前置拦截：bare/~2/~3 为 try/except 控制流 bare raise；Injected histories 非 CLI 参数；history_source 被 argparse `--source` choices 拦截；`_source_snapshot` 3 条仅默认内嵌 archive（缺失/>2MB；CLI `--source-packet` 走 cli.main 2MB 上限且不经该默认分支）；`_timestamp` bare；`_opportunity` object/bare（CLI create 恒构造 dict；bare 在 try 内被捕获）。

```powershell
rust-anything obligations waive 'error:src/qagent/episode.py#_opportunity:raise ValueError' 'error:src/qagent/episode.py#_opportunity:raise ValueError("Opportunity must be an object")' 'error:src/qagent/episode.py#_source_snapshot:raise ValueError("Episode evidence archive unavailable; expl' 'error:src/qagent/episode.py#_source_snapshot:raise ValueError("Evidence archive exceeds size limit")' 'error:src/qagent/episode.py#_source_snapshot:raise ValueError("Evidence archive exceeds size limit")~2' 'error:src/qagent/episode.py#_timestamp:raise ValueError' 'error:src/qagent/episode.py#create_episode:raise ValueError' 'error:src/qagent/episode.py#create_episode:raise ValueError("Injected histories must exactly cover the ' 'error:src/qagent/episode.py#create_episode:raise ValueError("history_source must be tencent or akshare"' 'error:src/qagent/episode.py#create_episode:raise ValueError~2' 'error:src/qagent/episode.py#create_episode:raise ValueError~3' --reason 'episode create 内部/被 CLI 前置拦截：bare/~2/~3 为 try/except 控制流 bare raise；Injected histories 非 CLI 参数；history_source 被 argparse `--source` choices 拦截；`_source_snapshot` 3 条仅默认内嵌 archive（缺失/>2MB；CLI `--source-packet` 走 cli.main 2MB 上限且不经该默认分支）；`_timestamp` bare；`_opportunity` object/bare（CLI create 恒构造 dict；bare 在 try 内被捕获）。' --repo '<repo>'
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

Reason 草案：episode 审计/存储防御/无调用者：`attach_episode_audit` 3、`_audit_value`、`_load`×2、`_persist`、`set_episode_opportunity`×2（CLI 无调用者；仅导出/单元测试）。

```powershell
rust-anything obligations waive 'error:src/qagent/episode.py#_audit_value:raise ValueError' 'error:src/qagent/episode.py#_load:raise ValueError' 'error:src/qagent/episode.py#_load:raise ValueError~2' 'error:src/qagent/episode.py#_persist:raise ValueError("Episode storage limit reached; state was n' 'error:src/qagent/episode.py#attach_episode_audit:raise ValueError("Episode tool audit is immutable")' 'error:src/qagent/episode.py#attach_episode_audit:raise ValueError("Unknown episode step")' 'error:src/qagent/episode.py#attach_episode_audit:raise ValueError("tool_log must be a bounded list")' 'error:src/qagent/episode.py#set_episode_opportunity:raise ValueError("Episode opportunity is immutable")' 'error:src/qagent/episode.py#set_episode_opportunity:raise ValueError("Opportunity must be set before the first d' --reason 'episode 审计/存储防御/无调用者：`attach_episode_audit` 3、`_audit_value`、`_load`×2、`_persist`、`set_episode_opportunity`×2（CLI 无调用者；仅导出/单元测试）。' --repo '<repo>'
```

### B4（8 条）

```text
error:src/qagent/episode.py#_review:raise ValueError("Result and counterfactual review requires 
error:src/qagent/episode.py#analyze_episode:raise ValueError("lookback must be 1..120")
error:src/qagent/episode.py#decide_episode:raise ValueError("Episode is completed")
error:src/qagent/episode.py#decide_episode:raise ValueError("Stale episode observation; no action execu
error:src/qagent/episode.py#decide_episode:raise ValueError("tool_log must be a list")
error:src/qagent/episode.py#save_episode_review:raise ValueError("Public episode review must be an object")
error:src/qagent/episode.py#save_episode_review:raise ValueError("Public review requires a completed episode
error:src/qagent/episode.py#search_episode_evidence:raise ValueError("Require bounded query and limit 1..10")
```

Reason 草案：episode 其余被 schema/运行器遮蔽：`analyze_episode` lookback 被 schema 60..120 收窄；`decide_episode` Episode is completed（review phase 白名单排除 decide）、tool_log must be list；`save_episode_review` object（schema review object 先拦）、requires completed（review phase/outcome 门控后 cursor 必完成）；`search_episode_evidence` 边界被 schema query≤200/limit1..8 收窄。 **第 12 批 A3 复核新增**：`episode._review: Result and counterfactual review requires a completed episode`（`_review` 仅由 review_episode/episode_outcome（dispatch 仅 review phase）与 episode_trajectory 的 `if completed` 调用；active 不进入）与 `decide_episode: Stale episode observation…`（dispatch expected_as_of=本次 observe 的 as_of；单 run 内 decide 前 state 不变、decide 后 steps 非空；仅并发外部写者可触发）→ 防御性/阶段守卫，B4。

```powershell
rust-anything obligations waive 'error:src/qagent/episode.py#_review:raise ValueError("Result and counterfactual review requires ' 'error:src/qagent/episode.py#analyze_episode:raise ValueError("lookback must be 1..120")' 'error:src/qagent/episode.py#decide_episode:raise ValueError("Episode is completed")' 'error:src/qagent/episode.py#decide_episode:raise ValueError("Stale episode observation; no action execu' 'error:src/qagent/episode.py#decide_episode:raise ValueError("tool_log must be a list")' 'error:src/qagent/episode.py#save_episode_review:raise ValueError("Public episode review must be an object")' 'error:src/qagent/episode.py#save_episode_review:raise ValueError("Public review requires a completed episode' 'error:src/qagent/episode.py#search_episode_evidence:raise ValueError("Require bounded query and limit 1..10")' --reason 'episode 其余被 schema/运行器遮蔽：`analyze_episode` lookback 被 schema 60..120 收窄；`decide_episode` Episode is completed（review phase 白名单排除 decide）、tool_log must be list；`save_episode_review` object（schema review object 先拦）、requires completed（review phase/outcome 门控后 cursor 必完成）；`search_episode_evidence` 边界被 schema query≤200/limit1..8 收窄。 **第 12 批 A3 复核新增**：`episode._review: Result and counterfactual review requires a completed episode`（`_review` 仅由 review_episode/episode_outcome（dispatch 仅 review phase）与 episode_trajectory 的 `if completed` 调用；active 不进入）与 `decide_episode: Stale episode observation…`（dispatch expected_as_of=本次 observe 的 as_of；单 run 内 decide 前 state 不变、decide 后 steps 非空；仅并发外部写者可触发）→ 防御性/阶段守卫，B4。' --repo '<repo>'
```

### B5（6 条）

```text
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("工具不在交易机会白名单")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("本轮只可复盘")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("机会尚在运行，反事实与未来结果未开放")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("机会时钟已改变，请从新观察重新运行")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("机会时钟已改变，请从新观察重新运行")~2
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError((payload.get("last_step") or {}).get("error
```

Reason 草案：episode_runtime dispatch 被白名单/阶段/单进程时序遮蔽：`工具不在交易机会白名单`（agent.py:889 先拒）、`本轮只可复盘`（**未绑**；review phase available_tools 只含 observe/outcome/submit_review，agent.py:704-706，episode_decide 被前拒）、`机会尚在运行…`（decision phase 白名单不含 episode_outcome）、`(payload…).get("error")` 动态包装；**`机会时钟已改变`×2 → B5（本轮复核 A2→B）**：search/analyze 仅在 decision phase、steps 为空时可用（steps 非空先报“本轮决策已执行…”；review phase 白名单无 search/analyze）；`context['as_of']` 来自 make_context 的 observe_episode 初始观察，state 在 decide 前不变，payload.as_of 恒等；仅外部并发改写 state 才触发（防御性并发守卫，单进程 CLI 不可达）。

```powershell
rust-anything obligations waive 'error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("工具不在交易机会白名单")' 'error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("本轮只可复盘")' 'error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("机会尚在运行，反事实与未来结果未开放")' 'error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("机会时钟已改变，请从新观察重新运行")' 'error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("机会时钟已改变，请从新观察重新运行")~2' 'error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError((payload.get("last_step") or {}).get("error' --reason 'episode_runtime dispatch 被白名单/阶段/单进程时序遮蔽：`工具不在交易机会白名单`（agent.py:889 先拒）、`本轮只可复盘`（**未绑**；review phase available_tools 只含 observe/outcome/submit_review，agent.py:704-706，episode_decide 被前拒）、`机会尚在运行…`（decision phase 白名单不含 episode_outcome）、`(payload…).get("error")` 动态包装；**`机会时钟已改变`×2 → B5（本轮复核 A2→B）**：search/analyze 仅在 decision phase、steps 为空时可用（steps 非空先报“本轮决策已执行…”；review phase 白名单无 search/analyze）；`context[''as_of'']` 来自 make_context 的 observe_episode 初始观察，state 在 decide 前不变，payload.as_of 恒等；仅外部并发改写 state 才触发（防御性并发守卫，单进程 CLI 不可达）。' --repo '<repo>'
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

Reason 草案：agent 内部/远程/遮蔽（`工具参数过长` 已由第 9 批关闭并更正回 A1，不在本组）：远程 3 条（仅可召回/仅可复盘/远程会话不开放记忆管理）；`dispatch:工具不在白名单中`（run_research:889 先拒）；dispatch 动态 error；`framework_section` 未知章节被 schema enum 拦、章节缺失内部；`render_report` bare；`run_research:一次运行只能绑定一个模拟账户`；`缺少 LLM_MODEL`（默认 deepseek-flash + client_from_env 先报缺配置）；`虚拟盘已经完成…`（paper_runner:12-14 先 break）；`虚拟盘缺少固定训练案例截止时间`（paper._public:326-327 恒设 start/training_cutoff）。

```powershell
rust-anything obligations waive 'error:src/qagent/agent.py#dispatch:raise ValueError("仅可召回当前远程会话的历史")' 'error:src/qagent/agent.py#dispatch:raise ValueError("仅可复盘当前远程会话的方案")' 'error:src/qagent/agent.py#dispatch:raise ValueError("工具不在白名单中")' 'error:src/qagent/agent.py#dispatch:raise ValueError("远程会话不开放本机长期记忆管理")' 'error:src/qagent/agent.py#dispatch:raise ValueError((result.get("last_step") or {}).get("error"' 'error:src/qagent/agent.py#framework_section:raise ValueError("方法库章节缺失")' 'error:src/qagent/agent.py#framework_section:raise ValueError("未知方法库章节")' 'error:src/qagent/agent.py#render_report:raise ValueError()' 'error:src/qagent/agent.py#run_research:raise ValueError("一次运行只能绑定一个模拟账户")' 'error:src/qagent/agent.py#run_research:raise ValueError("缺少 LLM_MODEL")' 'error:src/qagent/agent.py#run_research:raise ValueError("虚拟盘已经完成，没有可推进的决策时点")' 'error:src/qagent/agent.py#run_research:raise ValueError("虚拟盘缺少固定训练案例截止时间")' --reason 'agent 内部/远程/遮蔽（`工具参数过长` 已由第 9 批关闭并更正回 A1，不在本组）：远程 3 条（仅可召回/仅可复盘/远程会话不开放记忆管理）；`dispatch:工具不在白名单中`（run_research:889 先拒）；dispatch 动态 error；`framework_section` 未知章节被 schema enum 拦、章节缺失内部；`render_report` bare；`run_research:一次运行只能绑定一个模拟账户`；`缺少 LLM_MODEL`（默认 deepseek-flash + client_from_env 先报缺配置）；`虚拟盘已经完成…`（paper_runner:12-14 先 break）；`虚拟盘缺少固定训练案例截止时间`（paper._public:326-327 恒设 start/training_cutoff）。' --repo '<repo>'
```

### B7（13 条）

```text
error:src/qagent/data.py#_call:raise ValueError("Unknown data API")
error:src/qagent/data.py#_fetch_tencent_daily:raise ValueError("Tencent adjusted daily history unavailable
error:src/qagent/data.py#_fetch_tencent_daily:raise ValueError(f"Tencent daily history failed ({type(exc).
error:src/qagent/data.py#_limit:raise ValueError("limit must be 1..50")
error:src/qagent/data.py#_symbol:raise ValueError("symbol must be a six digit code")
error:src/qagent/data.py#fetch:raise ValueError(f"{symbol}: expected hfq research prices")
error:src/qagent/data.py#get_disclosures:raise ValueError("kind must be company or fund")
error:src/qagent/data.py#get_etf_allocation:raise ValueError("now must be a timezone-aware datetime")
error:src/qagent/data.py#get_history:raise ValueError("Require start <= end and hfq research pric
error:src/qagent/data.py#get_news:raise ValueError("Invalid news query")
error:src/qagent/data.py#get_quotes:raise ValueError("Specify 1..20 unique ETF symbols")
error:src/qagent/data.py#screen_etfs:raise ValueError("limit must be 1..5")
error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Require start <= end and hfq research pric
```

Reason 草案：data 被 schema/调用方前置或内部守卫：`_call Unknown data API`（APIS allow-list）；`_fetch_tencent_daily`×2（无调用者）；`get_history Require start <= end and hfq research prices`（调用方先校验）；`get_etf_allocation now must be timezone-aware`（**复核确认 B7**：`get_etf_allocation(now=None)` 由 `_now()` 恒注入 aware UTC，CLI 无 now 入参）；`get_quotes Specify 1..20 unique ETF symbols`（SYMBOLS schema 先拦）；`get_disclosures kind`（schema enum）；`get_news Invalid news query`（schema 先拦）；`screen_etfs limit`（schema 1..5 先拦）；`_limit`/`_symbol`（schema 先拦）；**`data.fetch: expected hfq research prices` → B7（本轮复核 A3→B）**：`fetch` 是 `get_etf_allocation` 内嵌函数（data.py:276-280），仅由线程池调用；`get_history` 恒设 `attrs.adjust=adjust='hfq'`（data.py:410-411），`frame.attrs.get('adjust','hfq') != 'hfq'` 恒 false；无 CLI/tool 直接调用者。

```powershell
rust-anything obligations waive 'error:src/qagent/data.py#_call:raise ValueError("Unknown data API")' 'error:src/qagent/data.py#_fetch_tencent_daily:raise ValueError("Tencent adjusted daily history unavailable' 'error:src/qagent/data.py#_fetch_tencent_daily:raise ValueError(f"Tencent daily history failed ({type(exc).' 'error:src/qagent/data.py#_limit:raise ValueError("limit must be 1..50")' 'error:src/qagent/data.py#_symbol:raise ValueError("symbol must be a six digit code")' 'error:src/qagent/data.py#fetch:raise ValueError(f"{symbol}: expected hfq research prices")' 'error:src/qagent/data.py#get_disclosures:raise ValueError("kind must be company or fund")' 'error:src/qagent/data.py#get_etf_allocation:raise ValueError("now must be a timezone-aware datetime")' 'error:src/qagent/data.py#get_history:raise ValueError("Require start <= end and hfq research pric' 'error:src/qagent/data.py#get_news:raise ValueError("Invalid news query")' 'error:src/qagent/data.py#get_quotes:raise ValueError("Specify 1..20 unique ETF symbols")' 'error:src/qagent/data.py#screen_etfs:raise ValueError("limit must be 1..5")' 'error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Require start <= end and hfq research pric' --reason 'data 被 schema/调用方前置或内部守卫：`_call Unknown data API`（APIS allow-list）；`_fetch_tencent_daily`×2（无调用者）；`get_history Require start <= end and hfq research prices`（调用方先校验）；`get_etf_allocation now must be timezone-aware`（**复核确认 B7**：`get_etf_allocation(now=None)` 由 `_now()` 恒注入 aware UTC，CLI 无 now 入参）；`get_quotes Specify 1..20 unique ETF symbols`（SYMBOLS schema 先拦）；`get_disclosures kind`（schema enum）；`get_news Invalid news query`（schema 先拦）；`screen_etfs limit`（schema 1..5 先拦）；`_limit`/`_symbol`（schema 先拦）；**`data.fetch: expected hfq research prices` → B7（本轮复核 A3→B）**：`fetch` 是 `get_etf_allocation` 内嵌函数（data.py:276-280），仅由线程池调用；`get_history` 恒设 `attrs.adjust=adjust=''hfq''`（data.py:410-411），`frame.attrs.get(''adjust'',''hfq'') != ''hfq''` 恒 false；无 CLI/tool 直接调用者。' --repo '<repo>'
```

### B8（10 条）

```text
error:src/qagent/paper.py#_decimal:raise ValueError("Expected a finite number")
error:src/qagent/paper.py#_decimal:raise ValueError("Expected a finite number") from None
error:src/qagent/paper.py#_load:raise ValueError
error:src/qagent/paper.py#_load:raise ValueError~2
error:src/qagent/paper.py#create_session:raise ValueError
error:src/qagent/paper.py#create_session:raise ValueError("Dates must use YYYY-MM-DD")
error:src/qagent/paper.py#create_session:raise ValueError("Injected histories must cover the fixed te
error:src/qagent/paper.py#create_session:raise ValueError("history_source must be akshare or tencent"
error:src/qagent/paper.py#create_session:raise ValueError~2
error:src/qagent/paper.py#step_session:raise ValueError("Paper session changed after observation; s
```

Reason 草案：paper/paper_data 被 argparse/调用方/内部守卫：create_session 第一条 `Dates must use YYYY-MM-DD`（:177 非字符串；:182 已绑）、bare/~2（控制流）、Injected histories（非 CLI 参数）、history_source（argparse choices）；`_load`×2（状态损坏防御）；`_decimal` 余两条（`:60` bool：CLI float 不产生 bool；`:64` from None：`Decimal(str(float))` 对有限/±inf/nan 均可转换，不抛 ValueError/InvalidOperation → 仅内部非 float 类型可达）；paper_data `Require start <= end and hfq research prices`（create_session 已校验日期顺序、provider 以 expected 有序日期调用，仅直接调用可达）。 **第 12 批 A3 复核新增**：`paper.step_session: Paper session changed after observation…`（expected_as_of 来自本轮 paper observe；_locked 内重载后比较 paper.py:447-452；单 run 无并发写者恒等）→ 防御性并发守卫，B8。

```powershell
rust-anything obligations waive 'error:src/qagent/paper.py#_decimal:raise ValueError("Expected a finite number")' 'error:src/qagent/paper.py#_decimal:raise ValueError("Expected a finite number") from None' 'error:src/qagent/paper.py#_load:raise ValueError' 'error:src/qagent/paper.py#_load:raise ValueError~2' 'error:src/qagent/paper.py#create_session:raise ValueError' 'error:src/qagent/paper.py#create_session:raise ValueError("Dates must use YYYY-MM-DD")' 'error:src/qagent/paper.py#create_session:raise ValueError("Injected histories must cover the fixed te' 'error:src/qagent/paper.py#create_session:raise ValueError("history_source must be akshare or tencent"' 'error:src/qagent/paper.py#create_session:raise ValueError~2' 'error:src/qagent/paper.py#step_session:raise ValueError("Paper session changed after observation; s' --reason 'paper/paper_data 被 argparse/调用方/内部守卫：create_session 第一条 `Dates must use YYYY-MM-DD`（:177 非字符串；:182 已绑）、bare/~2（控制流）、Injected histories（非 CLI 参数）、history_source（argparse choices）；`_load`×2（状态损坏防御）；`_decimal` 余两条（`:60` bool：CLI float 不产生 bool；`:64` from None：`Decimal(str(float))` 对有限/±inf/nan 均可转换，不抛 ValueError/InvalidOperation → 仅内部非 float 类型可达）；paper_data `Require start <= end and hfq research prices`（create_session 已校验日期顺序、provider 以 expected 有序日期调用，仅直接调用可达）。 **第 12 批 A3 复核新增**：`paper.step_session: Paper session changed after observation…`（expected_as_of 来自本轮 paper observe；_locked 内重载后比较 paper.py:447-452；单 run 无并发写者恒等）→ 防御性并发守卫，B8。' --repo '<repo>'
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

Reason 草案：store 内部/防御/Feishu：`finish_run` 无效状态/运行不存在；`get_snapshot` 快照不存在/哈希校验失败（无调用者；export 见 C3）；`memory_add` pending bool/无效分类；`memory_list` 无效状态；`record_experiment` 状态/holdout；`pairing_decide`×3/`pairing_list`（Feishu，ADR-001 不移植）。

```powershell
rust-anything obligations waive 'error:src/qagent/store.py#Store.finish_run:raise ValueError("无效运行状态")' 'error:src/qagent/store.py#Store.finish_run:raise ValueError("运行不存在")' 'error:src/qagent/store.py#Store.get_snapshot:raise ValueError("快照不存在")' 'error:src/qagent/store.py#Store.get_snapshot:raise ValueError("快照哈希校验失败")' 'error:src/qagent/store.py#Store.memory_add:raise ValueError("pending 必须为布尔值")' 'error:src/qagent/store.py#Store.memory_add:raise ValueError("无效记忆分类")' 'error:src/qagent/store.py#Store.memory_list:raise ValueError("无效记忆状态")' 'error:src/qagent/store.py#Store.pairing_decide:raise ValueError("无效配对决定")' 'error:src/qagent/store.py#Store.pairing_decide:raise ValueError("配对请求不存在")' 'error:src/qagent/store.py#Store.pairing_decide:raise ValueError("配对请求已过期或已处理")' 'error:src/qagent/store.py#Store.pairing_list:raise ValueError("无效配对状态")' 'error:src/qagent/store.py#Store.record_experiment:raise ValueError("实验状态须为 completed 或 failed")' 'error:src/qagent/store.py#Store.record_experiment:raise ValueError("成功实验需要快照和有效留出区间")' --reason 'store 内部/防御/Feishu：`finish_run` 无效状态/运行不存在；`get_snapshot` 快照不存在/哈希校验失败（无调用者；export 见 C3）；`memory_add` pending bool/无效分类；`memory_list` 无效状态；`record_experiment` 状态/holdout；`pairing_decide`×3/`pairing_list`（Feishu，ADR-001 不移植）。' --repo '<repo>'
```

### B10（16 条）

```text
error:src/qagent/backtest.py#run_backtest:raise ValueError("Invalid momentum parameters")
error:src/qagent/cli.py#write_report:raise ValueError("无效的运行 ID")
error:src/qagent/materials.py#_fetch:raise ValueError("Too many redirects")
error:src/qagent/materials.py#read_material:raise ValueError("Invalid material location")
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

Reason 草案：其它内部/被前置拦截/无调用者：planning `_prices`×2、`build_plan` ArithmeticError、`validate_portfolio` bare；`run_backtest Invalid momentum parameters`（argparse choices 先拦）；`rotation_targets Invalid momentum schedule`（同上/前置）；`strategy.validate_frame` 4（backtest 先经 data.get_history 同类检查；paper/episode 被 wrapper 吞；injected 仅内部）；`rotation_targets Price dates`（validate_frame.equals(expected) 后恒等）；`memory.apply_summary 无效摘要方法`；`cli.write_report 无效运行 ID`；`materials Material worker failed`（子进程非零退出防御）；**`materials read_material Invalid material location` → B10（本轮复核 A2→B）**：`read_material` tool schema `text_schema(2000)`（agent.py:117-118：string/minLength1/maxLength2000，required location），空串/非字符串/超长均被 agent.validate（text length/expected string）先拦；`read_material` 只在 dispatch 被调用，CLI/tool 不可达；仅 direct Python 调用可触发。 **第 14 批复核新增**：`materials._fetch: Too many redirects`（materials.py:95）为死代码——`for hop in range(4)`，hop==3 的 redirect 已先抛 `Missing redirect target or too many redirects`（:67）；非 redirect 分支只 return/raise；循环不能正常结束到 :95；无 CLI/tool 可达。

```powershell
rust-anything obligations waive 'error:src/qagent/backtest.py#run_backtest:raise ValueError("Invalid momentum parameters")' 'error:src/qagent/cli.py#write_report:raise ValueError("无效的运行 ID")' 'error:src/qagent/materials.py#_fetch:raise ValueError("Too many redirects")' 'error:src/qagent/materials.py#read_material:raise ValueError("Invalid material location")' 'error:src/qagent/materials.py#read_material:raise ValueError("Material worker failed; document unavailab' 'error:src/qagent/memory.py#apply_summary:raise ValueError("无效摘要方法")' 'error:src/qagent/planning.py#_prices:raise ValueError()' 'error:src/qagent/planning.py#_prices:raise ValueError()~2' 'error:src/qagent/planning.py#build_plan:raise ArithmeticError("计划违反现金或只做多约束")' 'error:src/qagent/planning.py#validate_portfolio:raise ValueError()' 'error:src/qagent/strategy.py#rotation_targets:raise ValueError("Invalid momentum schedule")' 'error:src/qagent/strategy.py#rotation_targets:raise ValueError("Price dates must follow the trading calend' 'error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: illegal OHLC")' 'error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: invalid daily dates")' 'error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: missing OHLCV columns")' 'error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: nonfinite, nonpositive price or' --reason '其它内部/被前置拦截/无调用者：planning `_prices`×2、`build_plan` ArithmeticError、`validate_portfolio` bare；`run_backtest Invalid momentum parameters`（argparse choices 先拦）；`rotation_targets Invalid momentum schedule`（同上/前置）；`strategy.validate_frame` 4（backtest 先经 data.get_history 同类检查；paper/episode 被 wrapper 吞；injected 仅内部）；`rotation_targets Price dates`（validate_frame.equals(expected) 后恒等）；`memory.apply_summary 无效摘要方法`；`cli.write_report 无效运行 ID`；`materials Material worker failed`（子进程非零退出防御）；**`materials read_material Invalid material location` → B10（本轮复核 A2→B）**：`read_material` tool schema `text_schema(2000)`（agent.py:117-118：string/minLength1/maxLength2000，required location），空串/非字符串/超长均被 agent.validate（text length/expected string）先拦；`read_material` 只在 dispatch 被调用，CLI/tool 不可达；仅 direct Python 调用可触发。 **第 14 批复核新增**：`materials._fetch: Too many redirects`（materials.py:95）为死代码——`for hop in range(4)`，hop==3 的 redirect 已先抛 `Missing redirect target or too many redirects`（:67）；非 redirect 分支只 return/raise；循环不能正常结束到 :95；无 CLI/tool 可达。' --repo '<repo>'
```

## 3. C 类：需用户决策/后续（27 条；不能自动 waive；C6/C7/C4 已关闭；Too many redirects 已移 B10）

### C1 overflow/压缩高成本（6 条）

```text
error:src/qagent/agent.py#compress_memory:raise ValueError("摘要为空")
error:src/qagent/agent.py#compress_memory:raise ValueError("摘要输出未完整结束或请求了工具")
error:src/qagent/memory.py#apply_summary:raise ValueError("摘要须为1–4000字符")
export:src/qagent/agent.py#compress_memory
export:src/qagent/memory.py#apply_summary
export:src/qagent/memory.py#fallback_summary
```

说明：`compress_memory` 2 条 error + apply_summary 摘要 error 1 条，及 export compress_memory/apply_summary/fallback_summary（3 条）；可由 overflow/压缩 case 关闭或 waive。

若用户决定 waive（替代：C1 overflow case / C2 import 绑定 / C7 改流式协议（成功后转 A 第 11 批） / C8 改 Rust fixture / C9 宽口径或改 wrapper / C10 fetch seam 或大 fixture）：

```powershell
rust-anything obligations waive 'error:src/qagent/agent.py#compress_memory:raise ValueError("摘要为空")' 'error:src/qagent/agent.py#compress_memory:raise ValueError("摘要输出未完整结束或请求了工具")' 'error:src/qagent/memory.py#apply_summary:raise ValueError("摘要须为1–4000字符")' 'export:src/qagent/agent.py#compress_memory' 'export:src/qagent/memory.py#apply_summary' 'export:src/qagent/memory.py#fallback_summary' --reason '`compress_memory` 2 条 error + apply_summary 摘要 error 1 条，及 export compress_memory/apply_summary/fallback_summary（3 条）；可由 overflow/压缩 case 关闭或 waive（用户批准的替代处理）' --repo '<repo>'
```

### C2 import 期 export（2 条）

```text
export:src/qagent/agent.py#definition
export:src/qagent/agent.py#text_schema
```

说明：definition、text_schema：agent.py:127-155 模块级 TOOLS 构造时执行；可接受 import 期静态绑定（−2）或 waive。

若用户决定 waive（替代：C1 overflow case / C2 import 绑定 / C7 改流式协议（成功后转 A 第 11 批） / C8 改 Rust fixture / C9 宽口径或改 wrapper / C10 fetch seam 或大 fixture）：

```powershell
rust-anything obligations waive 'export:src/qagent/agent.py#definition' 'export:src/qagent/agent.py#text_schema' --reason 'definition、text_schema：agent.py:127-155 模块级 TOOLS 构造时执行；可接受 import 期静态绑定（−2）或 waive（用户批准的替代处理）' --repo '<repo>'
```

### C3 无调用者 export（2 条）

```text
export:src/qagent/episode.py#set_episode_opportunity
export:src/qagent/store.py#Store.get_snapshot
```

说明：Store.get_snapshot、episode.set_episode_opportunity：src 内无调用者；建议 waive。

若用户决定 waive（替代：C1 overflow case / C2 import 绑定 / C7 改流式协议（成功后转 A 第 11 批） / C8 改 Rust fixture / C9 宽口径或改 wrapper / C10 fetch seam 或大 fixture）：

```powershell
rust-anything obligations waive 'export:src/qagent/episode.py#set_episode_opportunity' 'export:src/qagent/store.py#Store.get_snapshot' --reason 'Store.get_snapshot、episode.set_episode_opportunity：src 内无调用者；建议 waive（用户批准的替代处理）' --repo '<repo>'
```

### C5 env 录制 seam（1 条）

```text
env:QAGENT_KNOWLEDGE_DIR
```

说明：QAGENT_KNOWLEDGE_DIR：仅 scripts/record_original.py 录制 harness 读取；建议 out-of-scope waive（−1）。

若用户决定 waive（替代：C1 overflow case / C2 import 绑定 / C7 改流式协议（成功后转 A 第 11 批） / C8 改 Rust fixture / C9 宽口径或改 wrapper / C10 fetch seam 或大 fixture）：

```powershell
rust-anything obligations waive 'env:QAGENT_KNOWLEDGE_DIR' --reason 'QAGENT_KNOWLEDGE_DIR：仅 scripts/record_original.py 录制 harness 读取；建议 out-of-scope waive（−1）（用户批准的替代处理）' --repo '<repo>'
```

### C6 交互 chat 命令路径（0 条）

```text

```

说明：cli._chat_run 会话 ID、main 待确认记忆 ID：chat 交互 `/open`/`/approve`；需 stdin seam 或 waive。

处理选项：`C6` 需 stdin seam 新 case 或 waive。

### C8 Invalid paper session parameters（需 Rust fixture 支持，待定）（1 条）

```text
error:src/qagent/paper.py#create_session:raise ValueError("Invalid paper session parameters") from No
```

说明：Python 异常 calendar `[{'x':1}]` 使 pd.to_datetime 抛 TypeError → except → wrapper；Rust Fixture::from_value 的 calendar 只接受日期字符串列表、会在加载层先报错 → 需扩展 Rust fixture 才能复现；待定（改 fixture 或 waive）。。

若用户决定 waive（替代：C1 overflow case / C2 import 绑定 / C7 改流式协议（成功后转 A 第 11 批） / C8 改 Rust fixture / C9 宽口径或改 wrapper / C10 fetch seam 或大 fixture）：

```powershell
rust-anything obligations waive 'error:src/qagent/paper.py#create_session:raise ValueError("Invalid paper session parameters") from No' --reason 'Python 异常 calendar `[{''x'':1}]` 使 pd.to_datetime 抛 TypeError → except → wrapper；Rust Fixture::from_value 的 calendar 只接受日期字符串列表、会在加载层先报错 → 需扩展 Rust fixture 才能复现；待定（改 fixture 或 waive）。（用户批准的替代处理）' --repo '<repo>'
```

### C9 paper_data 6 条内层错误被 wrapper 隐藏（6 条）

```text
error:src/qagent/paper_data.py#_parse_history:raise ValueError("Invalid Tencent hfq OHLCV or date range")
error:src/qagent/paper_data.py#_parse_history:raise ValueError("Invalid Tencent hfq daily row")
error:src/qagent/paper_data.py#_parse_history:raise ValueError("Tencent hfq OHLCV unavailable; no other pr
error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Tencent hfq history unavailable or invalid
error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Tencent history response exceeds the size 
error:src/qagent/paper_data.py#get_tencent_history:raise ValueError(f"Tencent hfq history failed ({type(exc).__
```

说明：paper.create_session 的 provider try/except 将 `_parse_history`/`get_tencent_history` 异常换成 `{symbol}: paper history unavailable…`；内层文案不出现在 stdout/stderr/effects；按“raise 执行但消息被 wrapper 隐藏”归 C/边界，不硬绑。。

若用户决定 waive（替代：C1 overflow case / C2 import 绑定 / C7 改流式协议（成功后转 A 第 11 批） / C8 改 Rust fixture / C9 宽口径或改 wrapper / C10 fetch seam 或大 fixture）：

```powershell
rust-anything obligations waive 'error:src/qagent/paper_data.py#_parse_history:raise ValueError("Invalid Tencent hfq OHLCV or date range")' 'error:src/qagent/paper_data.py#_parse_history:raise ValueError("Invalid Tencent hfq daily row")' 'error:src/qagent/paper_data.py#_parse_history:raise ValueError("Tencent hfq OHLCV unavailable; no other pr' 'error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Tencent hfq history unavailable or invalid' 'error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Tencent history response exceeds the size ' 'error:src/qagent/paper_data.py#get_tencent_history:raise ValueError(f"Tencent hfq history failed ({type(exc).__' --reason 'paper.create_session 的 provider try/except 将 `_parse_history`/`get_tencent_history` 异常换成 `{symbol}: paper history unavailable…`；内层文案不出现在 stdout/stderr/effects；按“raise 执行但消息被 wrapper 隐藏”归 C/边界，不硬绑。（用户批准的替代处理）' --repo '<repo>'
```

### C10 materials 远端 seam / 大 fixture（9 条；Too many redirects 已移 B10）

```text
error:src/qagent/materials.py#_fetch:raise ValueError("Compressed transfer unsupported; request a
error:src/qagent/materials.py#_fetch:raise ValueError("Document exceeds 10 MB limit")
error:src/qagent/materials.py#_fetch:raise ValueError("Document exceeds 10 MB limit")~2
error:src/qagent/materials.py#_fetch:raise ValueError("Missing redirect target or too many redire
error:src/qagent/materials.py#_fetch:raise ValueError(f"Document unavailable: HTTP {response.stat
error:src/qagent/materials.py#_parse:raise ValueError("Document exceeds 10 MB limit")
error:src/qagent/materials.py#_parse:raise ValueError("Extracted PDF exceeds text limit")
error:src/qagent/materials.py#_parse:raise ValueError("No readable HTML paragraphs; page may requ
error:src/qagent/materials.py#_parse:raise ValueError("Unsupported document type; use HTML, TXT, 
```

说明：`_fetch` 6 条（compressed/10MB×2/missing redirect/too many redirects/HTTP status）+ `_parse` 3 条（No readable HTML paragraphs / Unsupported document type / Extracted PDF exceeds text limit）需远端 HTML/PDF fetch seam（当前无）；`_parse: Document exceeds 10 MB limit` 需本地 >10MB 文件（≥10MB fixture 成本高）。当前无 materials urlopen seam；归 C，需 seam/大 fixture 或 waive。。

若用户决定 waive（替代：C1 overflow case / C2 import 绑定 / C7 改流式协议（成功后转 A 第 11 批） / C8 改 Rust fixture / C9 宽口径或改 wrapper / C10 fetch seam 或大 fixture）：

```powershell
rust-anything obligations waive 'error:src/qagent/materials.py#_fetch:raise ValueError("Compressed transfer unsupported; request a' 'error:src/qagent/materials.py#_fetch:raise ValueError("Document exceeds 10 MB limit")' 'error:src/qagent/materials.py#_fetch:raise ValueError("Document exceeds 10 MB limit")~2' 'error:src/qagent/materials.py#_fetch:raise ValueError("Missing redirect target or too many redire' 'error:src/qagent/materials.py#_fetch:raise ValueError(f"Document unavailable: HTTP {response.stat' 'error:src/qagent/materials.py#_parse:raise ValueError("Document exceeds 10 MB limit")' 'error:src/qagent/materials.py#_parse:raise ValueError("Extracted PDF exceeds text limit")' 'error:src/qagent/materials.py#_parse:raise ValueError("No readable HTML paragraphs; page may requ' 'error:src/qagent/materials.py#_parse:raise ValueError("Unsupported document type; use HTML, TXT, ' --reason '`_fetch` 6 条（compressed/10MB×2/missing redirect/too many redirects/HTTP status）+ `_parse` 3 条（No readable HTML paragraphs / Unsupported document type / Extracted PDF exceeds text limit）需远端 HTML/PDF fetch seam（当前无）；`_parse: Document exceeds 10 MB limit` 需本地 >10MB 文件（≥10MB fixture 成本高）。当前无 materials urlopen seam；归 C，需 seam/大 fixture 或 waive。（用户批准的替代处理）' --repo '<repo>'
```

> C4（data 四 export）已由第 10 批全部关闭；C7（streamed 4）已由第 11 批关闭（`a77db5c` chunks 对齐），不再计入 C；C 现为 30 = C1 6/C2 2/C3 2/C5 1/C6 2/C8 1/C9 6/C10 10。

## 4. 分组计数与“地板”估算（最终版）

| 类别 | 组 | 条数 |
|---|---|---:|

| A | A1 | 1 |

| B | B1 | 18 |

| B | B2 | 11 |

| B | B3 | 9 |

| B | B4 | 8 |

| B | B5 | 6 |

| B | B6 | 12 |

| B | B7 | 13 |

| B | B8 | 10 |

| B | B9 | 13 |

| B | B10 | 16 |

| C | C1 | 6 |

| C | C2 | 2 |

| C | C3 | 2 |

| C | C5 | 1 |

| C | C8 | 1 |

| C | C9 | 6 |

| C | C10 | 9 |

| **合计** | — | **144** |


- **A 全关（1 = run_research 实验预算耗尽）**：剩余 **143 = B116 + C27**；第 15 批无低成本可达项（该条需 13 次 backtest、effects 大；建议保留 A 或转 C/waive）。
- **B 全 waive（116）**：剩余 C27（C1 6、C2 2、C3 2、C5 1、C8 1、C9 6、C10 9；C6 已关闭、C4/C7 已关闭；Too many redirects 移入 B10）。
- **估算地板**：A 全关 + B 全 waive 后，C27 按推荐：C3/C5 waive（−3）、C2 accept import（−2）、C1 补 overflow case（−6）、C8 改 Rust fixture 或 waive（−1）、C9 宽口径/改 wrapper 或 waive（−6）、C10 fetch seam/大 fixture 或 waive（−9）→ 全部处理/waive 则地板约 **116**（仅 B116）；保守（C 全按 waive/决策）约 **116–143**；C8+C9+C10 暂缓（1+6+9=16）→ **132–143**。
- **与早先 85–95 的差异**：B=116（较初稿 91 +25：第 9 批 A1→B +9、B→A2 −1、工具参数过长 B→A1 −1；第 10 批 Decision +1、decimal2 +2；复核 _validate_decision 7 + clock2 + read_material 1 + data.fetch 1 → 112；第 12 批 _review 1 + decide stale 1 + paper step stale 1 → 115；第 14 批 Too many redirects 死代码 +1 → 116）；C=27（C1 6+C2 2+C3 2+C5 1+C8 1+C9 6+C10 9；C4/C6/C7 已关闭）。故地板约 **116–143**（推荐下界≈116；C8+C9+C10 暂缓 132–143）。
- **必须 waive/attest 才能清零的部分**：B116（内部/不可达/遮蔽/远程/TUI/Feishu/存储防御/argparse/schema/并发守卫/死代码）；C 的 C1 overflow6、C2 import2、C3 无调用者2、C5 env1、C8 invalid1、C9 paper_data6、C10 materials9；A1 实验预算 1 条建议转 C/waive 或保留延后。

## 5. 待用户批准的命令草案（汇总）

- B1–B10 各组命令见 §2（共 116 ids；每组独立；**未执行**）。
- C 组 waive 备用命令见 §3（C1/C2/C3/C5/C8/C9/C10；**未执行**，仅在用户决定 waive 时使用）；C4/C6/C7 已关闭。
- 执行任一 waive 前：重跑 `obligations --evidence --write` + `--check` 复核 id 仍是 blocking；`attest` 始终在 ledger 稳定后最后执行。

## 6. 风险

- 本文件为最终版（sim13 基线 144 + 第 14 批关闭与 Too many redirects 复核）；A/B/C 为估算/分组判断，个别边界项（A1、B 的 bare raise/遮蔽项、C8/C9/C10）可随用户口径/新 fixture/协议调整。
- B 组 waive 理由依赖当前源码行/白名单/schema；代码变更后需复核。C8 需 Rust fixture calendar 类型支持；C9 需改 wrapper 或宽口径；C10 需 materials fetch seam/大 fixture；C1 需 overflow fixture。
- `QAGENT_KNOWLEDGE_DIR` env 为录制 seam（scripts/record_original.py），建议 waive；`env` 条为 C5（→143）。
- 第 14 批 2 条已关闭（chat open/approve stdin）；C6 归零；Too many redirects 死代码 C10→B10；残余 144 = A1（run_research 实验预算）+ B116 + C27；地板 116–143（推荐下界≈116）。
- 第 15 批：无低成本可达项；C10 需远端 fetch seam（9）、C9/C8 需宽口径/fixture（7）、C1 overflow（6）、C2/C3/C5 决策（5）、A1 高成本（1）→ 建议收尾进入 waive/决策审批。
- 266→268 case 的 Python/Rust 全量 replay 收尾、新 case 重录/改名、ledger 行号变化均可能影响 id；执行前以最新 `--check` 为准。
