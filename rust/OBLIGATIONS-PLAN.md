# Obligations 关闭计划（`rust/LIFT-BLOCKERS.md` 后续，执行版）

日期：2026-12-23（Asia/Taipei）。**只读分析 + 计划**；未改源码/tests/录制，未 commit/push，未执行 `waive`/`attest`，未写 `rust/obligations-bindings.toml` / `obligations-decisions.toml`。
本次写出的诊断文件（由 `obligations <repo> --evidence --write` 生成，当前未跟踪）：`rust/OBLIGATIONS.json`（217 KB ledger）、`rust/OBLIGATIONS.evidence.json`（301 KB evidence）。实验只在 `%TEMP%\oblig-scratch\repo`（仓库副本）做，未污染仓库。

## 0. 当前快照（实测，2026-12-23）

- `obligations --check`：**686 block `app lift`** = **680 uncovered + 6 family blockers**；`waived: []`、`attested: []`、`fallbacks: 0`、`wildcards: 0`；`rust/` 下无 `obligations-bindings.toml`、`obligations-decisions.toml`、`obligations-fallbacks.jsonl`。
- Ledger 743 条（export 266 / command 23 / flag 66 / env 14 / error-path 374）；**63 matched**（17 export + 16 command + 6 env + 24 error-path），**680 uncovered**（error-path 350 / export 249 / flag 66 / env 8 / command 7）。证据来源：**101** 个 CLI app case（分析期间仓库从 97 增到 101；`--evidence --write` 已按 101 刷新，计数未变）+ 4 个 bridged unit 的 cases（expert 267、planning 447、strategy 354、trajectory 338）。
- 6 family：export partial（266 listed / 1 unlisted）、command partial（23/13）、flag partial（66/13）、route unknown（0/7）、env partial（14/20）、error-path partial（374/1）；unlisted 首因均为 4 个 JS 文件不可读（`bin/bootstrap.cjs`、`bin/qagent.cjs`、`tests/npm-bootstrap.test.cjs`、另 1 个）。`OBLIGATIONS.json.unresolved` 共 55 条：`expanduser` 环境 8、非字面量 env 5、非字面量 command 3、argparse parser 存入集合（ask/chat）2、未知 Python 包（pandas/openai/vectorbt/akshare/lark_oapi/textual）导致 command/flag/route/env 未枚举、`sys.argv` 直接读 1、JS 文件 1 组等。
- **680 uncovered 范围拆分**（按 ADR-001/MAP：`tui.py`、`feishu.py`、`scripts/*`、Node 启动器不移植）：

| family | in-scope | out-of-scope | out-of-scope 构成 |
|---|---:|---:|---|
| export | 172 | 77 | `tui.py` 42、`scripts/*` 25、`feishu.py` 10 |
| error-path | 320 | 30 | `scripts/*` 28、`feishu.py` 2 |
| flag | 50 | 16 | `scripts/*` 16 |
| command | 7 | 0 | — |
| env | 0 | 8 | `FEISHU_APP_ID/SECRET` 2；`HOME/TEMP/TMP/TMPDIR/USERPROFILE` 5 与 `QAGENT_GATEWAY_STATE` 1 的 site 均在 `scripts/run_episode_pilot.py` / `scripts/check_expert_paper.py` |
| **合计** | **549** | **131** | — |

in-scope 549 的细分：
- **export 172**：73 个模块常量/别名 + 99 个可调用/方法。常量 = bridged unit 18（strategy 7/expert 6/trajectory 3/planning 2）+ 直接端口 55；可调用/方法全在直接端口模块：agent 24、store 23（其中 8 个 `channel_*`/`pairing_*` 仅 Feishu 使用）、episode 10、paper 5、data 9、memory 8、episode_runtime 8、cli 5、episode_runner 2、materials 1、backtest 2、paper_data 1、paper_runner 1。
- **error-path 320**：bridged unit 47（expert 26、planning 8、strategy 8、trajectory 5）；直接端口 273（episode 77、agent 47、paper 35、data 25、materials 25、store 18、episode_runtime 12、backtest 9、cli 9、paper_data 7、memory 6、episode_runner 1、paper_runner 1、`__main__` 1）。
- **flag 50**：50 个 qagent argparse 声明（含 `ask/<question>`、`episode/<id>`、`paper status/<id>` 等位置参数元变量）；全部为 uncovered（note：flag declaration is not read，因 4 个 JS 文件未读）。
- **command 7**：`ask`、`episode`、`memory`、`memory add`、`memory edit`、`paper`、`runs`。

## 1. `obligations-bindings.toml` 的 schema 与验证规则（实测）

来源：npm README/二进制内嵌规则、`obligations --help`、并在 scratch 副本逐项试验 `--check --json`（未在仓库写任何 bindings）。

- 文件：`rust/obligations-bindings.toml`；顶层**只有** `[[bind]]` 数组表（写成 `[bind]` 报 "`bind` must be written as `[[bind]]` tables"），每个表的合法 key 只有三个且必填：
  - `obligation`：ledger 中的精确 id（不支持 pattern；不在 ledger 报 "obligation `…` is not in the ledger"；同一 id 只能绑定一次，第二次报 "is bound twice"；对已 matched/未 blocking 的 id 绑定允许但不改变 standing）。
  - `cases`：非空字符串数组（空报 "`cases` is empty"；字符串报 "`cases` must be a non-empty array of case references"）。引用形式：
    - `cli:<name>`：`rust/app-cases/<name>.toml` 必须存在且未 skipped；
    - `http:<name>`：HTTP case 名（qagent 无）；
    - `unit:rust/<crate>:<line>`：`<crate>` 是**带 `rust/` 的目录名**（如 `unit:rust/trajectory:1`，短写 `unit:trajectory:1` 报 "does not exist"），`<line>` 是 `<crate>/cases.jsonl` 的 **1-based 行号**（`0`/`99999` 报 "does not exist"；1 合法）。
    - 不存在的 case 报 "case `…` does not exist"；skipped case 另报不可绑定。
  - `reason`：非空字符串（缺失/空报 "`reason` is missing or empty: say why the cases exercise the obligation"）。
- 未知 key 报 "[[bind]] #N: unknown key `…`"；非法文件 `--check` 退出码 2，错误消息形如 `invalid rust/obligations-bindings.toml:\n  - [[bind]] #N: …`。
- 语义：绑定 = 用户声明这些 case 覆盖该 obligation；**不要求自动读取成功**，failed/exit≠0/未到达的 case 也"holds"（因此可用于 exit 1/2 的错误 case、循环声明的子命令 case 等）；不产生 ADR/decision 条目；需要用户逐项批准（`REVIEW` 规则：不得由实现方用失败/未到达 case 充数）。
- 效果实测（scratch）：合法绑定一条 uncovered（`flag:...#--no-thinking`→`cli:chat-help-exit`，或 `error:src/qagent/trajectory.py#_number:...`→`unit:rust/trajectory:1`）后 `--check` 的 `blocking.uncovered` 从 **680 → 679**，该 id 消失，退出码仍 1（因其余 blocker）；`closed_by_binding` 仅出现在 MCP `obligations_check` 返回（CLI standing JSON 仍只有 `blocking/waived/attested`）。`--evidence` 会把显式绑定的条目记为 `declared`（ledger 帮助原文）。
- 不能由 binding 关闭：6 个 family blocker（需 `attest`）、recorded expected-output 的 `...` 通配行、`obligations-fallbacks.jsonl` 中无 case/registry/waive 的 fallback 条目（当前 0）。`waive`/`attest` 是用户命令，写入 `rust/DECISIONS.md` ADR + `rust/obligations-decisions.toml`；**本次未执行**。`attest` 记录 family 状态+ledger 指纹，ledger 的该 family 一旦变化（新增/删除条目、listed/unlisted 改变）旧 attestation 失效，所以应在全部补 case/绑定/waive 完成、ledger 稳定后再 attest。

自动匹配 vs 显式绑定的 CLI case 读取规则（帮助原文）：CLI case 自动计数需同时满足 **exit code 0**、无 `--help/-h/--version/-V`、`--` 前每个选项都已声明、首参为已声明命令（有子命令时须为已声明子命令）；否则只出现在 notes，不计入自动匹配。所以 **exit 1/2 的 CLI 错误 case 不能自动销账，只能显式 `[[bind]]`**；`paper` 的多值 `--symbols`、循环声明的 `episode status/export/assess`、`memory` 的多数子命令、flag 声明（扫描器未读）等也都需要显式绑定或补可自动读取的 exit-0 case。`--=`/附着形式与标准 argparse 形态会影响读取。

## 2. 各 family 的可关闭性分类

### A. 可由“显式绑定已有 case”关闭（需用户逐项批准，详见 §3/§4）

- **flag 50**：全部 50 条都需显式绑定（0 条自动 matched，note 说声明未读）。其中 **37 条至少有一个现有 CLI case 实际带有该 flag/位置参数**（按 101 case 的 args 机械匹配）：
  `--portfolio`、`ask/--file`、`ask/<question>`、`backtest/--end`、`backtest/--start`、`backtest/--symbols`、`backtest/--lookback`、`chat/--plain`、`doctor/--online`、`episode/<id>`、`memory edit/<id>`、`memory edit/<text>`、`memory/<id>`、`paper create/--end`、`paper create/--start`、`paper export/--limit`、`paper export/<id>`、`paper run/--steps`、`paper run/<id>`、`paper status/<id>`、`paper step/--action`、`paper step/--summary`、`paper step/<id>`、`plan/--cash`、`plan/--position`、`review/<id>`、`runs show/<id>`、`episode create/--start/--end/--event/--hypothesis/--initial-cash/--source`、`episode run/--steps/--stream/--continue-after-partial/<id>`。
  注意 37 条中有 9 条目前只由“错误/解析类”case 覆盖：`ask/--file`（`argparse-missing-option-value`）、`ask/<question>`（`ask-empty-question` 等）、`backtest/--lookback`（`argparse-invalid-choice`）、`backtest/--start/--end/--symbols`（`argparse-invalid-choice` + `backtest-default-fixture`）、`paper create/--start`（`argparse-*` + `paper-create-default-fixture`）、`paper export/--limit`（`argparse-numeric-normalized`/`paper-export-limit-zero`/`paper-export-progress-limit-one`）、`runs show/<id>`（`runs-show-missing`/`empty-id` + `seeded-fixture`）。绑定前须确认"该 case 真的行使了该 flag 的语义"；价值高的最好补正向 case。
- **command 7**：
  - 可绑定现有 case（5）：`ask` ← `cli:ask-invalid-portfolio-json`（或新 `ask-fixture`，更推荐后者以同时得到 exit-0 自动匹配）；`episode` ← `cli:episode-status-active`（parent 命令；循环声明的 assess/status/export 不被自动读）；`memory` ← `cli:memory-list-empty`；`paper` ← `cli:paper-list-empty` 或 `cli:paper-run-fixture`；`runs` ← `cli:runs-list-empty`。
  - 无可用 case，必须新增/新增后绑定（2）：`memory add`（101 case 中无 `memory add`）、`memory edit`（只有 exit 1 的 `memory-edit-missing`，不能自动匹配；建议新增 exit-0 `memory-edit-fixture`，也可显式绑定该失败 case 但语义弱）。
- **error-path 320**：可绑定现有 case 的数量需要逐条核对（实现方不能自动声称）。已做的客观统计：
  - 已知 CLI 错误 case（101 个中约 48+ 个 exit≠0；含 11 个 argparse exit 2、37 个 exit 1，以及新 `paper-export-double-dash-*` 等）：`ask-empty-question`→`问题须为 1–12000 字符`；`ask-invalid-portfolio-*`/`chat-invalid-portfolio`→portfolio 解析错误；`doctor-config-invalid`/`doctor-missing-config`/`doctor-online-*`→模型配置/URL/在线探测错误；`episode-assess-missing/valid-missing`→`Invalid episode ID`/`Episode unavailable or invalid`；`episode-create-invalid-cash`→`initial_cash must be…`；`episode-status/export-missing`、`memory-approve/edit-missing`→`记忆不存在`、`memory-export-*`→`无效的运行 ID`/`运行不存在`、`paper-export-limit-zero`→`trajectory limit must be 1..2000`、`paper-*missing`→`Invalid paper session ID`/`Paper session unavailable or invalid`、`runs-show-*`→`运行不存在`、`argparse-*`→argparse 错误文本等。
  - 用严格字面量把 obligation 文本对到 101 CLI case 输出：**21 条**已可直接对上（agent 6、store 4、paper 3、episode 2、planning 2、cli 1、episode_runtime 1、materials 1、memory 1）；这只是下限（f-string/带变量消息匹配不到）。对 4 个 bridged unit 的 cases.jsonl 错误文本做同法匹配：planning 3、strategy 1、trajectory 2（expert 0 因错误文本形态；expert 有 104 条 error case、planning 301、strategy 331、trajectory 161 可用 `unit:rust/<crate>:<line>` 引用，需人工/复核匹配）。**结论：预计 60–100 条 error-path 可绑定已有 CLI/unit case（绑定前逐条确认 case 确实触发该 raise）；不把自动粗匹配当作可绑定结论。**
- **export 172**：
  - bridged unit 仅剩 18 个常量（strategy 7/expert 6/trajectory 3/planning 2）→ 无行为语义，建议 waive（用户定）。
  - 直接端口 99 个可调用/方法：可按“CLI 实际调用链”绑定现有 case：agent 24（`clean`/`render_report`/`validate`/`dispatch`/`run_research`/`client_from_env`/`model_config`/`probe_tools` 等→ ask/chat/doctor/episode run 的 fixture case；`framework_*`/`parse_sections`/`route_intent`/`streamed_message`/`model_tool_payload`/`render_paper_report`/`render_action_report`/`backtest_report`/`experiment_summary`/`definition`/`encoded`/`stream_preview`/`text_schema`/`add_sources`/`compress_memory` 等部分仅内部或路径未测，需逐个判定）；store 23（`Store.*` 中 runs/memory/DB 相关 15 个→runs/memory 的 seeded case；`channel_*`/`pairing_*` 8 个仅 Feishu→waive）；episode 10→episode create/status/export/assess/run case；paper 5→paper create/status/step/export/run/`get_trajectory`；data 9 + paper_data 1→allocation/backtest/episode/paper 的 fixture case（`get_tencent_history` 需 `--source tencent` case）；memory 8→memory list/pending/state/add/edit/export case（`compact_input`/`fallback_summary`/`apply_summary` 等需模型/fixture，部分绑定 episode run/memory 负向）；episode_runtime 8→episode run fixture；cli 5（`doctor`→doctor case；`main`/`parser`/`output`/`write_report`→help/argparse/`ask` report case）；episode_runner 2→episode run；materials 1（`read_material`）→需 `--file`/材料 fixture；backtest 2（`run_backtest`/`simulate`）→backtest case。
  - 估计 65–80 可绑/补 case；8 个 Feishu Store 方法 + 约 10–15 个纯内部 helper 建议 waive（用户逐项看）。
- **env 8**：全部 out-of-scope（见 §C），无 in-scope env。

### B. 必须补新 CLI app case 才能关闭（无现有 case 可绑或需要正向语义）

按优先级排序的**可自动补清单（20–40 条）**：`P` = 正向 exit-0（可自动计数，且能顺带关闭 command/flag/export），`N` = 负向 exit 1/2（显式绑定关闭 error-path/command/flag）。候选输入取自已生成 ledger 的 `candidate`（括号内为函数/消息要点）；实际录制按 `scripts/record_original.py` staging 流程 + fixture，不改已有 case。

1. `memory-add-fixture` **P**：`memory add <text> --category preference`（新 fixture 种子；关闭 `command:memory add`、`memory add/<text>`、`memory add/--category`、`export:Store.memory_add`）。
2. `memory-edit-fixture` **P**：`memory edit <id> <text>`（关闭 `command:memory edit`、`memory edit/<id>`、`memory edit/<text>`；可与 #1 同一 seeded home 脚本）。
3. `ask-fixture` **P**：`ask "…"`（scripted model，关闭 `command:ask` 自动匹配、`ask/<question>`；并绑定 `clean`/`render_report`/`run_research`/`add_sources` 等 agent exports）。
4. `chat-file-fixture` **P**：`chat --plain --file <authorized.txt> --no-thinking`（关闭 `chat/--file`、`--no-thinking`；`ask/--file` 也可由带 `--file` 的 `ask-fixture` 覆盖；材料 `read_material` export + 授权/类型错误可由此 case 绑定）。
5. `backtest-options-fixture` **P**：`backtest --symbols … --start … --end … --initial-cash 100000 --rebalance weekly --top-k 2`（关闭 `backtest/--initial-cash`、`--rebalance`、`--top-k`、`--lookback`/`--symbols`/`--start`/`--end` 正向绑定；关闭 `simulate`/`run_backtest` export）。
6. `episode-create-options-fixture` **P**：`episode create … --symbols 510300 --source-packet <valid.json>`（或 tencent；关闭 `episode create/--symbols`、`--source-packet`；`create_episode`/`_source_snapshot` 等 bind）。
7. `paper-create-options-fixture` **P**：`paper create --start … --end … --initial-cash 100000 --source tencent`（关闭 `paper create/--initial-cash`、`--source`；`create_session`/`get_tencent_history` 绑定）。
8. `plan-fees-fixture` **P**：`plan --cash 10000 --position 510300:200:200 --fee-bps 5 --min-fee 5`（关闭 `plan/--fee-bps`、`--min-fee`；`plan_rebalance`/`build_plan` 等 bind）。
9. `backtest-invalid-symbols` **N**：`backtest --symbols 510300 …`（或 1 个/重复/非六位；candidate `run_backtest`: "Specify 2..20 distinct six-digit ETF codes"）。
10. `backtest-start-after-end` **N**：`--start 2026-10-01 --end 2026-09-01`（"start must not exceed end"；或由 argparse/run_backtest 决定）。
11. `backtest-short-warmup` **N**：fixture 行情不足 66/80 会话（"Trading calendar has insufficient warmup" / "Need at least four completed evaluation sessions"）。
12. `backtest-bad-params` **N**：`--lookback/--top-k/--rebalance/--initial-cash` 边界（"Invalid momentum parameters"/"Invalid rebalance or initial cash"）。
13. `episode-create-bad-dates` **N**：`--start/--end` 非 `YYYY-MM-DD`、start>end、超 6 年（`create_episode`: "Dates must use YYYY-MM-DD" / "Require ordered completed historical dates, at most six years"）。
14. `episode-create-bad-symbols` **N**：`--symbols` 0/6 个/重复/非 6 位（"Require 1..5 unique explicit ETF symbols" / "Require 1..5 unique session"?）。
15. `episode-create-warmup` **N**：不足 66 会话（"Insufficient 66-session warmup" / "Calendar must cover range, warmup, and next session"）。
16. `episode-create-bad-source` **N**：`--source-packet` 不存在/非法 JSON/不可读（CLI 错误文本；及 `_source_snapshot` / `create_episode` 消息）。
17. `episode-run-bad-steps` **N**：`--steps 0/151/abc`（argparse exit2 或 `run_episode`: "steps must be an integer in 1..150"；exit2 需显式绑定）。
18. `episode-run-review-unsubmitted` **N**：已有 `episode-run-review-text-only` / `episode-run-zero-decision-text-only` 可绑（`save_episode_review`/`_validate_decision`/`review_episode` 错误），若还缺退出码 0 形态再补（`review_episode` "Public review requires a completed episode"/"Saved public review is immutable"）。
19. `episode-opportunity-bad` **N**：fixture episode 种子 `opportunity` 非对象/缺 event、hypothesis/非有界 JSON（`_opportunity` 5 条 raise；由 `episode status/export/assess` 读取时触发）。
20. `episode-dispatch-bad` **N**：scripted model 调用 episode 工具违规（`dispatch_episode`: "交易须引用实际取得的行情指标"、"先实际调查材料…再提交决策"、"本轮只可复盘"、"机会尚在运行，反事实与未来结果未开放"、"机会时钟已改变…"、"首次买入须交叉核查至少两个已实际读取的来源"）——可用 2–3 个负向 fixture case 覆盖多条。
21. `paper-create-bad-dates` **N**：`--start/--end` 格式/顺序/范围（`create_session`: "Dates must use YYYY-MM-DD"、"Paper date range must be ordered…"、"Paper date range must contain 1..1250 trading sessions"）。
22. `paper-create-bad-cash` **N**：`--initial-cash 0/-1/…`（"initial_cash must be positive and at most 1000000000"；CLI 可能 argparse exit2，需显式绑定）。
23. `paper-create-insufficient` **N**：fixture 历史不足（"Insufficient 60-session weekly signal warmup"/"Paper sessions require completed historical days…"/"Injected histories must cover…"）。
24. `paper-step-bad-action` **N**：`paper step <id> --action bogus --summary x`（argparse exit2）或 stale/busy/audit 错误（`step_session`: "Paper session audit attempt limit reached" / "Paper session changed after observation…" / "Invalid trusted paper observation date"），由 fixture 状态触发。
25. `paper-export-bad-limit` **N**：已有 `paper-export-limit-zero`/`argparse-numeric-normalized`（`trajectory limit must be 1..2000`）；若缺其它限额/ID 错误再补。
26. `memory-export-corrupt` **N**：`memory export <run-id>` 旧记录无状态/无效 run（已有 `memory-export-*` 覆盖 2 条；`apply_summary` "摘要须为1–4000字符"/"无效摘要方法"、"摘要为空"、"摘要输出未完整结束或请求了工具" 需模型/fixture 负向 case）。
27. `ask-file-unauthorized` **N**：`ask --file <not-authorized>` 或 `materials`: "Local file was not explicitly authorized with --file"；`Only authorized TXT, Markdown and PDF files are supported`；`Invalid material location`（也可由 `chat-file-fixture` 的正向授权文件 + 负向未授权文件配对）。
28. `data-invalid-symbols` **N**：`backtest`/`paper create`/`episode create` 传非法/重复/过多 symbol（`data.get_quotes`: "Specify 1..20 unique ETF symbols"；`get_history`: "Require start <= end…"、"Invalid OHLC range"、"Provider returned dates outside requested range"、"Nonpositive, zero-volume, or nonfinite history"）——由 fixture transport 注入。
29. `paper-tencent-error` **N**：`--source tencent` fixture 返回失败/超大/坏数据（`paper_data.get_tencent_history`: "Tencent hfq history failed (…)"、"Tencent history response exceeds the size limit"、"Require start <= end and hfq research prices"）。
30. `doctor-online-*`：已有 4 条（fixture/坏 URL/缺配置/probe fail）；`client_from_env` "LLM_BASE_URL 端口无效"/"须为无内嵌凭据…"/"缺少模型配置: …" 已部分由 `doctor-*` 覆盖，必要时补 1 条缺 env 组合（exit1）。
31. `chat/ask-validate` **N**：`chat --plain --portfolio '{"cash":-1}'`/`--portfolio` 权重超界等（`agent.validate`: array length/duplicate/expected YYYY-MM-DD/expected kind/invalid choice/invalid symbol/number out of range/text length/unknown properties；已有 3 条 portfolio 错误 case 可绑一部分，其余由 `ask`/`chat --portfolio`/`--file` 负向补）。
32. `runs-bare` / `paper-bare` / `episode-bare` / `memory-bare`（argparse exit2，若要用自动读取不可，只能显式绑定或 waive）：已有 11 个 argparse case 覆盖部分 help/缺参；parent command 的 5 个建议直接显式绑定现有 exit0 子命令 case，不必新增 bare error case。
33. `store-corrupt-db`/`memory-state-corrupt` **N**：损坏/旧 schema/SQLite 打开失败（`store.py` 14 条、`memory._snapshot` 2 条）——可造坏 DB fixture；部分未在 CLI 可达（`pairing_*`）→ waive。
34. `__main__`：`raise SystemExit(main())` 不是错误路径，建议 waive（无 CLI 可测语义）。
35. `cli.py` 的 8 条（`parser`/`main`/`doctor`/`output`/`write_report`/portfolio/报告写入错误）：部分可由 help/doctor/ask case 绑定；无 CLI 触发者 waive。

建议控制新增 app case 在 **25–35 条**（上表 P 8 条 + N 约 17–25 条）；每条新 case 录好后：exit-0 的自动匹配 command/flag；exit≠0 的必须显式 `[[bind]]`（逐条用户批准）；不能把失败/未到达 case 绑给未覆盖的 error-path 除非确认它真的到达。

### C. 必须/建议 waive 的（需用户逐项批准；不得自动用 `*` 掩盖未看过的 id）

1. **out-of-scope 131（用户已确认不移植，但 ledger 仍记）**：
   - export 77：`tui.py` 42、`feishu.py` 10、`scripts/` 25（`run_episode_pilot` 15、`check_expert_paper` 7、`app_db_dump/reset` 各 1、`record_original` 1）；
   - error-path 30：`scripts/` 28、`feishu.py` 2；
   - flag 16：`scripts/check_expert_paper.py` 6、`scripts/run_episode_pilot.py` 10；
   - env 8：`FEISHU_APP_ID`、`FEISHU_APP_SECRET`、`QAGENT_GATEWAY_STATE`、`HOME`、`TEMP`、`TMP`、`TMPDIR`、`USERPROFILE`（后 5 个 site 在 scripts，且属 Python `pathlib/tempfile` 平台解析；Rust 用 `QAGENT_HOME`/标准库路径，建议一并 waive 并在 ADR 说明）。
   - 建议先按文件展开列出 exact id 交用户过目，再执行（例：`obligations waive "export:src/qagent/tui.py#*" "export:src/qagent/feishu.py#*" "export:scripts/*" "error:scripts/*" "error:src/qagent/feishu.py#*" "flag:scripts/*" "env:FEISHU_APP_ID" "env:FEISHU_APP_SECRET" "env:QAGENT_GATEWAY_STATE" "env:HOME" "env:TEMP" "env:TMP" "env:TMPDIR" "env:USERPROFILE" --reason "…"`；**这只是草案，本次未执行；pattern 会展开当前 blocking id，必须由用户看到展开列表后批准**）。
2. **in-scope 建议 waive 的候选**（用户逐项确认）：
   - 73 个 export 常量/别名（bridged 18 + direct 55；纯常量/元数据，无独立行为；若坚持 shadow/drop-in API 等价则改为绑定/导出测试）；
   - 8 个 Feishu-only Store 方法（`channel_binding*` 3、`channel_session*` 2、`channel_unbind`、`pairing_decide`、`pairing_list`、`pairing_request` = 8）及对应 Feishu 相关错误（若有）；
   - **internal/unreachable error-path 估计约 120–150 条**（320 中除可绑定/可补 case 的部分），类别：`KeyboardInterrupt` 处理（agent/episode/paper 等约 10+ 条）、`__main__` `SystemExit`（1）、`_locked` `TimeoutError` 并发/锁竞态（paper/episode 约 2）、`_execute` `ArithmeticError` 账户不变量（paper/episode/planning 约 3）、损坏/非法内部存储路径与 trusted audit 上下文（`_folder`/`_path`/`_load`/`_audit_value` 等）、含 `raise` 无消息的防御性 raise、仅在 live/网络/用户中断/内部断言出现的分支、已由现有 unit/golden 测试覆盖但无 CLI app case 的私有 helper 错误。**这一组不能在未逐条查看 `OBLIGATIONS.evidence.json` 的 candidate 前批量 waive**；计划：先把可 CLI 触发的抄入 §B/§A，其余按函数/消息分组给用户审阅后逐条 waive；若某条实际可由 CLI 负向 case 触发，应补 case 而非 waive。
3. **6 个 family blocker（只能 `attest`，不能 waive）**：`export` partial（+1 unlisted）、`command` partial（+13）、`flag` partial（+13）、`route` unknown（+7）、`env` partial（+20）、`error-path` partial（+1）。共同根因：4 个 Node/JS 文件（`bin/bootstrap.cjs`、`bin/qagent.cjs`、`tests/npm-bootstrap.test.cjs`、另 1 个）不可读；另有 pandas/openai/vectorbt/akshare/lark_oapi/textual 等未知包、argparse parser 存入集合、`sys.argv` 直读、`expanduser` 等 unresolved 55 条。按 ADR-001 Node/npm 启动器不移植；建议在全部 case/binding/waive 之后由用户对 6 个 family 分别 attest（不是"绕过"，是对扫描盲区的正式声明）。草案见 §4。

## 3. 执行顺序（建议）

1. **冻结/刷新**：先让 `rust/app-cases` 的并行改动稳定（分析期间 97→101），再跑一次 `obligations --evidence --write` + `--check --json` 快照；记下 hash/时间。
2. **补 P/N 新 app case**（§B 的 P1–P8 + N 9–31，优先 25–35 条）：按 `record_original.py` staging 流程录制；每条 case 不改旧 case；run `obligations --evidence` 确认自动 matched 变化与新增 coverage。
3. **写 `rust/obligations-bindings.toml`（用户批准后）**：先绑现有 case（§A：5 command、37 flag 中可诚实绑定的、21+ 可对上 CLI error、unit-case 可对上项、export 函数按调用链）；每条 `[[bind]]` 必须有 `reason`；不要绑失败/未到达 case 到未实际触发的 obligation；绑定后 `--check` 验证下降数。
4. **用户逐项 waive**（§C.1 out-of-scope 131 + §C.2 选定 in-scope 候选）：先给出展开后的 exact id 列表 + reason，经用户批准后运行 `obligations waive <ids...> --reason "…" --repo <repo>`（拒绝空/多行 reason，拒绝非 blocking/文件不可读；不要用未展示的 `*`）。
5. **最后 attest 6 families**（用户批准后，ledger 稳定后执行）：`obligations attest <family> --reason "…" --repo <repo>`；记录指纹；若之后 ledger 再变（补 case/binding 改 listed/unlisted）会失效，需重跑/重新 attest。
6. **收尾验证**：`obligations --check` 退出 0 / JSON `blocking` 为空；`obligations --evidence --write` 复核 `declared`/`matched`/`waived`；`app replay --build …` 仍 100% 且 fallback 0%；再按 `LIFT-BLOCKERS.md` §3 做 `app lift` 机械验收（fmt/clippy/test/资源/打包/纯二进制 replay）；`OBLIGATIONS*.json` 诊断文件是否提交或忽略由用户决定（建议 `.gitignore` 或作为报告附件定版）。

## 4. 需用户批准的文案草案（本次未执行）

以下命令/文案为**草案**，需用户逐项审阅后执行；`--repo` 用仓库绝对路径。

### 4.1 `waive` 草案（out-of-scope；先让用户确认展开后的 id 全集）

```text
rust-anything obligations waive "export:src/qagent/tui.py#*" "export:src/qagent/feishu.py#*" "export:scripts/*" "error:scripts/*" "error:src/qagent/feishu.py#*" "flag:scripts/*" "env:FEISHU_APP_ID" "env:FEISHU_APP_SECRET" "env:QAGENT_GATEWAY_STATE" "env:HOME" "env:TEMP" "env:TMP" "env:TMPDIR" "env:USERPROFILE" --reason "ADR-001 已确认不移植 Textual TUI、Feishu 通道、scripts/（check_expert_paper、run_episode_pilot、录制/DB 辅助脚本）与 Node 启动器；这些导出/错误路径/flag/env 属于排除范围，不是 qagent 纯 Rust CLI 的契约。HOME/TEMP/TMP/TMPDIR/USERPROFILE 的 site 在排除脚本中，纯 Rust 侧以 QAGENT_HOME 与标准库平台路径工作。" --repo "<repo>"
```

（注意：`*` 会展开为当前 blocking id；执行前必须打印展开列表供用户确认，不可让用户未看过具体 id。）

### 4.2 `attest` 草案（6 family；最后执行）

```text
rust-anything obligations attest export --reason "qagent 的 Node/npm 启动器（bin/bootstrap.cjs、bin/qagent.cjs、tests/npm-bootstrap.test.cjs 等 4 个 JS 文件）按 ADR-001 不移植；扫描器无法读取这 4 个文件，export family 仍 partial（1 unlisted site），已确认的 TUI/Feishu/scripts 导出按 waive 处理。" --repo "<repo>"
rust-anything obligations attest command --reason "command family 的 13 个 unlisted site 来自 4 个未读取的 JS/Node 启动器文件与 Python 未知包（pandas/openai/vectorbt/akshare/lark_oapi/textual）探测；qagent 纯 Rust CLI 的命令集合以 src/qagent/cli.py 的 argparse 声明与 101+ app case 为准，Node 启动器不移植。" --repo "<repo>"
rust-anything obligations attest flag --reason "flag family 的 13 个 unlisted site 与全部 66 条 listed flag 的声明未读均由 4 个 JS 文件及未知 Python 包扫描盲区造成；已对 qagent cli.py 的 50 个 flag/位置参数逐条以 app case 绑定或 waive，Node 启动器不移植。" --repo "<repo>"
rust-anything obligations attest route --reason "qagent 是本地 CLI（无 HTTP route）；route family 0 listed、7 unlisted 均来自未读取的 JS/Node 启动器文件，按 ADR-001 不移植。" --repo "<repo>"
rust-anything obligations attest env --reason "env family 的 20 个 unlisted site 由 4 个 JS 文件、未知 Python 包、expanduser 与非字面量变量名造成；已覆盖/豁免所有 listed env（LLM_*/QAGENT_*/FEISHU_*/平台变量），纯 Rust 侧环境变量集合以 ADR 与 case 为准。" --repo "<repo>"
rust-anything obligations attest error-path --reason "error-path family 的 1 个 unlisted site 来自 4 个未读取的 JS/Node 启动器文件；src/qagent 的 374 条 listed error-path 已按 CLI 可达性分别以 case 绑定、补 case 或 waive 处理，Node 启动器不移植。" --repo "<repo>"
```

### 4.3 in-scope `waive` 草案（按类目；需用户逐项看 id）

- 常量：`export:src/qagent/{agent,store,episode,paper,data,memory,episode_runtime,strategy,expert,episode_runner,materials,backtest,trajectory,planning}.py#<CONST>`（73 个，精确列表可由 evidence JSON `family==export` 且 name 为大写常量生成）→ reason："模块常量/别名（schema/限制/路径/版本等），非独立 CLI 行为；冻结的 JSON/CLI 契约由对应 case 覆盖。"
- Feishu-only Store 方法：`export:src/qagent/store.py#Store.channel_binding`、`channel_binding_list`、`channel_session`、`channel_session_set`、`channel_unbind`、`pairing_decide`、`pairing_list`、`pairing_request` → reason："Feishu 通道不移植（ADR-001），这些方法只被 feishu 路径使用。"
- 不可达/内部 error-path：按 §2.C.2 类别生成精确 id 清单（如 `error:src/qagent/__main__.py#(module):raise SystemExit(main())`、`error:src/qagent/backtest.py#simulate:raise ArithmeticError(...)`、`error:src/qagent/paper.py#_execute:...`、episode 的 `_locked`/`_audit_value`/`_folder` 等）→ reason 逐条写清"无 CLI/公开调用路径可到达"或"仅 live/信号/内部不变量"；**不要**把实际可由 CLI 负向 case 触发的条目混入 waive。

## 5. 估算与风险

- 工作量粗估：补 25–35 条 app case + 录制验证 **1.5–2.5 人日**；写 bindings（约 150–250 条 `[[bind]]`，含 reason）并验证 **1–1.5 人日**；in-scope 内部 error-path 逐条审阅/分类 **0.5–1 人日**；用户评审/waive/attest 轮次 **0.5–1 人日（日历时间取决于用户）**；合计 **约 4–6 人日**（不含 LIFT-BLOCKERS 中 `paper F1–F4`、打包等其它 lift 工作）。
- 风险：① 仓库正被并行修改（分析中 case 97→101、`paper.rs` 有改动），`OBLIGATIONS*.json` 是某一时刻快照；执行前必须刷新并重跑 `--check`。② `attest` 指纹随 ledger 变化失效——attest 放最后，之后任何新增 case/flag/obligation 都要重新检查。③ `flag` 声明扫描盲区是工具限制（4 JS 文件），即使有 case 也需显式绑定；`unit:rust/<crate>:<line>` 行号依赖 cases.jsonl 不变，录制/新增改行号后绑定需更新。④ `/unresolved/` 显示 argparse/未知包可能仍有未列出的 command/flag/env；attest 是对盲区的正式声明，不是"已穷尽"的证明。⑤ 不得改录制来变绿；不得把失败/未到达 case 绑给未真实触发的 error-path；`*` waive 必须展示展开结果并经用户同意。⑥ `OBLIGATIONS.json` / `OBLIGATIONS.evidence.json` 是本次新生成文件，目前 untracked；保留/忽略/提交由用户决定。

## 附：本次实验记录（scratch，已清理/不写仓库）

- `%TEMP%\oblig-scratch\repo`：从仓库复制 `src/scripts/bin/tests/rust`（排除 target）；运行 `obligations --check --json` 得 686/680。
- bindings 试验（均在 scratch；测试后删除 scratch 的 `obligations-bindings.toml`）：
  - valid `[[bind]]`→ `obligation=flag:src/qagent/cli.py#--no-thinking`, `cases=["cli:chat-help-exit"]`, `reason=…`：exit 1，uncovered 680→679，该 id 消失；
  - valid `unit:rust/trajectory:1` → 同样 680→679；
  - `[bind]` → "`bind` must be written as `[[bind]]` tables"；缺 reason → "`reason` is missing or empty…"；缺 obligation → "`obligation` is missing or empty"；空 cases → "`cases` is empty"；缺 case → "case `cli:does-not-exist` does not exist"；重复 obligation → "[[bind]] #2: … is bound twice"；未知 key `extra` → "unknown key `extra`"；cases 为字符串 → "`cases` must be a non-empty array of case references"；不存在 obligation → "… is not in the ledger"；`unit:trajectory:1` → "case `unit:trajectory:1` does not exist"（必须 `unit:rust/trajectory:<line>`）；`unit:rust/trajectory:0`/`:99999` → "does not exist"；绑已 matched 的 `command:src/qagent/cli.py#doctor` → 允许（exit 1，无错误）。
- 只读辅助脚本统计（scratch 外）：101 app-case TOML 解析、flag→case 机械匹配（37/50 有至少一例；13 无）、error-path 字面量匹配（21/320 CLI case；unit: planning 3/strategy 1/trajectory 2）、unresolved 55 条分类、export 名称/常量分组。
- 未做：未运行 `waive`/`attest`（含 scratch），未在仓库创建 bindings/decisions/fallbacks 文件，未 commit/push，未修改源码/tests/旧 case。
