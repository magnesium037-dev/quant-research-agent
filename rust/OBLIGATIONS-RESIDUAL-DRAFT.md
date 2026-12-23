# Obligations 残余 142 处理草案（最终版；2026-12-23；第十四次模拟基线；第 15 批后；只读分析；待用户批准，未执行）

**性质：分析/提案，未执行**。依据 `%TEMP%\oblig-full-sim9\repo`（253-case、active **271 bindings + 248 waive + 6 attest**）的 `obligations --check --json`：**159 blocking id = error-path 151 + export 7 + env 1**（families 0、waived 248、attested 6、block 159；账目 744 = 66 matched + 271 bound + 248 waived + 159 uncovered）。本文件**不修改** bindings/proposal/toml/evidence，不激活/不 waive/不 attest、不 commit；真实仓库仅修改本文件。 **302-case 快照（第 16 批）：无新增/减少，仍 142 = A0 + B116 + C26**；第 16 批仅增 32 条验收 case（argparse 错误 / 已绑定 paper/episode/plan 行 / 已绑 export），无新绑定、无强化，分类/地板/命令不变。 **337-case 复核（2026-12-23 22:40；第 17/18 批）：仍 288 bindings / 390 uncovered / 396 block、sim 残余 142 = A0+B116+C26 不变**；新增 35 条（嵌套 `--`、paper step/run marker、ENOENT 文案、help/list 等）全部落 argparse/已绑定行/无 obligation 行（ENOENT），不产生新绑定、不覆盖此前 678 uncovered；两次全量 `final-replay-337a/b.log` Python 337/337、Rust 337/337、fallback 0（lead 提供）。
> **第 18 批 C10 关闭（2026-12-24 00:30；348 cases）**：**297 bindings**（288 原样 + 9 C10）；唯一账本 entries=744、cli_cases=348；verify **390→381 uncovered / 396→387 block**（差集恰 9 C10、new-only 0）；sim **133/0 family/waived 248/attested 6/block 133**（error 125 + export 7 + env 1；账目 **744=66+297+248+133**）；残余 **133 = A0 + B116 + C17**（C1 6、C2 2、C3 2、C5 1、C9 6；C4/C6/C7/C8/C10 已关闭；C10 0）；边界 env→132、worker→134、allocation 严格→135、import2→131。实现备注：材料 fixture 辅助最初落在 `scripts/record_original.py` 曾产生 30 条 recorder-harness 扫描项，已移至 `rust/app/tests/material_fixture_recorder.py`（tests 不计入 obligations），账本恢复 744；以本 744/133 口径为准。详见 §7.7。

## 0. 数字校验与基线

| 校验 | 数字 |
|---|---:|
| sim14 check blocking（total） | **142** |
| error-path / export / env | **134 / 7 / 1** |
| family blockers | 0（6 attested） |
| waived / attested | 248 / 6 |
| A 可关 | **0**（A1/A2/A3 全部归零） |
| B 建议 waive | **116** |
| C 需决策/后续 | **26** |
| **A+B+C** | **0+116+26 = 142** ✓ |

| 历史基线 | 构成 | 说明 |
|---|---|---|

| 初始 sim7 | **190** = A75（A1 14 + A2 50 + A3 11）+ B98 + C17 | error 178 + export 11 + env 1（220-case/240 binds） |

| 第 9 批后 sim8 | **174** = A59（A2 48 + A3 11）+ B98 + C17 | 第 9 批关闭 16；238-case/256 binds |

| 第 10 批后 sim9 | **159** = A34（A2 23 + A3 11）+ B101 + C24 | 第 10 批关闭 15；F/G 重分类 |

| 复核后（第 11 批前） | **159** = A13（A2 3 + A3 10）+ B112 + C34 | 复核移动 |

| 第 11 批后 sim10 | **152** = A10（A3 10；A2 0）+ B112 + C30 | 第 11 批关闭 7（A2 3 + C7 4） |

| 第 12 批后 sim11 | **148** = A3（A2 1 + A3 2）+ B115 + C30 | 第 12 批关闭 4 A3；A3 复核 |

| 第 13 批后 sim12 | **146** = A1（run_research 实验预算）+ B115 + C30 | 第 13 批关闭 2（attempt + review_projection）；A2/A3 归零 |

| 第 14 批后 sim13 | **144** = A1（run_research 实验预算）+ B116 + C27 | 第 14 批关闭 C6 chat 2；Too many redirects C10→B10（死代码）；268-case/286 binds |

| **第 15 批后 sim14（最终版）** | **142** = A0 + B116 + C26 | 第 15 批关闭 A1 **run_research 实验预算耗尽**（`ask-experiment-budget`，低成本：单条消息 13 个 run_backtest）+ C8 **Invalid paper session parameters**（`paper-create-invalid-calendar-params`，Rust fixture/data TypeError 对齐）；A1/C8 归零；0 export/0 强化；270-case/288 binds |
| **第 18 批后 sim15（本稿）** | **133** = A0 + B116 + C17 | 第 18 批关闭 C10 9（297 binds；348-case；C10 0）；verify 390→381/387；sim 133/0/133；账目 744=66+297+248+133 |

**第 15 批口径边界变体**（历史；第 18 批后以顶部/§4/§7.7 的 133 为准）：主口径 **142**；env waiver → **141**；worker 边界剔除 → **143**；allocation 严格剔除 → **144**；import2 绑定 → **140**；第 16 批无低成本可达项（C26 需决策/waive；B116 需 waive 审批；A 归零）。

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

10. **第 15 批关闭（144→142，−2；A 归零、C8 关闭）**：① `run_research: 实验预算耗尽` ← `ask-experiment-budget`（单条 assistant 消息 13 个 `run_backtest`：前 12 个 `arguments.start: expected YYYY-MM-DD` 参数校验失败（experiments_used 计到 12），第 13 个 `experiments_used`=13 > MAX_EXPERIMENTS=12，agent.py:881-884 在 dispatcher/参数校验前抛；exit1 partial、stderr 空；stdout failure bullets `- run_backtest: 实验预算耗尽`、`- 工具或实验预算达到上限。`；effects events 13（12 条参数错 + call-12 实验预算耗尽），TABLE experiments 空/0 条实验落库，runs 1 partial）；**A1 复核更正：低成本（单条消息 13 个 run_backtest 即可），已由 case 关闭，不再是高成本/延后项**。② `paper.create_session: Invalid paper session parameters` ← `paper-create-invalid-calendar-params`（fixture `calendar:[{'x':1}]`；Python `pd.to_datetime` TypeError → except (TypeError,OverflowError) → :209 wrapper；Rust：fixture calendar 非字符串 JSON 直通 + qagent-data client 按 pandas 抛 `<class 'dict'> is not convertible to datetime, at position 0`（全 bool 列 `dtype bool cannot be converted...`）+ paper provider 映射对齐；exit1 stderr `错误: Invalid paper session parameters`；stdout 空；effects runs 1 failed/error ValueError）→ **C8 归零**。→ **最终 142 = A0 + B116 + C26**；第 16 批无低成本可达项。
## 1. A 类：归零（0 条）

> A1（1：run_research 实验预算耗尽）由第 15 批 `ask-experiment-budget` 关闭（复核更正：**低成本**，单条消息 13 个 run_backtest 即可；不再是高成本/延后项）；C8（1：paper Invalid paper session parameters）由 `paper-create-invalid-calendar-params` 关闭（Rust fixture/data TypeError 对齐）。**A1/A2/A3 全部归零**；残余 **142 = B116 + C26**。

> **第 16 批结论：无低成本可达项**。C26（C1 6、C2 2、C3 2、C5 1、C9 6、C10 9）需决策/waive 或 fixture/seam/宽口径；B116 为 waive 审批；A 已归零。建议收尾进入 waive/决策审批。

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

## 3. C 类：需用户决策/后续（第 18 批后 **17 条**；C1 6、C2 2、C3 2、C5 1、C9 6；C4/C6/C7/C8/C10 已关闭；Too many redirects 在 B10）

> 第 18 批前为 26 条（含 C10 9）；C10 9 已由 9 个 material case 绑定关闭（见 §7.7），C 组现为 17 条；旧 C10 清单保留在下方“C10 已关闭”块作历史。

### C1 overflow/压缩高成本（6 条）

```text
error:src/qagent/agent.py#compress_memory:raise ValueError("摘要为空")
error:src/qagent/agent.py#compress_memory:raise ValueError("摘要输出未完整结束或请求了工具")
error:src/qagent/memory.py#apply_summary:raise ValueError("摘要须为1–4000字符")
export:src/qagent/agent.py#compress_memory
export:src/qagent/memory.py#apply_summary
export:src/qagent/memory.py#fallback_summary
```

说明：`compress_memory` 2 条 error + apply_summary 摘要 error 1 条，及 export compress_memory/apply_summary/fallback_summary（3 条）；可由 overflow/压缩 case 关闭或 waive。 **verify-impact 精确化**：`摘要输出未完整结束或请求了工具` 由 `compress_finish_null`/`compress_length`/`compress_tool_calls` 3 场景覆盖；`compress_progress_raise_tokens` 为 on_progress 抛错路径；`compression_invalid_fallback` 为 JSONDecodeError；`摘要为空` 可达但无场景（临时探针 Python/Rust 逐字节一致，warning `摘要压缩失败（ValueError）…`、extractive）；`apply_summary: 摘要须为1–4000字符` 在 run_research 路径不可达（validate 先拦；仅直接 API；Rust `qagent-memory` 有同文案单测）；3 个 export 已被 10 个压缩场景执行。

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

### C8 Invalid paper session parameters（需 Rust fixture 支持，待定）（0 条）

```text

```

说明：Python 异常 calendar `[{'x':1}]` 使 pd.to_datetime 抛 TypeError → except → wrapper；Rust Fixture::from_value 的 calendar 只接受日期字符串列表、会在加载层先报错 → 需扩展 Rust fixture 才能复现；待定（改 fixture 或 waive）。。

处理选项：`C6` 需 stdin seam 新 case 或 waive。

### C9 paper_data 6 条内层错误被 wrapper 隐藏（6 条）

```text
error:src/qagent/paper_data.py#_parse_history:raise ValueError("Invalid Tencent hfq OHLCV or date range")
error:src/qagent/paper_data.py#_parse_history:raise ValueError("Invalid Tencent hfq daily row")
error:src/qagent/paper_data.py#_parse_history:raise ValueError("Tencent hfq OHLCV unavailable; no other pr
error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Tencent hfq history unavailable or invalid
error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Tencent history response exceeds the size 
error:src/qagent/paper_data.py#get_tencent_history:raise ValueError(f"Tencent hfq history failed ({type(exc).__
```

说明：paper.create_session 的 provider try/except 将 `_parse_history`/`get_tencent_history` 异常换成 `{symbol}: paper history unavailable…`；内层文案不出现在 stdout/stderr/effects；按“raise 执行但消息被 wrapper 隐藏”归 C/边界，不硬绑。。 **verify-impact 覆盖**：`Invalid Tencent hfq daily row` 无任何测试覆盖；`Invalid Tencent hfq OHLCV or date range` 仅断言 class=ValueError；`Tencent history response exceeds the size limit` 在 Python 被立即折叠、两边均不可观测（http_adapter_test 以 `unavailable or invalid` 覆盖超限行为）；其余已覆盖。

若用户决定 waive（替代：C1 overflow case / C2 import 绑定 / C7 改流式协议（成功后转 A 第 11 批） / C8 改 Rust fixture / C9 宽口径或改 wrapper / C10 fetch seam 或大 fixture）：

```powershell
rust-anything obligations waive 'error:src/qagent/paper_data.py#_parse_history:raise ValueError("Invalid Tencent hfq OHLCV or date range")' 'error:src/qagent/paper_data.py#_parse_history:raise ValueError("Invalid Tencent hfq daily row")' 'error:src/qagent/paper_data.py#_parse_history:raise ValueError("Tencent hfq OHLCV unavailable; no other pr' 'error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Tencent hfq history unavailable or invalid' 'error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Tencent history response exceeds the size ' 'error:src/qagent/paper_data.py#get_tencent_history:raise ValueError(f"Tencent hfq history failed ({type(exc).__' --reason 'paper.create_session 的 provider try/except 将 `_parse_history`/`get_tencent_history` 异常换成 `{symbol}: paper history unavailable…`；内层文案不出现在 stdout/stderr/effects；按“raise 执行但消息被 wrapper 隐藏”归 C/边界，不硬绑。（用户批准的替代处理）' --repo '<repo>'
```

### C10 已关闭（第 18 批；原 9 条 → 0；保留历史 id 清单）

`material` C10 9 条已全部由第 18 批 9 个 case 绑定关闭（288 → 297）；`ask-material-remote-text-ok`/`html-ok` 为 exit0 成功路径（无 C10 error 行；`export:materials.read_material` 已 bound，不强化）。原 9 条 id（均已 closed）：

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

说明：`_fetch` 6 条中 5 条在此关闭（Compressed/10MB header/10MB stream/Missing redirect/HTTP 404），`Too many redirects` 仍 B10（死代码）；`_parse` 4 条关闭（Document 10MB/Extracted PDF/No HTML paragraphs/Unsupported）；`Invalid material location`、`Material worker failed` 仍 B10。`verification`：390→381/387（差集恰 9 C10、new-only 0）；sim 133/0/133；账目 744=66+297+248+133。

## 4. 分组计数与“地板”估算（最终版）

| 类别 | 组 | 条数 |
|---|---|---:|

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

| C | C9 | 6 |

| C | C10 | 9 |

| **合计** | — | **142** |


- **A 归零（0）**：无 A 可关项；第 16 批无低成本可达项（A1 已由 `ask-experiment-budget` 低成本关闭；C8 已由 `paper-create-invalid-calendar-params` 关闭）。
- **B 全 waive（116）**：剩余 C26（C1 6、C2 2、C3 2、C5 1、C9 6、C10 9；C4/C6/C7/C8 已关闭；Too many redirects 在 B10）。
- **估算地板**：B 全 waive 后，C26 按推荐：C3/C5 waive（−3）、C2 accept import（−2）、C1 补 overflow case（−6）、C9 宽口径/改 wrapper 或 waive（−6）、C10 fetch seam/大 fixture 或 waive（−9）→ 全部处理/waive 则地板约 **116**（仅 B116）；保守（C 全按 waive/决策）约 **116–142**；C9+C10 暂缓（6+9=15）→ **131–142**。
- **与早先 85–95 的差异**：B=116（较初稿 91 +25：第 9 批 A1→B +9、B→A2 −1、工具参数过长 B→A1 −1；第 10 批 Decision +1、decimal2 +2；复核 _validate_decision 7 + clock2 + read_material 1 + data.fetch 1 → 112；第 12 批 _review 1 + decide stale 1 + paper step stale 1 → 115；第 14 批 Too many redirects 死代码 +1 → 116）；C=26（C1 6+C2 2+C3 2+C5 1+C9 6+C10 9；C4/C6/C7/C8 已关闭）。故地板约 **116–142**（推荐下界≈116；C9+C10 暂缓 131–142）。
- **必须 waive/attest 才能清零的部分**：B116（内部/不可达/遮蔽/远程/TUI/Feishu/存储防御/argparse/schema/并发守卫/死代码）；C 的 C1 overflow6、C2 import2、C3 无调用者2、C5 env1、C9 paper_data6、C10 materials9；A 已归零。


### 第 18 批后（C10 关闭；唯一 744 口径）
- 残余 **133 = A0 + B116 + C17**；**B 全 waive → C17**（C1 6、C2 2、C3 2、C5 1、C9 6；C10 0）；C 按推荐（C1 overflow case −6、C2 import −2、C3/C5 waive −3、C9 宽口径/wrapper 或 waive −6）→ 下界≈**116**（仅 B116）；保守 **116–133**；C9 暂缓（6）→ **122–133**。
- 边界：env waiver→**132**；worker 剔除→**134**；allocation 严格剔除→**135**；import2 绑定→**131**。
- 实现备注：材料 fixture 辅助最初落在 `scripts/record_original.py` 曾产生 30 条 recorder-harness 扫描项，已移至 `rust/app/tests/material_fixture_recorder.py`（tests 不扫描），账本恢复 744；不影响 133 残余。

## 5. 待用户批准的命令草案（汇总）

- B1–B10 各组命令见 §2（共 116 ids；每组独立；**未执行**）。
- C 组 waive 备用命令见 §3（C1/C2/C3/C5/C9/C10；**未执行**，仅在用户决定 waive 时使用）；C4/C6/C7/C8 已关闭。
- 执行任一 waive 前：重跑 `obligations --evidence --write` + `--check` 复核 id 仍是 blocking；`attest` 始终在 ledger 稳定后最后执行。


> **第 18 批更新**：C10 已关闭，原 C10 waive 命令草案作废（不再需要）；C 组可用命令为 C1/C2/C3/C5/C9（5 组）→ 与 B1–B10（10 组）合计 **15 条**；无需 recorder-harness 命令（已移至 tests、不计入账本）。
## 6. 风险

- 本文件为最终版（sim14 基线 142；A 归零、C8 关闭；Too many redirects 死代码判定）；A/B/C 为估算/分组判断，C9/C10 边界可随用户口径/新 fixture/协议调整。
- B 组 waive 理由依赖当前源码行/白名单/schema；代码变更后需复核。C10 需 app 级 fetch seam/夹具或豁免（模块级已覆盖）；C9 需改 wrapper 或宽口径；C1 需 overflow 场景/豁免。
- `QAGENT_KNOWLEDGE_DIR` env 为录制 seam（scripts/record_original.py），建议 waive；`env` 条为 C5（→141）。
- 第 15 批 2 条已关闭（A1 实验预算低成本 case、C8 invalid calendar params）；A 归零；残余 142 = B116 + C26；地板 116–142（推荐下界≈116；C9+C10 暂缓 131–142）。
- 第 16 批：无低成本可达项；建议收尾进入 B116 批量 waive + C26 决策/豁免审批。
- 266→270 case 的 Python/Rust 全量 replay 收尾、新 case 重录/改名、ledger 行号变化均可能影响 id；执行前以最新 `--check` 为准。

### 第 18 批风险更新
- C10 9 条已由真实 Python `materials._fetch`/`_parse` + fixture loopback 触发（非伪造）并由 Rust 真实 qagent-materials fetch/parse 复核；`ask-material-remote-text-ok`/`html-ok` 为 exit0 成功路径。
- 材料 fixture 辅助已从 `scripts/record_original.py` 移至 `rust/app/tests/material_fixture_recorder.py`（tests 不扫描）；此前临时产生的 30 条 recorder-harness 扫描项已消除，账本恢复 744，无需 waive。
- 真实仓库 evidence 已刷新 348/744、真实 `--check` 678/684；`final-replay-348a/b` 均 Python/Rust 348/348、fallback 0；最终树 `348c` 由 case-recorder 重跑（报告恢复 348/348）。

## 7. 独立复核（verify-impact）更正与收尾清单

### 7.1 A1 复核更正：低成本、已关

- `run_research: 实验预算耗尽`（agent.py:875-884；`if name=='run_backtest': experiments_used+=1; if >MAX_EXPERIMENTS(12): raise`；:951-952 `experiments_used>=12` 追加 `工具或实验预算达到上限。`）**不是高成本**：单条 assistant 消息发 13 个 `run_backtest` 即可——前 12 个参数校验失败（`arguments.start: expected YYYY-MM-DD`，各计使用次数 1..12，无实验落库），第 13 个在参数校验/dispatcher 前触发 `实验预算耗尽`；`ask-experiment-budget` 已录并关闭（exit1 partial、stderr 空、stdout failure bullets、effects events 13 / TABLE experiments 空 / runs 1 partial）。第 16 批无此 A 项。
### 7.2 C1 精确化（overflow/压缩）

- `compress_memory: 摘要输出未完整结束或请求了工具` 由 `compress_finish_null` / `compress_length` / `compress_tool_calls` 3 个场景覆盖；`compress_progress_raise_tokens` 是 on_progress 抛错路径；`compression_invalid_fallback` 是 JSONDecodeError 路径。
- `compress_memory: 摘要为空` **可达但当前无场景**（临时探针 Python/Rust 逐字节一致，warning `摘要压缩失败（ValueError）…`、extractive 回退）；`memory.apply_summary: 摘要须为1–4000字符` 在 run_research 路径**不可达**（agent.validate 先拦；仅直接 API；Rust `qagent-memory` 有同文案单测）。
- 3 个 export（compress_memory/apply_summary/fallback_summary）已被 10 个压缩场景执行；C1 的 6 条 error/export 仍是决策/豁免项（可用场景或豁免关闭）。
### 7.3 C10 模块覆盖与 C9 覆盖缺口

- **C10（9 条）**：9/9 均在 `rust/qagent-materials/tests/` 模块差分覆盖（http 49/parse 73/local 17/140 全过）；“无远端 seam”仅在 **app 层** 成立，app 级关闭仍需夹具或豁免。映射：compressed→`content_encoding_gzip_rejected`；10MB→`size_content_length_over`/`size_streamed_over`/`size_chunked_over` + parse `limit_bytes_*`；redirect→`redirect_missing_location`/`redirect_chain_4_too_many`/`redirect_loop_too_many`；HTTP→`status_404/204/201/500`；parse→`limit_text_pdf_page_over`、`html_no_paragraphs` 等、`unsupported_*`。注意 `/bad-cl` 未列入 read_cases，TLS/代理不在其中。
- **C9（6 条）**：`Invalid Tencent hfq daily row` **无任何测试覆盖**；`Invalid Tencent hfq OHLCV or date range` 仅断言 class=ValueError；`Tencent history response exceeds the size limit` 在 Python 被立即折叠、两边均不可观测（`http_adapter_test` 以 `unavailable or invalid` 覆盖超限行为）；其余已覆盖。仍是宽口径/wrapper 或豁免项。
- **第 18 批更新**：C10 9 条已由 9 个 app 级 remote/local material case 绑定关闭（映射见 §7.7；真实 Python `_fetch`/`_parse` + fixture loopback；Rust 真实 qagent-materials）；`ask-material-remote-text-ok`/`html-ok` exit0 成功；C10 → 0。

### 7.4 未认领回退形态与 known-diff（收尾清单）

- **第 15–17 批收口后（2026-12-23 23:00，337-case）**：此前的 paper `--` 各形态已全部认领并回放（`status/export/step/run` 的 `--`、`paper -- <action>` 前导 `--`、根 `-- paper ...`、`paper step/run -- <任意单 token>`、多 `--` extras 错误等）；`argparse Unmodeled` 原列项均已关闭（>i64 int 选项、非 Nd 数字 `²`、需 Python repr 的错误值、Unicode 数字/全角负号、短选项簇、34 屏 help/usage、raw `--` 缩写）。**仍回退**：仅非 UTF-8 argv（Windows 不成对 surrogate，`to_str()` 拒绝）。**已知差异（非回退，非 obligations）**：`COLUMNS`/TTY 宽度 ≠80 时帮助不重排；运行环境设非默认 `PYTHONINTMAXSTRDIGITS` 时 Rust 仍按 4300 位上限（纯 Rust 运行时无 Python 解释器）；`memory add` 等随机 id/时间形态由 fixture case 覆盖语义。
### 7.5 bridge/lift 事实

- app `rust-anything.json` 的 `units: []`；`.app-record` 空/未跟踪；4 个 bridge crate（expert gate failed[size,runtime]、planning failed[size,literals]、strategy passed、trajectory passed）均不在 app 依赖图；`app lift` 第一道硬门是 **obligations**；lift 后未录形态不再有 Python 兜底。

### 7.6 第 16 批验收 case（302-case 快照；残余 142 不变）
- 第 16 批 +32 条非 obligations 口径 case：17 条 exit2 argparse（无 obligation 行）、7 条 exit1 命中已绑定 error 行（episode_runner/paper_runner `steps must be 1..150`、paper.get_trajectory、paper._path）、8 条 exit0 命中已绑定 export/行（paper get_trajectory/run_session/status_session/step_session）；无新增/强化。
- verify（302-case 副本、288 bindings）：**390/396**，390 id 集合与 sim14 前完全一致（new-only 0/missing 0）；sim14 复核在 302-case 副本重跑得 **142/0/142**（error 134 + export 7 + env 1；账目 744=66+288+248+142）；**残余仍 142 = A0+B116+C26**；分类/地板/命令不变。 **337-case 复核（2026-12-23 22:40；第 17/18 批 +35）**：`%TEMP%\oblig-bind-verify17`（337 cases、schema 337/744、288 active）→ **390/396**，390 id 集合与 302-case 完全一致（new-only 0/missing 0）；`%TEMP%\oblig-full-sim16` 重跑 288→248 waive→6 attest → **142/0/142**（error 134 + export 7 + env 1；账目 744=66+288+248+142）；35 条新 case = 5 argparse + 13 help/list exit0 + 15 已绑定 error 行（episode._path/_load、paper._path/_load、Store.get_run）+ 2 ENOENT 无 obligation 行；`runs-nested-show-abc` 同文案 `运行不存在` 命中已绑 `get_run`，未触发残余 `finish_run`；无新绑定/强化，结果不变。

**第 18 批追加（348-case；C10 关闭）**：+11 material cases（9 error + 2 exit0 ok）；9 C10 绑定（288→297）；verify 390→381/387（差集恰 9 C10、new-only 0）；sim 133/0/133（744=66+297+248+133；C17；C10 0）；348a/b 全量 Python/Rust 348/348、fallback 0，最终树 348c 由 case-recorder 重跑。详见 §7.7。

### 7.7 第 18 批 C10 关闭记录（348-case；2026-12-24 00:30；唯一 744 账本）

**结果（唯一 744 账本；均已实测）**：

| 项目 | 数值 |
|---|---|
| 真实仓库（未激活） | 678 uncovered / 684 block；evidence cli_cases=348、entries=744（66 matched + 678 uncovered） |
| baseline（288 binds，未 waive） | **390 uncovered / 396 block**（error 200 + export 165 + flag 16 + env 9） |
| **297 binds（+9 C10）** | **381 uncovered / 387 block**（error 191 + export 165 + flag 16 + env 9）；差集恰 9 C10、new-only 0；exit1、无 validation error |
| sim（297 binds + 248 waive + 6 attest） | **133 / 0 family / waived 248 / attested 6 / block 133**，exit1；error 125 + export 7 + env 1；账目 **744 = 66 + 297 + 248 + 133** |
| 残余 | **133 = A0 + B116 + C17**（C1 6、C2 2、C3 2、C5 1、C9 6；C10 0；C4/C6/C7/C8 已关闭）；较 sim14 142 差 −9（C10 关闭） |
| 边界 | env waiver→132；worker 剔除→134；allocation 严格剔除→135；import2 绑定→131 |

**C10 9 条关闭映射**（297 条 binds；现有 288 原样保留；9 条均 exit1、stderr 空、stdout `- read_material: <msg>`、effects tool event read_material result.error 同文案）：

| obligation | 新 case | 分支/触发 |
|---|---|---|
| `materials._fetch Compressed transfer unsupported; request a` | ask-material-remote-gzip | gzip Content-Encoding |
| `materials._fetch Document exceeds 10 MB limit` | ask-material-remote-size-header | Content-Length >10MB |
| `materials._fetch Document exceeds 10 MB limit~2` | ask-material-remote-size-stream | 流式计数 >10MB |
| `materials._fetch Missing redirect target or too many redire` | ask-material-remote-redirect-missing | 302 无 Location |
| `materials._fetch Document unavailable: HTTP {response.stat` | ask-material-remote-http-404 | HTTP 404 |
| `materials._parse Document exceeds 10 MB limit` | ask-material-local-size-limit | 本地 huge.txt 10,485,761B |
| `materials._parse Extracted PDF exceeds text limit` | ask-material-remote-pdf-text-limit | PDF 文本超限 |
| `materials._parse No readable HTML paragraphs; page may requ` | ask-material-remote-html-no-paragraphs | HTML 无可读段落 |
| `materials._parse Unsupported document type; use HTML, TXT, ` | ask-material-remote-unsupported | 不支持类型 |

- 2 条 exit0 成功路径：`ask-material-remote-text-ok`、`ask-material-remote-html-ok`（无 C10 error 行；`export:materials.read_material` 已 bound，不强化）；`Too many redirects`（死代码，B10）、`Invalid material location`（B10）、`Material worker failed`（B10）不在 C10。
- **实现备注**：材料 fixture 辅助最初落在 `scripts/record_original.py`，曾产生 30 条 recorder-harness 扫描项（`_MaterialFixture/__init__`、`_material_body`、`_material_bool`、`_material_int`、`_material_response`、`_material_route`、`_parse_material_fixture`、`_run_material_worker`；非 qagent app obligations）；已移至 `rust/app/tests/material_fixture_recorder.py`（tests 目录不扫描），`scripts/record_original.py` 仅余 hook；账本恢复 744 entries，无需 waive 任何 recorder 项。本文件所有数字均为该唯一 744 口径。
- **Replay**：`%TEMP%\final-replay-348a/b.log`（重构前）均 **Python 348/348、Rust 348/348、fallback 0.0%（0/348）**；最终树完整全量 `348c` 由 case-recorder 重跑（报告恢复 348/348）。337-case 复核（§7.6）：288/390/396/142 不变。
- **建议**：批准 297 binds + 248 waive + 6 attest → 最终 **133**（B116+C17；C10 0）；第 19 批无低成本可达项（B116 waive 审批；C17 决策/豁免：C1 6、C2 2、C3 2、C5 1、C9 6）；地板 B 全 waive→C17、推荐下界≈116、保守 116–133、C9 暂缓→122–133。
