# `rust/qagent-paper` 第二轮独立复审报告

复审日期：2026-12-22 01:46–02:25（Windows x64，离线）。对象：HEAD `ac25a63`（工作区另有其他 agent 并发修改，见 §1）。方法：先复核首轮 `REVIEW.md` 的 R1–R9 修复，再独立寻找新差异；真实 Python 3.12.10（`PYTHONPATH=src`、`.venv\Scripts\python.exe`）与合成数据对照 Rust `paper-driver.exe` / `rust/app` `qagent.exe` / `qagent-agent` `agent-driver.exe`；同时只读 `rust/qagent-agent` 的 paper 模式接线、`rust/qagent-data` 的 `REVIEW-2.md` / `REVIEW-2-FIXES.md`。仅新增本文件；未改源码、tests、fixtures、golden、MAP、原 Python；未 commit/push。探针在仓库外 `E:\Users\Desktop\qa\paper-review-probe`（原有 + 本轮新增 `round2_probe.py`、`gen_runner2.py`、`fixtures_runner2.json`、`fuzz_decimal_extreme.py`、`agent_paper_probe.py`、`agent_state_probe.py`、`src/bin/date_probe.rs`、`src/bin/edge_probe` 等）。

## 0. 结论（是否建议把 paper 模式接为默认）

**不建议把 paper 模式（`paper create/run` 及 agent 的 `paper_session_id` 路径）接为默认；`list/status/step/export` 本地路径与 agent paper 模式的“正常输入”质量已明显提高，但仍应先修本轮 F1/F2（JSON 非有限 token 与哨兵串冲突）与 F3（极端 Decimal add/sub）再扩大默认范围。`paper create` 继续保留 Python 回退（R9/qagent-data 仍未通过第二轮复审的可作为默认结论），`paper run` 继续 Python。**

- 首轮 R1–R9 的**声明修复基本落地**：332/332 差分、41 tests、golden 3,417,048 字节一致；R1 tie 互读、R2 正常非有限值、R3 声明的字符串指数、R4 ISO 日期、R6 Windows `.JSON`、R7 已声明的 14 类重哈希形态、R8 clean 不泄露、锁互操作、9 个 agent paper 共享状态 case 均已复验通过（见 §2）。
- 但修复引入了/残留了会破坏**正常共享状态**的问题：
  1. **F1（P1）** `Json::parse` 声称接受 Python 的 `NaN`/`Infinity`/`-Infinity`，实际 `prepare_python_tokens` 把裸 token 替换成含原始 U+0001 控制字符的字符串字面量，serde 一律拒绝；含这些 token 的状态在 Python 可被载入并按规则报错/列目录，Rust 直接 `Paper session unavailable or invalid`。
  2. **F2（P1）** `restore_python_tokens` 把**合法字符串** `"\u0001__DSH_PY_NAN__\u0001"` / `INF` / `NEGINF` 还原成 NaN/Inf/-Inf。正常 `paper step --summary`（或模型 `paper_step` 的 `decision_summary`）若恰为该串，Python 后续 `status/step/export` 正常，Rust 报 `Out of range float values are not JSON compliant: ...`，agent paper 模式对已有共享状态直接失败 `non-finite float`。无需手工改状态即可触发。
  3. **F3（P1/P2）** 为 R3 新增的 `Dec::add_window` 在非零操作数指数差 >4096 时把结果指数算错（系统性 ×10，且忽略 sticky）；3,358 例极端 fuzz 中 102 例 add/sub 不一致；通过 R7 允许的重哈希状态（`account.cash="25e-999998"` + 持仓）可让 `status/step` 的 equity 12.16 → 121.6、drawdown 0.9998782 → 0.998782，两边均返回 0 却结果不同。正常 `create_session` 产生的状态不会达到该指数差，但公开 `Dec` API 与 R7 手工状态可触发。
- 另有 F4（runner short-circuit 3 例）、F5（clean 失败文本/位置不等价、Python traceback vs Rust 格式化）、F6（非对象 account / 缺 symbol 快照等仍严格 unavailable，已文档化）、F7（agent paper 共享状态字节未直接对拍，sentinle 状态分叉）与 R9 继承风险。

## 1. 基线与复审期间并发修改

- HEAD `ac25a63`（2026-12-22 01:45）；`rust/qagent-paper` 干净；复审期间观察到 `rust/qagent-agent/src/loop_.rs` 被其他 agent 修改（未提交，非本报告改动），`rust/qagent-data` 有第二轮 REVIEW-2 / REVIEW-2-FIXES（01:57 更新）。本报告以当前已构建二进制实测：`paper-driver.exe` 01:47、`qagent.exe` 23:54、`agent-driver.exe` 01:55；`paper-driver` 与 `qagent.exe` 均含 R1–R9 修复。
- 基线实测（本会话重跑）：
  - `cargo test --offline --manifest-path rust\qagent-paper\Cargo.toml`：**41 passed / 0 failed**（lib 10、cli 6、golden 1、paper 16、runner 8）。
  - `tests/differential.py`：**20 场景 / 332 行 / 332 字节一致 / 241 条断言 / golden 3,417,048 字节且一致**。
  - `qagent-data` 第二轮复审结论仍是**不建议作为唯一生产默认数据层**（D15 等未修、网络未 live 验证）；本报告沿用该结论。
- 本轮探针（均不写入仓库）：
  - 重新运行首轮 `price_probe.py`（9 场景）、`state_probe.py`（14 场景）、`create_interop.py`（normal/tie）、`compare_fixture.py`（`fixtures_probe1/weekend/cross_year/session_bound.json`）、`lock_probe.py`、`fuzz_decimal.py`、`fuzz_repr.py`。
  - 新增 `round2_probe.py`（哨兵、clean 失败、create 错误脱敏、重哈希 account/短行/缺字段/巨大 cash、CLI 错误路径）、`fuzz_decimal_extreme.py`（3,358 例极端指数）、`fixtures_runner2.json`（runner short-circuit/顺序）、`date_probe.exe`（非 ASCII/ISO 周日期边界）、`agent_paper_probe.py`（agent 9 个 paper case + 自建 sentinel/clean case）、`agent_state_probe.py` 尝试比较 agent 写出的 paper state（两侧 harness 均在结束删除 home，未取得字节；见 §4）。

## 2. R1–R9 复核结果（逐项）

| 项 | 结果 | 本轮证据 |
|---|---|---|
| R1 float tie / 状态摘要互读 | **通过** | `price_probe.py` `tie_float` **0 差异**；`create_interop.py` normal 与 tie 的 status/list/step/status/export 输出与 state 字节均一致；`fuzz_repr.py` 37,691 个 f64 新实现 **0 不一致**（旧实现仍复现 7 例）；差分含 `float_repr_tie`。 |
| R2 非有限值（正常路径） | **通过** | `extreme_mark` **0 差异**（Python `Out of range ... inf` / 状态不变 / 后续正常；Rust 一致）；重哈希 `account.cash="1E+400"` 的 `list/status/step/export` 0 差异；`cli_test` 10 项含 `clean` 非有限。**但 token 载入见 F1/F2。** |
| R3 `initial_cash` 字符串指数 | **通过（声明的形态）** | 旧 `fixtures_probe1.json` `cash_edges` 0 差异；`fuzz_decimal.py` 9,412 例（含 `1e_2`/`1e999999999999` 等）**0 不一致**。**但新增 `add_window` 见 F3。** |
| R4 ISO 周/日期 | **通过** | `date_edges` 0 差异；`date_probe.exe` 复核 `2024-W01/2024W01/2024W011/2026-W01-1/2019-W01-1/2025-W01-1/2024-W01-9/9999-W52-1/6/7/9999-W52-5/0001-W01-7/0004-W53-1/2020-W53-7/2024-W53-1` 与 Python 25+ 形态一致（含非 ASCII `2024W0é`→`Invalid isoformat`，不 panic）。 |
| R5 runner mock/typed 边界 | **部分通过** | `runner_edges` 剩余 4 处仅为 typed reply 非字符串/缺字段（driver 报 `TypeError("RunnerBackend requires string run_id and status")`，文档化）；非 mapping observation/last_step 已对齐。**新发现 short-circuit 3 例见 F4。** |
| R6 Windows `.JSON` | **通过** | `state_probe.py` `dot_json_ext` list/status/export/state **0 差异**（Python 列会话，Rust 同样列出）。 |
| R7 重哈希/手工状态 | **基本通过（声明的 14 类）** | `state_probe.py` 14 例全 **0 差异**；额外 `extra_account`（含 execute 保留 account 额外键）、`row0..row4`、`positions_list`、`missing_initial`、`missing_initial_and_source`、`source_int`、`huge_cash`、`huge_cash_traj` 均 0 差异。**残留见 F1/F2/F3/F6。** |
| R8 clean/argparse | **泄露修复通过；错误文本部分不等价** | `clean` 非有限/失败不再回退未脱敏值；`clean_sk/plain`、单反斜杠均 0 差异。**F5：clean 失败时 Python traceback vs Rust 格式文本、列号不同；argparse 仍是文档化的窄实现。** |
| R9 provider 依赖 | **未变；不建议作为生产默认** | `DataClientProvider` 未改，依赖 `qagent-data` 第二轮复审结论（D15 未修、若干成功/失败分叉、无 live 验证）；本轮仍只有 `FixtureProvider`/脚本 provider 离线证据。详见 §3.8。 |
| 跨进程锁 | **通过（回归）** | `lock_probe.py`：Python 持锁 2s→Rust 等待成功、Rust 持锁 2s→Python 等待成功；持锁 7s→双方 `TimeoutError`/状态不变；混合并发 3 轮 counts (2,1)、cursor=2、traj=2；两个 Rust 进程并发 2 轮同样 (1,2)。 |

## 3. 新发现（可复现）

### F1（P1，R2/R7 声明与实现不符）`Json::parse` 实际不接受 Python `NaN`/`Infinity`/`-Infinity`

- 代码：`json.rs::prepare_python_tokens` 把裸 token 替换成 `NAN_SENTINEL = "\u{1}__DSH_PY_NAN__\u{1}"` 等字符串，并 `out.push_str(...)` **未转义**地写入 JSON 文本；U+0001 是原始控制字符，serde_json 直接拒绝（`expected value at line 1 column 6`），`restore_python_tokens` 根本到不了。
- 实测（`paper-probe.exe` `jsonparse`）：`{"x":NaN}`、`{"x":Infinity}`、`{"x":-Infinity}`、`[NaN]` 全部 `ok:false`；Python `json.loads` 均成功。`{"x":"NaN"}` 与数字正常。
- paper 级实测（重哈希无关，仅加原生 token）：
  - 状态 `trajectory=[{"attempt":1,"decision_summary":"x","weird":NaN}]`（Python `json.dumps(..., allow_nan=True)` 生成，`snapshot_id` 不变，`_load` 在 Python 合法）：
    - Python：`list` 成功（退出 0）；`status`/`export` 载入后因 `clean` 的 `allow_nan=False` 报 `错误: Out of range float values are not JSON compliant: nan`；`step` 保存前同样报错、状态不变。
    - Rust：`list`/`status`/`export`/`step` 全部 `错误: Paper session unavailable or invalid`（`list` 为空数组，退出 0）。
  - 同理 `account.cash=Infinity` 等 token：Python 可载入并报 `Expected a finite number`（或对应字段错误），Rust 一律 unavailable。
- 影响：R2/PORT-NOTES 的补充说明“parser accepts Python tokens”不成立；任何手工/旧工具写入 `NaN`/`Infinity` 的 Python 合法 JSON 状态与 Python 行为分叉。虽正常 `create_session` 不产生裸 token，但 R7/R2 明确声明了该载入语义，且本轮测试覆盖了 `clean` 非有限却不覆盖载入。
- 建议：去掉 in-band 哨兵；用真正的 tokenizer/手写 JSON 扫描在字符串外识别 `NaN`/`Infinity`/`-Infinity`，或先把裸 token 替换为**合法转义**的哨兵并只在 tokenizer 标记处还原。建议 case：`paper_state_python_nonfinite_tokens`（trajectory NaN/Inf、account Infinity、snapshot Infinity；list/status/step/export）。

### F2（P1，正常路径可触发）哨兵字符串碰撞：合法 summary 被当成非有限浮点

- 根因：`Json::parse` 解析后 `restore_python_tokens` 对整棵树任意 `Json::Str` 做精确相等判断，`"\u0001__DSH_PY_NAN__\u0001"` / `INF` / `NEGINF` 变成 `Float(NaN/Inf/-Inf)`；这些字符串可由用户/模型通过 `paper step --summary` 或 agent `paper_step.decision_summary` 写入（校验只限长度，不限制控制字符），无需手工改状态。
- 实测（`round2_probe.py` sentinel_nan/inf/neginf；`agent_paper_probe.py`）：
  - 用 Python `step_session(..., "hold", "\u0001__DSH_PY_NAN__\u0001")` 建状态；随后：
    - Python CLI `status` 退出 0，输出 `last_step.decision_summary` 原字符串；`step`/`export`/`list` 正常。
    - Rust CLI `status` 退出 1，`错误: Out of range float values are not JSON compliant: nan`；`step` 退出 1（状态未推进），`export` 退出 1；`list` 因会话仍有效显示旧 cursor（之后两边 cursor 1 vs 2 分叉）。`INF`/`NEGINF` 分别报 `... inf` / `... -inf`。
  - agent paper 模式共享状态：Python agent 在含该 summary 的 state 上正常完成第二步（`outcome=held`, `execution_date=2024-01-02`, report 正常）；Rust agent 同一状态在初始化/clean 阶段失败，report 为 `未推进…- non-finite float`、`status=partial`、`context {}`。`agent_paper_probe.py` 的 `paper_sentinel_state` 复现；新状态同一轮写入 sentinel summary 时两边暂一致（尚未二次载入），下一轮才分叉。
- 影响：对“正常状态文件”的跨实现互读是确定性破坏；agent paper 模式若某轮模型输出该串，下一轮/后续 `paper status` 即分叉。概率低（需精确控制字符串），但没有手工改状态、没有非法输入，且 U+0001 可出现在 JSON 字符串与模型输出中。
- 建议：同 F1 根除 in-band 哨兵；或至少为哨兵使用无法在字符串中出现的结构（需改解析架构）。建议 case：`paper_summary_sentinel_collision`（nan/inf/neginf；paper CLI + agent 二次运行共享状态）。

### F3（P1/P2，极端指数 / R7 手工状态）`Dec::add_window` 指数错误（系统性 ×10）且忽略 sticky

- 代码：`decimal.rs::add_window`（及 `top_window`）在 `top - exp > 4096` 时只取顶部 `prec+2` 位；`add_digits`/`sub_digits` 返回 `width+1`/`width` 位，`first` 去掉前导零后却把 `exp = base_exp + first`，导致 `base_exp` 多进一位（结果 ×10）；同时 `top_window` 返回的 sticky 被丢弃，`round_coeff` 看不到低位的非零尾巴，半偶数舍入的 tie 也会判错。
- 实测（`fuzz_decimal_extreme.py`，3,358 例，prec 28/40，指数 ±999999/±4096/±5000/±1000000 等）：
  - **102 例 add/sub 不一致**（56 add、46 sub；全部 gap >4096），mul/div 在该批随机中无不一致；另有 300 例 Python `decimal.Overflow`（Rust 不建模，PORT-NOTES 已声明，不计入新发现）。例：
    - `sub("9e1", "-25e-5000", 28)`：Python `90.00000000000000000000000000`；Rust `900.0000000000000000000000000`。
    - `add("15e-4097", "5e40", 28)`：Python `5.000…E+40`；Rust `5.000…E+41`。
    - `add("25e-4097", "1234567890123456789012345678901234567890e-999998", 40)`：Python `2.500…E-4096`；Rust `2.500…E-4095`。
  - paper 级复现（R7 手工/重哈希状态，snapshot_id 不变）：`initial_cash="100000"`，`account.cash=benchmark.cash="25e-999998"`，`positions["510300"]="1"`，`peak_equity="100000"`：
    - Python `status`：equity `12.16`、net_value `0.0001216`；`step hold`：equity `12.18`、drawdown `0.9998782`。
    - Rust `status`：equity `121.6`、net_value `0.001216`；`step hold`：equity `121.8`、drawdown `0.998782`。两边均退出 0，输出与状态（max_drawdown/peak 等）不同。
- 影响：正常 `create_session` 状态不会触发（持仓数量量化到 1e-12、价格是 f64、现金/权益指数差远小于 4096；初始现金可极小但无法成交），但公开 `Dec` API、R7 接受的手工状态、未来若有非量化/高精度持仓路径会触发；且 R3 以“支持 ±999999 指数”为卖点，该窗口实现未达等价。
- 建议：修正 `base_exp`/`first` 关系（应保持最低位位置不变），把两个 `top_window` 的 sticky 纳入舍入判定，或对 gap>4096 的 add/sub 先用有限窗口 + sticky 的精确算法；补 differential/单测 case `decimal_window_extreme_gap`（含 tie-sticky 例），并把 R7 状态 `add_window` 作为回归。

### F4（P2，runner mock/typed 边界残留）Python short-circuit 被 Rust 提前求值

- `runner.rs` 现在无条件先算 `generation_ok`（`attribute_get(&generation,"run_id")`），再算 `as_of_changed`/`advanced_flag`；原 `paper_runner.py` 是：
  `last_step = after.get("last_step") or {}` → `generation = last_step.get("generation") or {}` → `advanced = (as_of_changed and advanced_flag and (not generation or generation.get("run_id") == ...))`，因此当 `as_of_changed` 为 False 或 `advanced_flag` 为 False 时**不会**调用 `generation.get("run_id")`；`last_step.get("generation")` 本身仍会求值（所以 truthy 非 dict `last_step` 仍两边报 AttributeError，op0 一致）。
- 实测 `fixtures_runner2.json`（15 例）仅 3 例不一致：
  - op1：`as_of` 不变、`last_step={"advanced":true,"generation":[1]}` → Python 返回 `partial`（`Agent did not advance...`）；Rust 抛 `AttributeError: 'list' object has no attribute 'get'`（status_calls 2 vs 3）。
  - op5：`advanced:false, generation:[1]`（as_of 变化）→ 同上。
  - op6：`advanced:0, generation:[1]`（as_of 变化）→ 同上。
  - 其余 `last_step [1]`、observation `None/[]/0`、非 dict after/before、falsy generation、`advanced` 字符串等 12 例一致。
- 影响：真实 `status_session` 永远返回 dict、`generation` 是 dict；仅 ScriptedBackend/差分 mock 域；但 R5 声称已模拟 Python `get` 语义，仍可再对齐。
- 建议：把 `generation.run_id` 检查延迟到 `advanced_flag && as_of_changed` 成立后（仅做短路镜像），保留 `last_step.get("generation")` 的无条件求值；补 `runner_short_circuit` 3 例到 runner 差分。

### F5（P2，R8 clean 失败）泄露已修，但错误表示/位置不等价

- 已确认：`clean` 对非有限抛 `ValueError`、对替换后非法 JSON 抛 `JSONDecodeError`，不再回退未脱敏值（单测通过；`clean_sk/plain`、单反斜杠 0 差异；`clean_quote` step 的状态两边都推进、state 字节一致，只有 stderr 不同）。
- 实测（`round2_probe.py`）：
  - `LLM_API_KEY='"'` + summary 含 `"`：Python `paper step/status/export` 在 main 的 `except` 中再次 `clean(detail)` 失败，**未捕获 traceback**（stderr 末行 `json.decoder.JSONDecodeError: Expecting value: line 1 column 2 (char 1)`，退出 1）；Rust 打印 `错误: Expecting value: line 1 column 2 (char 1)`（第二次 clean 的错误消息），退出 1、无 traceback。
  - `LLM_API_KEY='\n'`（两字符反斜杠+n）+ summary/start 含该串：两边退出 1；Python `错误: Invalid \escape: line 1 column 8543 (char 8542)`，Rust `... line 1 column 7674 (char 7673)`（export 224/223 vs 207/206）——原因是 `agent.clean` 的 `json.dumps` 默认 `, ` / `: ` 分隔符，而 Rust `Json::dumps` 为紧凑 `,`/`:`，列号天然不同。
  - `paper create --start 'bad"date'`（env secret `"`）与 `bad\ndate`（secret `\n`）：Python 同样 traceback；Rust `错误: Expecting value...` / `错误: Invalid \escape: line 1 column 33 (char 32)`。
  - 对照：`clean_plain`（`plainsecret123`）与 `create_err_plain` 完全一致。
- 影响：泄露风险已消除；但“失败错误按原文”在 clean 失败路径仍不精确（尤其是双失败 traceback），且位置信息永远因分隔符不同。PORT-NOTES 已注明“exact text not claimed”，本轮把它作为可复现边界记录。
- 建议：如要完全对齐，`clean` 的序列化用 Python 默认分隔符（`, ` / `: `）或把位置换算到 spaced 输出；CLI `except` 处理器模拟 Python 二次 clean 失败时的未捕获行为（或明确作为 known-diff）；补 `clean_failure_text`（`"`、`\n`、create 错误）case。

### F6（P2/P3，R7 边界，已文档化）结构性状态仍严格 unavailable

- `account`/`benchmark` 为非对象（如 `[]`）：Python `_load` 接受，随后 `account["cash"]` 抛 `TypeError`，CLI `错误: TypeError`；Rust `Account::from_json` 拒绝 → `错误: Paper session unavailable or invalid`。
- `snapshot.prices` 缺某 symbol（重哈希）：Python `_load` 接受；`status` 用 `_bars` 抛 `KeyError`（CLI `错误: KeyError`）；`export` **成功**（只读 trajectory）；Rust `parse_snapshot` 直接 unavailable，`export` 也失败。
- 这些正属于 PORT-NOTES 声明的“非对象 account、快照结构缺口严格拒绝”；本轮不作为回归缺陷，但说明 R7 “lossless”仅覆盖列出的 14 类。建议把 `state_structural_strict_contract` 写成文档化 case；若要与旧 state 互操作，可仅放宽 `account` 非对象到使用时报 `TypeError`、`snapshot.prices` 缺 symbol 延迟到 `_bars` 报 `KeyError`（与 `bars` 现有实现风格一致，成本低）。

### F7（P2，agent paper 模式共享状态）正常 9 例通过；共享 state 字节未直接对拍；仅发现 F2 分叉

- `agent_paper_probe.py` 重跑 `qagent-agent` 既有 9 个 paper case（`paper_hold_success/execute_success/numeric_prose_gate/citation_gate/no_step/repeat_step/step_blank/unknown_case_id/completed_session`）：**9/9 字节一致**（真实 qagent-paper + Python 生成的 `paper-home` 共享状态）；新增 `paper_clean_quote`（env secret `"`）**1/1 一致**（两边同一 `JSONDecodeError` 处理）；`paper_sentinel_new_summary` 单轮 **1/1 一致**；但 `paper_sentinel_state`（已有状态含 sentinel summary）**0/1**：Python 正常推进并完整 report，Rust `non-finite float`、`status=partial`、`context={}`（= F2）。
- 共享状态**字节**未由 agent harness 直接比较：`tests/differential.py` 的 `run_python` 与 `agent-driver.rs` 都在结束时 `rmtree/remove_dir_all` 临时 home，observation 不含 `paper/<sid>.json`；`agent_state_probe.py` 隔离 TEMP 后仍拿不到 home。因此不能宣称“agent 写出的 paper state 与 Python 逐字节一致”；只能由 paper 级 `step_session` 的 audit_context 差分 + agent 9/9 报告间接支持。建议在 agent differential 增加 `paper_state` 字段（运行结束前读 file）或允许保留 home。
- 其余 agent paper 模式已知限制：`case_ids` 成功登记路径（`get_historical_cases` → `paper_step`）仍未有自定义知识库 fixture；`paper run` 仍是 Python 回退；真实模型/SSE 未测。

### F8（R9，继承）provider 与真实数据源

- `DataClientProvider`/`create_session` provider 代码本轮无改动；`qagent-data` REVIEW-2 仍列 D15（`get_calendar` 非归一化/带时区/整数日期）、若干 provider 成功/失败分叉、真实端点未 live 验证，并明确“不建议作为唯一生产默认”。
- paper 层：历史 provider 失败仍被折叠为 `"{symbol}: paper history unavailable, incomplete, or invalid; no session created"`，所以部分 qagent-data 失败分叉在 paper 可见面合并；但日历错误直接冒泡（错误文本/类型随 qagent-data），且 qagent-data 一边成功一边失败（如 D15/结构化页）仍会使 `paper create` 分叉。本轮离线未新增真实网络/DataClient 端到端；`FixtureProvider` 的 source 字符串/调用顺序/错误折叠由既有差分覆盖。
- 结论：`paper create` 保留 Python 回退；不要把 332 行离线差分当作生产数据证据。

## 4. 未覆盖 / 不可信声明

- 真实 AKShare/Tencent/HTTP/代理/TLS/重定向/超时/GBK/响应大小/真实 `DataClient` 端到端；`DataClientProvider` 仅代码与常量核对，沿用 qagent-data REVIEW-2。
- 真实模型/SSE/工具循环与 `paper run` 真实 agent；agent paper 模式的 state 字节未直接对拍（见 F7），`case_ids` 成功登记未建自定义知识库 case；`paper run` 仍 Python。
- `paper create` 成功路径的 CLI + run history 完整端到端（离线无真实数据源；`cli_test` 有 fixture 注入，但本报告未独立复现成功 create 的 SQLite 行对照）；失败 create 的 run history 未独立复查。
- 文件系统：权限/只读/磁盘满/rename 失败/50 MB 边界/非 UTF-8/BOM/`~` home（app 已 expanduser，direct API 未模拟）/symlink 目录/锁文件损坏；Unix `flock` 只编译未运行。
- 极端数值：`fuzz_decimal_extreme` 仅 3,358 例、指数集合有限；未穷举 `apply_context` 的 subnormal 半偶数舍入、`Etiny` 边界、正溢出、`quantize` 越界、`NaN`/Inf 算术；F3 的 sticky tie 例未单独构造（代码审阅推断）。
- 状态：未 fuzz 任意嵌套/超长整数/超深 JSON/重复 key/snapshot 缺失 symbol 的所有组合；`cursor` `i64` 之外、`evaluation_dates` 非字符串等未改（文档化严格）。
- clean：未枚举所有密钥/转义组合，只验证了 `"`、`\n`、单 `\`、`sk-`、普通串；CPython 消息映射仅常见 6 类，任意畸形替换输出不保证。
- 并发：仅 Windows 跨进程；未测 5s 下 Python 启动慢时的竞态细节（本轮 D 已在启动快时稳定超时）与多进程同时 `create`/`export` 混合；`list`/`export` 与 step 并发未单独测。
- 本轮其他 agent 并发修改 `qagent-agent/src/loop_.rs`、`qagent-data/*`；提交时需重建所有二进制并重跑 agent/paper/data 测试。

## 5. 建议与新增 case

**是否把 paper 模式接为默认：不建议。** 保留现状（app 的本地 `list/status/step/export` 可继续；`paper create`、`paper run`、agent paper 模式作为默认入口不切），先修：

1. **F1+F2（必须）**：重做 `Json::parse` 的 Python 非有限 token 处理，移除 in-band 哨兵；保证 tokens 能解析且合法字符串永不被改写。补 `paper_state_python_nonfinite_tokens`、`paper_summary_sentinel_collision`（paper + agent 二次运行）。
2. **F3（高优先）**：修正 `add_window` 的 base_exp/first + sticky；补 `decimal_window_extreme_gap` 与 R7 手工状态 case；若暂不修，在 PORT-NOTES 明确“gap>4096 不支持”并禁止 R7 把该域算作已覆盖。
3. **F4（低风险但便宜）**：runner 延迟 `generation.get("run_id")` 到 `advanced_flag && as_of_changed` 之后；补 `runner_short_circuit` 3 例。
4. **F5**：决定 clean 失败文本口径（是否对齐 Python spaced 列号/二次失败 traceback）；至少把当前差异写入 PORT-NOTES 并补 `clean_failure_text`。
5. **F7**：agent differential 增加 paper state 字节/审计字段比较；补“已有 sentinel/非有限 token 状态 + agent paper 模式”回归。
6. **F6**：把 structural strict 契约固化为 case；可低成本放宽 account 非对象 / 缺 symbol 延迟报错。
7. **R9**：`paper create` 继续 Python 回退；等 qagent-data REVIEW-2 项完成 + live 探测后重评。

建议 case 清单（按优先级）：`paper_state_python_nonfinite_tokens`、`paper_summary_sentinel_collision`、`paper_agent_paper_state_bytes`、`decimal_window_extreme_gap`、`runner_short_circuit`、`clean_failure_text`、`paper_state_structural_strict_contract`、`paper_add_window_rehashed_state`。

## 6. 复现入口（仓库外探针）

```powershell
$repo = 'E:\Users\Desktop\qa\量化agent-旧仓归档-20261208-005022'
$probe = 'E:\Users\Desktop\qa\paper-review-probe'
$env:PYTHONPATH = "$repo\src"

# 基线（仓库内）
& 'F:\环境\rust\cargo\bin\cargo.exe' test --offline --manifest-path "$repo\rust\qagent-paper\Cargo.toml"
& "$repo\.venv\Scripts\python.exe" "$repo\rust\qagent-paper\tests\differential.py"

# 首轮回归（现均 0 差异；runner_edges 仅剩 4 个 typed reply 例）
& "$repo\.venv\Scripts\python.exe" "$probe\price_probe.py"
& "$repo\.venv\Scripts\python.exe" "$probe\state_probe.py"
& "$repo\.venv\Scripts\python.exe" "$probe\create_interop.py"
& "$repo\.venv\Scripts\python.exe" "$probe\compare_fixture.py" "$probe\fixtures_probe1.json"
& "$repo\.venv\Scripts\python.exe" "$probe\compare_fixture.py" "$probe\fixtures_weekend.json"
& "$repo\.venv\Scripts\python.exe" "$probe\compare_fixture.py" "$probe\fixtures_cross_year.json"
& "$repo\.venv\Scripts\python.exe" "$probe\compare_fixture.py" "$probe\fixtures_session_bound.json"
& "$repo\.venv\Scripts\python.exe" "$probe\lock_probe.py"
& "$repo\.venv\Scripts\python.exe" "$probe\fuzz_decimal.py"
& "$repo\.venv\Scripts\python.exe" "$probe\fuzz_repr.py"

# 本轮新发现
& "$repo\.venv\Scripts\python.exe" "$probe\round2_probe.py"          # F2/F5/F6 + R7 额外
& "$repo\.venv\Scripts\python.exe" "$probe\fuzz_decimal_extreme.py"  # F3（102 add/sub、300 overflow）
& "$repo\.venv\Scripts\python.exe" "$probe\compare_fixture.py" "$probe\fixtures_runner2.json"  # F4（3 例）
& "$repo\.venv\Scripts\python.exe" "$probe\agent_paper_probe.py"     # 9/9 现有；sentinel_state 分叉
# 单点：F1 Json::parse 裸 token；F3 手工状态；date_probe
& "$repo\rust\qagent-paper\target\debug\paper-probe.exe"   # 见 round2 命令与 probe/src/main.rs jsonparse
& "$repo\rust\qagent-paper\target\debug\date_probe.exe" "2024-W01" "2026-W01-1" "2024-W01-9" "2024W0é"
```

说明：探针二进制复用 `rust/qagent-paper/target` 作为 target-dir，故该 target 下额外出现 `paper-probe.exe`、`create_probe.exe`、`lock_probe.exe`、`date_probe.exe`（构建产物，非源码改动）；`round2_probe.py`/`state_probe.py` 等在 `tmp_*` 下建立临时 home，可删除。本轮探针导入 `qagent-agent/tests/differential.py` 时设置了 `PYTHONDONTWRITEBYTECODE=1`，未改 agent tests；`agent_state_probe.py` 因两侧 harness 删除 home 未取得 state 字节（F7）。

## 7. 给 lead 的最小行动清单

1. 修 F1/F2：重写 Python token 扫描，移除/隔离哨兵；跑 `paper_state_python_nonfinite_tokens`、`paper_summary_sentinel_collision`、agent 二次运行。
2. 修 F3：`add_window` exponent/sticky；补 `decimal_window_extreme_gap`；在 R7 文档与 case 中明确 gap>4096 与正溢出未等价前，不宣称 extreme exponents 完整。
3. 修 F4 runner 短路；决定 F5 clean 失败文本口径；补 F6 结构性契约 case。
4. 保持 `paper create`/`paper run` Python 回退；agent paper 模式在 F1/F2 修完、agent state 字节对拍加入后再讨论默认；不把 332 行离线差分当生产数据证明。
5. 更新 `rust/MAP.md` 状态与 PORT-NOTES 的“parser accepts Python tokens / R2-R3-R7 已修”表述，引用本报告 F1–F7 与 §4 未覆盖项。
