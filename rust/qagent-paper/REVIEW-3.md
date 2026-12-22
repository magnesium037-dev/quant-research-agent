# `rust/qagent-paper` 第三轮独立复审报告

复审日期：2026-12-23 00:48–01:18（Windows x64，离线）。对象：HEAD `91bafbd`；工作区在复审期间有 `rust/app/src/units/paper.rs` 被其他 agent 并发修改（未提交，非本报告改动）。方式：先复核 REVIEW-2 的 F1–F7 与 `decimal.Overflow` 修复，再独立找新差异；真实 Python 3.12.10（`PYTHONPATH=src`、`.venv\Scripts\python.exe`）与合成数据对照 `paper-driver.exe`、`qagent.exe`、`agent-driver.exe`；只读 `qagent-agent` paper 模式、`rust/app` 的 `paper run` 接线、`qagent-data` 的 REVIEW-2/REVIEW-2-FIXES。**仅新增本文件**；未改源码、tests、fixtures、golden、MAP、原 Python；未 commit/push。探针在仓库外 `E:\Users\Desktop\qa\paper-review-probe`。

## 0. 结论（是否建议把 paper 模式接为默认）

**本轮 F1–F7 与 overflow 的声明修复均经独立复验成立，未发现正常路径回归。建议：本地 `list/status/step/export`、agent 的 paper 模式、`paper run`（真实 SQLite store + 真实 paper state；模型/数据走既有注入边界）可以作为 app 默认路径，但 `paper create` 的真实数据源与真实模型/联网路径仍不应宣称为已验收默认——保留 Python 回退或先取得 qagent-data/agent 的 live 结论。**

- 正常路径：332/332 差分、41→**49 tests**、golden 3,417,048 字节一致；agent paper 12/12 场景与 **12/12 共享 paper state 字节一致**；app `paper_commands` 2 tests（含 `paper run` 1/2 步、create、list/status/step/export 等 paper 用例）通过；跨进程锁、并发、溢出、非有限 token 状态在正常/边界输入上均与 Python 一致。
- 新发现均集中在**手工重哈希/极端输入**：N1（JSON 手写解析器：孤立 surrogate 转 U+FFFD、少数非法 JSON 的错误位置/BOM 文本不同；U+2028 行协议影响 harness）、N2（`_execute` 的 fees/notional 末次 add 未 `ensure_finite`，但当前输出/保存编码会同样失败，实测无 CLI 差异）。N1 不阻断正常 paper 模式默认，但应记录/补 case；F6（非对象 account、缺 symbol 快照等严格 unavailable）仍为已文档化边界。

## 1. 基线与并发状态

- HEAD `91bafbd`；`rust/qagent-paper` 干净；复审期间 `rust/app/src/units/paper.rs` 为 `M`（其他 agent），本报告 app 测试/探针基于当前工作树与已构建二进制（`paper-driver` 01:47、`qagent.exe` 00:06、`agent-driver.exe` 00:11）。
- 重跑基线（本会话）：
  - `cargo test --offline --manifest-path rust\qagent-paper\Cargo.toml`：**49 passed / 0 failed**（lib 13、cli 8、golden 1、paper 18、runner 9）。
  - `tests/differential.py`：**20 场景 / 332 行 / 332 字节一致 / 241 断言 / golden 3,417,048 字节且一致**。
  - `cargo test --offline --manifest-path rust\app\Cargo.toml --test paper_commands`：**2 passed**（覆盖 `paper run` 1/2 步、create、list/status/step/export；app-cases 共 332 文件/97+ 用例）。
- 本轮探针（仓库外，均未写仓库）：
  - 重新运行 `fuzz_decimal_extreme.py`（3,358 例）、`fuzz_decimal.py`（9,412 例）、`compare_fixture.py fixtures_runner2.json`（15 例）、`round2_probe.py`、`agent_paper_probe.py`、`agent_state_compare.py`、`fuzz_json.py`（本轮新增）、溢出/`\ud800` 手工状态探针。
  - 说明：`paper-probe.exe` 已按 PORT-NOTES 的 overflow 补丁重建；`fuzz_decimal_extreme.py` 的 300 个正溢出用例现在都按 `Overflow` 对齐（`overflow_untrapped=0`）。

## 2. F1–F7 / Overflow 逐项复核

| 项 | 结果 | 本轮独立证据 |
|---|---|---|
| F1 Python 非有限 token | **通过** | `fuzz_json.py`：`[Infinity,-Infinity,NaN]`、`{"a":NaN,"b":Infinity}`、`{"NaN":NaN}` 等与 Python 一致；手工状态 `trajectory[0].weird=NaN`：Python/Rust 的 `list` 均成功，`status/step/export` 均 `错误: Out of range float values are not JSON compliant: nan`；`account.cash=Infinity`：`list` 成功，`status/step` 均 `错误: Expected a finite number`（`export` 均成功、仅 home 路径不同）。`snapshot.price=Infinity` 由 crate 测试覆盖（`unavailable`/list 跳过）；`prepare/restore` 哨兵已从源码移除。 |
| F2 哨兵字符串碰撞 | **通过** | `round2_probe.py` sentinel_nan/inf/neginf：`status/step/status/export/list` 全 same=True；`agent_paper_probe.py` 既有共享状态含 `__DSH_PY_NAN__` summary 的 `paper_sentinel_state` **1/1 匹配**（Python/Rust 均正常推进）；`paper_sentinel_new_summary` 1/1；旧 `\u0001__DSH_PY_NAN__\u0001` 等保持字符串。 |
| F3 `Dec::add_window` | **通过（复核范围）** | `fuzz_decimal_extreme.py`：**cases=3358 mismatches=0 overflow_untrapped=0**（含 REVIEW-2 的 102 个 add/sub 例与 300 个 overflow）；`fuzz_decimal.py` 9,412 例 0 不一致；REVIEW-2 的 `9e1 - (-25e-5000)`、`15e-4097 + 5e40` 等例通过。PORT-NOTES 声明的“equal-window/tail beyond short-tail”仍未穷举（见 §4）。 |
| Positive/Negative Overflow（paper 边界） | **通过** | 手工状态：`initial_cash="1e-999999"`、`cash=±1e999999`（`peak_equity=1e999999`，负例 `max_drawdown="2"`）：`status/step` 双方均 `错误: Overflow`、退出 1、state 不变；`list` 双方成功；`export` 成功且（path 归一后）内容一致。`trajectory NaN`/`account Infinity` 的 `list/status/step/export` 均与 Python 同向。巨大 `account.fees="9.999…e999999"` 时 `status/step` 双方均 `错误: Out of range float values are not JSON compliant: inf`、state 不变（见 N2 的隐藏路径）。 |
| F4 runner short-circuit | **通过** | `fixtures_runner2.json` 15 行 **mismatches=0**（REVIEW-2 的 op1/op5/op6 现在 Python/Rust 均 `partial`、无 AttributeError；truthy 非 dict `last_step` 等其余边界仍一致）。 |
| F5 clean 失败 | **部分对齐（与 PORT-NOTES 一致）** | `clean_backslash_n`（secret=`\n`）的 `step/status/export` 现 **same=True**（列号与 Python 一致）；`clean_sk/plain`、单反斜杠均一致；`clean_quote`（secret=`"`）：两边退出 1、state 相同，Python 仍为未捕获 **traceback**（多行帧），Rust 打印 Python 的最终未捕获行 `json.decoder.JSONDecodeError: Expecting value: line 1 column 2 (char 1)`；`create --start 'bad"date'` 与 `bad\ndate` 同模式。无未脱敏回退。 |
| F6 结构性严格边界 | **仍未改（已文档化）** | `round2_probe.py` `mut_account_list`：Python `错误: TypeError`，Rust `错误: Paper session unavailable or invalid`（status/step）；其余 `row0..row4`、`extra_account`、`positions_list`、`missing_initial/source`、`huge_cash*` 全 same=True。 |
| F7 agent paper 共享状态字节 | **通过** | `agent_paper_probe.py` 既有 paper 场景从 9 增到 **12/12 字节一致**（新增 `paper_model_int/list/true`）；`agent_state_compare.py`（repo cwd，`keep_home`）**agent paper state bytes matched 12/12**（31934/32585/31922/31922/22886/31922/22886/22886/40426/22886/22886/22886 字节）；sentinel 状态 1/1、clean quote 1/1。 |
| `paper run` app 路径 | **通过（fixture/1–2 步）** | 读 `rust/app/src/units/paper.rs`：新增 `AppPaperBackend`（真实 `Store` + `run_research` paper 模式 + fixture `ScriptedModelClient`/生产 `client_from_env`）；app `paper_commands` 测试 2/2 通过，覆盖 `paper-run-fixture`（1 步）与 `paper-run-steps2-fixture`（2 步）；exit 1 对 partial/failed 与 Python 对齐。真实模型/SSE 未测。 |
| 并发锁（仅回归） | **沿用第二轮结论** | 本轮未改 `persist.rs`；第二轮实测 Python/Rust 双向等待、5s `TimeoutError`、混合并发与双 Rust 进程串行均通过；本轮未重跑 `lock_probe.py`（无代码改动），不计为本轮新证据。 |

## 3. 新发现（均为手工/极端输入；无正常路径回归）

### N1（P2/P3，JSON 手写解析器剩余边界）孤立 surrogate 被替换为 U+FFFD；少数非法 JSON 的错误位置/BOM 文本不同于 CPython

- 实测（`fuzz_json.py`，33 个合法 + 41 个非法输入）：
  - 合法/常规：数字、`-0`、`1e400`→Infinity、大整数、重复 key（首位置/末值）、`\u` 转义、代理对 `\ud83d\ude00`、`\/`、`\u0000`、裸 `NaN/Infinity/-Infinity`、sentinel-like 字符串、U+2028/U+2029 **均与 Python 一致**。
  - **孤立 surrogate**：`{"a":"\uD800"}`、`{"a":"\uDC00"}`、`{"a":"\ud83d"}`、`{"a":"\ud83d\u0041"}` → Python 保留 surrogate 字符；Rust 变成 U+FFFD（`�`）。paper 级（手工状态 `trajectory[0].decision_summary=chr(0xD800)`，snapshot_id 不变）：
    - Python `status`：退出 1，`错误: 'utf-8' codec can't encode character '\ud800' in position 14319: surrogates not allowed`；`export`：退出 1（position 168）；`list`：退出 0。
    - Rust `status`：退出 0，输出含 `�` 的完整 JSON；`export`：退出 0 并写文件；`list`：与 Python 一致。
    - （正常 `step_session`/`create_session` 不会保存孤立 surrogate：Python `_save().encode("utf-8")` 会失败；仅手工/旧工具状态或异常 provider 元数据可达。快照 source 含 surrogate 时 Python `_digest` 的 UTF-8 encode 失败 → unavailable，Rust 替换后摘要也不同；结果同为 unavailable 但成因不同。）
  - **非法 JSON 错误文本/位置**（`Json::parse` 直接 API 与 `clean` 的畸形输出）：`{"a":1.}` / `{"a":1e}`：Python `Expecting ',' delimiter: line 1 column 7 (char 6)` vs Rust `Expecting value: line 1 column 8 (char 7)`；`{"a":-NaN}` col 6 vs 7；`{"a":"\u12"}` Python col 8 vs Rust col 7；`\ufeff{"a":1}` Python `Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)` vs Rust `Expecting value: line 1 column 1 (char 0)`。其余 35 个非法例（空串、尾逗号、单引号、前导零、未终止串、坏转义、尾随数据、`NaNx`、`Infinityx` 等）的消息/位置逐字一致。
  - **行协议旁注**：`Json::dumps` 对 U+2028/U+2029 与 Python `ensure_ascii=False` 一样输出原始字符（合法 JSON）；但 `paper-driver`/`differential.py` 若用 `str.splitlines()` 读 Rust 行，会在 U+2028/U+2029 处把一行拆成两行（本轮 `fuzz_json.py` 初次读取即复现）。当前 golden 未含此类字符；若新增含 U+2028 的 summary/source case 需改为按 `\n` 切行，否则会出现 harness 假差异。
- 影响：不阻断正常 paper 模式默认；仅手工状态/异常元数据与 `clean` 极畸形输出。建议：要么在 parser 中保留 surrogate 并按 Python `json` 语义延迟到 encode（Rust 内部用 `String` 需用 surrogate-pass/专用表示或明确 known-diff），要么在 PORT-NOTES 明确“孤立 surrogate 规范化为 U+FFFD”；非法 JSON 位置差异可按 CPython 规则补齐 4 个分支。建议 case：`paper_json_lone_surrogate_state`、`paper_json_invalid_error_positions`、`paper_summary_u2028_line_protocol`。

### N2（P3，代码审阅）`_execute` 末次 `fees`/`notional` 加法缺少 `ensure_finite`

- `state.rs:1393-1396`：`total_fees = account.dec("fees")?.add(&fees, prec).to_py_string()`、`total_notional = ...add(...)` 之后未调用 `ensure_finite`。若手工状态令既有 `account.fees` 为 40 个 9×10^999999 且本次费用>0，加法会得到 overflow marker 并写成 `"Infinity"` 字符串；后续 `_account_view` 读取 `fees` 时以 `dec_json("Infinity")` 失败（`Expected a finite number`），候选被丢弃。
- 实测该 crafted 路径：`status/step` 双方均 `Out of range float values... inf`（因为 `before`/账户转出的 float 已 inf）、state 不变、无可见差异；但若未来 `_account_view` 不读 fees 或直接内部 API，则会把 `"Infinity"` 写入 state 而 Python 在 `_execute` 即抛 `decimal.Overflow`。建议把 `total_fees`/`total_notional` 纳入 `ensure_finite`（与 cash/notional 检查一致），补 overflow 边界单测。本轮未发现 paper-visible 差异。

### N3（P3，确认已知）clean 双失败 traceback 帧、`paper create` 数据源

- F5 的剩余差异仅是“Python 未捕获 traceback 的完整帧 vs Rust 最终行”，PORT-NOTES 已明确不保证；`clean_backslash_n` 列号已对齐。若要 CLI stderr 逐字节，需要模拟 traceback 帧（通常不值得，建议 known-diff/文档）。
- `paper create` 真实 provider 未 live 验证；`qagent-data` 仍有 REVIEW-2 的 D15/成功失败分叉与未 live 项（仓库另有数据 review-4 修复记录，未在本轮重新审计）。因此 `paper create` 仍不应作为生产默认唯一入口。

## 4. 未覆盖 / 不可信声明

- 真实网络/AKShare/Tencent、真实 `DataClient` 端到端、真实模型/SSE/工具循环：`paper run` 仅 app fixture（1/2 步）与 agent fake-model 12 例；`paper create` 仅 fixture；不包含真实 `client_from_env`/真实数据源。
- `paper run` 的 150 步上限、partial/failed 中途、store 写入/事件/记忆、`on_progress`、agent 真实 paper case_ids 成功登记（自定义知识库）未在 app 层独立验证；仅 app `paper_commands` 2 tests + agent 12 paper cases。
- Decimal：equal-window/tail beyond short-tail、次正规数/Etiny/正负溢出与 NaN/Inf 运算的更大规模组合未穷举；本轮 fuzz 仍为 3,358 极端 + 9,412 常规 + 300 overflow 例。Overflow 在 `qagent-episode` 等外部 `Dec` 调用方未验证（PORT-NOTES 声明）。
- JSON：未 fuzz 超长/深嵌套/重复 key 嵌套/所有 Unicode 转义组合；孤立 surrogate 之外的非法 UTF-8 原文；BOM 之后合法文本的 state；U+2028/U+2029 只确认 parser/dumps，不影响 CLI 正常输出但影响行式 harness（N1）。
- 状态：未重跑 `state_probe.py` 全量（本轮 `round2_probe.py` 覆盖 sentinel/account/rows/缺字段/巨大 cash/错误路径）；未重跑 `price_probe.py`、`compare_fixture.py` 的 probe1/weekend/cross_year/session_bound（代码未改这些路径，基线 332/332 仍覆盖）；F6 结构性 strict 契约未新增 case。
- 并发锁：本轮未重跑（无代码改动，沿用第二轮实测）；Unix `flock` 仍未运行；权限/磁盘满/rename 失败/50MB 边界/BOM/非法 UTF-8 state 未测；未测 `paper create` 与 `paper step` 同时并发。
- 复审期间 `rust/app/src/units/paper.rs` 被其他 agent 修改；最终提交前应重建 `qagent.exe`/`paper-driver`/`agent-driver` 并重跑 paper/agent/app 全量测试与 CI。

## 5. 建议与新增 case

1. **是否默认**：**本地 list/status/step/export + agent paper 模式 + `paper run` 可作为 app 默认**（正常路径证据充分：332/332、49 tests、agent 12/12 场景与 12/12 state 字节、app paper_commands 2/2、F1–F7/overflow 复验）；**`paper create` 真实数据源、真实模型/联网 `paper run` 暂不切默认**，保留 Python 回退直到 qagent-data live 结论与真实 agent 验收。
2. 修 N2（便宜）：`total_fees`/`total_notional` 加 `ensure_finite`，补 overflow 单测/case。
3. N1：决定孤立 surrogate 语义（保留 vs U+FFFD known-diff）；补非法 JSON 位置分支；把 U+2028 行协议写进测试说明（或 driver 按 `\n` 切行）。
4. F6 可保持严格，但把 `state_structural_strict_contract` 固化；F5 traceback 帧保持 known-diff 记录。
5. 将 `agent_state_compare`（12 examples）纳入 CI/测试脚本（目前依赖外部 probe + `keep_home` 测试开关）；把 `paper run` 的 1/2 步 fixture 与失败/partial 路径继续扩充到 app cases。

建议 case：`paper_json_lone_surrogate_state`、`paper_json_invalid_error_positions`、`paper_summary_u2028_line_protocol`、`paper_overflow_fees_notional_hidden`、`agent_paper_state_bytes`（12 例）、`paper_state_structural_strict_contract`。

## 6. 复现入口（仓库外探针）

```powershell
$repo = 'E:\Users\Desktop\qa\量化agent-旧仓归档-20261208-005022'
$probe = 'E:\Users\Desktop\qa\paper-review-probe'
$env:PYTHONPATH = "$repo\src"
Set-Location $repo

# 基线
& 'F:\环境\rust\cargo\bin\cargo.exe' test --offline --manifest-path "$repo\rust\qagent-paper\Cargo.toml"
& "$repo\.venv\Scripts\python.exe" "$repo\rust\qagent-paper\tests\differential.py"
& 'F:\环境\rust\cargo\bin\cargo.exe' test --offline --manifest-path "$repo\rust\app\Cargo.toml" --test paper_commands

# F1-F5/overflow
& "$repo\.venv\Scripts\python.exe" "$probe\fuzz_decimal_extreme.py"
& "$repo\.venv\Scripts\python.exe" "$probe\fuzz_decimal.py"
& "$repo\.venv\Scripts\python.exe" "$probe\compare_fixture.py" "$probe\fixtures_runner2.json"
& "$repo\.venv\Scripts\python.exe" "$probe\round2_probe.py"
& "$repo\.venv\Scripts\python.exe" "$probe\agent_paper_probe.py"
& "$repo\.venv\Scripts\python.exe" "$probe\agent_state_compare.py"   # cwd=repo；12/12 state bytes
& "$repo\.venv\Scripts\python.exe" "$probe\fuzz_json.py"

# 手工状态探针（本轮新增，见命令片段/探针目录）：
#   trajectory NaN、account Infinity、account/initial +/-1e999999 overflow、account.fees overflow、\ud800 summary
```

说明：探针二进制复用 `rust/qagent-paper/target` 作为 target-dir，故该 target 下出现 `paper-probe.exe` 等构建产物（非源码改动）；`round2_probe.py` 等在 `tmp_round2/` 建临时 home；复审期间未改动仓库 tests/录制（`agent_paper_probe.py` 导入 agent differential 时设 `PYTHONDONTWRITEBYTECODE=1`；`agent_state_compare.py` 的 `keep_home` 为 agent 侧测试开关，本报告未改其源码）。

## 7. 给 lead 的最小行动清单

1. 接受 F1–F7/overflow 复验结果；确认 `paper run` app 默认（本地/真实 store + 注入模型边界），保留 `paper create` 真实数据源与真实模型路径的 Python 回退/未验证声明。
2. 修 N2（两行 `ensure_finite`）；补 N1 的 surrogate/error-position/U+2028 case 与 known-diff 决策。
3. 把 `agent_state_compare` 12 例与 `paper run` app cases 纳入常规 CI；重建全部二进制后重跑 paper/agent/app 全量。
4. 更新 MAP/PORT-NOTES：记录 N1/N2、F6 保留、F5 traceback 帧 known-diff、未覆盖的真实网络/模型/Unix 锁范围。
