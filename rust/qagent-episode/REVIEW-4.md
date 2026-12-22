# `qagent-episode` 第四次独立复审（REVIEW-4）— 重点：`qagent-integration` / bridge / app 接线

复审对象：commit `4decf7a` 的 `rust/qagent-episode`、`rust/qagent-integration`、`rust/app`（episode create/run）与 `rust/app-cases` 的 episode case；对照原 Python `episode*.py`/`trajectory.py`/`agent.py`/`cli.py`。工作树仅有 `rust/qagent-agent/src/expert.rs` 未提交改动（非本轮对象），其余被测单元均在 HEAD。
复审日期：2026-12-22。只写了本文件；未改源码/tests/录制/MAP/原 Python，未 commit/push，未联网/未调真实模型。临时探针/脚本在 `%TEMP%`。
说明：81 case 的外部 replay harness（`scripts/record_original.py` + rust-anything app replay）本轮**未由我独立重跑**；我独立运行的是 `cargo test`（episode/integration/app episode_commands）、`tests/differential.py` 与自写探针，并逐文件核对新增 app case 的 args/toml/stdout/exit/effects。

## 结论

**REVIEW-3 的 N1–N4、N6、G9 残余、py_eq 大整数、50MB 写前拒绝、WinError 32/33/267 与 C0/C1 repr 均已修复并有实证；bridge/happy+负向 e2e 与 app 接线（含 `--stream`、review 成功/未提交、零步、continue-after-partial、create 负向）都有 Python 录制/期望对照。**
**建议：episode 可设为 CLI 默认 Rust 路径**（`create/run/status/export/assess`，fixture/离线 replay 下）；但“生产等价”仍不应宣称——真实 `DataClient`/owned OpenAI client/SSE、release 安装态资源布局、81-case harness 可重复运行、畸形状态/锁边界仍属未验证或已知残余（见 R1–R9）。保留 Python 回退仅用于 argparse 未认领形态。

## 本次独立验证基线

- `qagent-episode` `cargo test --offline`：**14 passed, 0 failed, 1 ignored**（lib 6 + `episode_test` 7 + golden 1）；golden 7.69 s。
- `tests/differential.py`：**59 场景 / 502 ops，502/502 一致，0 mismatch，341 断言**；golden 502 行，stale 0，matches True。
- `qagent-integration` `cargo test --offline`：**3 passed**（2.84 s）：happy、复盘未提交→partial、零步决策→partial。
- `rust/app` `cargo test --offline --test episode_commands`：**1 passed**（15 个 status/export/assess golden case，含 state_files/export_files/DB 行对照）。
- 独立时间戳探针：REVIEW-3 的 **111 + 119 形态表全部 0 分歧**；另新造 51 形态（偏移 `+8:00/+08:0/+008:00/+08:000/+08:0:00/…`、`T100/T10000/T1234567/T1`、`:5/:50/:500/:5090`、`+08:00:00:50(.5)`、`z` 分隔、无分隔、多空白、`Z+08:00`、`10:00:00.5 +08:00/ Z`、`10:00:00z +08:00`）**0 分歧**（`_timestamp`/`_when` 的接受/拒绝与微秒值均一致；仅错误串前缀格式差异）。

## REVIEW-3 剩余项核验

- **N1（bridge failures 共享）**：`qagent-agent/src/loop_.rs:121-127,2107` 将 `EpisodeBridge::render_run` 的 `failures` 改为 `&mut Vec<String>` 并在 render 后按共享列表降级 status；`qagent-integration/src/lib.rs:125-139` 直接透传同一 `&mut`（不再 `to_vec()`）。e2e 3 tests 实证：复盘仅回文本 → agent 复盘 run `partial`、报告含"未保存完整的结果与反事实复盘。"、runner `errors=["结果与反事实复盘尚未完整保存。"]`、batch `partial`、`runs[6]=(review,partial)`、review 未保存、assessment `review_recorded=false`、`sample_kind=closed_trade_episode`、gaps 含复盘缺失；零步决策 → batch `partial`、`generated_steps=0`、`errors=["本轮未执行新决策，保留调查和失败，停止自动推进。"]`、`runs=[(decision,partial)]`、state cursor=0。app case `episode-run-review-text-only`（exit 1，`status=partial`、`runs[0].status=partial`、errors 同文）与 `episode-run-zero-decision-text-only`（exit 1，`partial`）进一步确认 CLI 输出/退出码与 Python 录制一致。**修彻底。**
- **N2/N3/N4（时间戳）**：`time.rs` 偏移冒号段长度/4 段 `:FF`/小数互斥、分数秒后空格/Z、小写 `z`+空格、小写 `z` 分隔符、basic-week 无分隔、`HH` 后尾随数字、时间第 4 段 `:FF` 均与 Python 一致（281 形态 0 分歧；含 REVIEW-3 N4 全部样例）。**已修（见 R8 残余范围）。**
- **G9 畸形形状**：`runtime::review_projection` 增加非对象 `trajectory`/`row`/`decision`、非 list 标量 `steps`/`evidence`/`counterfactuals`、非对象 `metrics`、畸形 refs、缺 `step_id`/`as_of`/`episode_id` 等 `AttributeError`/`TypeError`/`KeyError` 原文；差分 `projection_malformed_shapes` 15 形态，502/502 通过。**已修。**
- **N5（app 接线 + 录制 seam）**：已提交 `ac25a63` 及后续：app `units/episode.rs` 现含 `create`/`run`（`run_create`/`AppRunnerBackend`/`run_episode_cli`），文件头注释已更新；fixture 增加 `episode_ids`/`episode_sources`，`record_original.py` 对称 patch `episode.uuid`/`datetime`/`_source_snapshot`/`client_from_env`/store uuid；Rust 侧 `create_episode_with_id` + `set_uuid_sequence`/`clear_uuid_sequence`（fixture 下 step id 与录制对齐，evidence 中 `step_id == episode_id` 可见）；app-cases 新增 `episode-create-fixture`、`episode-create-invalid-cash`、`episode-run-{fixture,stream-fixture,review-success,review-text-only,zero-decision-text-only,continue-after-partial}`（含 stdout/stderr/exit/effects）；`.effects` 含 episode state 与 run 行逻辑内容（`app_db_dump` 逻辑表行；SQLite 二进制因 `QAGENT_HOME=../qhome` 在 cwd 外不比较）。**N5 可视为已处理**（剩余见 R1/R2/R3）。
- **N6（golden CRLF）**：`tests/golden.rs:70` 读入后 `\r\n→\n`；干净树/工作树 golden 均通过。**已修。**
- **py_eq 大整数**：`json_ext.rs:218-228` int↔float 改为有限整数 float 的精确十进制展开比较；单测覆盖 `2**53+1`、`1e20`、`99999999999999999999`、`1.5`、`-0.0`，`py_eq` 另用于 review/audit 不可变比较；代码核对正确（`{b:.0}` 对 f64 整数为精确整数展开）。**已修**（极端 f64 未 fuzz，见 R6）。
- **50MB 写前拒绝**：`persist.rs` 单测 `oversized_state_is_refused_before_write`（`MAX_STATE_BYTES+1` 被拒且原文件字节不变）；`persist_state` 先 `dumps_default`+长度检查再 `atomic_replace`。**已加**（读路径/超大文件加载见 R4）。
- **WinError/repr**：`python_errno_error` 增 Windows 32/33→13、267→2；`py_repr` 转义 `0x7f` 与 C1 0x80–0x9f。代码核对；未触发这些系统错误实测（见 R7）。
- **N9**：`RunnerBackend` 文档已写明回调取还契约（`runner.rs:89-97`）；integration/app 均正确归还。**已记录。**
- **N10**：debug 打包布局（exe 旁 `resources/qagent/knowledge`）上一轮实测命中；release 未构建（R3）。

## 新发现 / 残余（可复现或明确边界）

### R1 [P2，fixture seam] `FIXED_UUIDS` 是进程级全局可变状态
- 位置：`qagent-episode/src/episode.rs:41-74`（`static FIXED_UUIDS: Mutex<Option<VecDeque<String>>>`；序列耗尽回退随机 `uuid4`）。app `units/episode.rs:609-624` 在 `run_episode` 前 `set_uuid_sequence(fixed_ids)`、返回后 `clear_uuid_sequence()`。
- 影响：仅 fixture 模式；生产不设置。若将来 app 同进程并发运行多个 episode（或并行测试），step id 会被其他任务消费/串号；`run_episode` panic/提前 abort 时 `clear` 不执行会残留到后续 run。`create_episode_with_id` 的显式 id 不经序列，但 `decide` 的 step id 经序列；fixture `episode_ids` 长度不足时悄悄回退随机（录制将失败，非静默错值）。建议：把序列改为随 `RunOptions`/`CreateOptions` 显式传入（或 thread-local + RAII guard 保证清理），并在 PORT-NOTES/app fixture 文档注明“仅 fixture、单线程、不可用于生产”。

### R2 [P2，验证覆盖] 81-case replay 不在 `cargo test` 中可直接复跑
- `cargo test` 的 app golden（`tests/episode_commands.rs`）只覆盖 15 个 status/export/assess case；新增的 2 个 create + 6 个 run app-cases（含 `--stream`、review 成功/未提交、零步、continue-after-partial）由外部 `rust/app-cases` + rust-anything/`record_original.py` replay 驱动（HANDOFF 称 81/81、fallback 0.0%）。我验证了这些 case 文件/期望 stdout/exit/effects（如 review-text-only exit 1 partial、continue exit 1、stream exit 0），并独立跑了 15 golden + 3 e2e + 502 diff；但**未独立重跑 81 harness**，且这些 case 不随 `cargo test` 回归，存在漂移风险。另外录制的正确性依赖 `record_original.py` 的 5 处 patch（episode uuid/step id、datetime、`_source_snapshot`、`client_from_env`、store uuid）：这只能证明“确定性 fixture seam 下 Rust 与 Python 录制等价”，不能证明生产随机 uuid/SystemClock/默认资料包/真实 client 路径等价；应在 PORT-NOTES/app-cases README 明确此边界，并把 81 replay 收进一条可重复命令（最好纳入 CI/验收脚本）。

### R3 [P2，生产路径未验证] 真实数据/模型/安装态
- app fixture 使用真实 SQLite `Store` 的 hooks 版本 + 真实 `qagent-data` 的 scripted source/transport + `ScriptedModelClient`；**未验证**：真实 AKShare/Tencent 网络（`DataClientProvider` 生产）、真实 OpenAI/owned client（`RunOptions.client=None` + `client_from_env`/SSE 流）、`episode create` 真实日历/行情错误映射、release 构建的资源查找（`cfg(debug_assertions)` 之外无源码/cwd 回退）与安装包 `resources/qagent/knowledge/{episode_pilot_sources.json,expert_protocol.json}` 布局、`load_default_protocol` 缺资源在 release 下的实际 `FileNotFoundError` 路径（Python 报模块路径，Rust 报 exe 旁路径）。这些只在离线 debug/fixture 下通过；建议列 LIFT/发布 blocker，做一次显式 opt-in online 冒烟（不进 CI）+ release 安装目录手测。

### R4 [P3，状态/锁边界] 与前轮相同的已知残余
- `_load` 只测了写前 50MB；读取超大文件路径（metadata 检查）与磁盘满/截断未注入；`os.replace` 状态文件失败注入未测（`_save` 仍 `qagent_paper::atomic_replace`）；malformed-but-rehashed 状态的 panic 面（`execution_dates[0]` 空列表、`index-1`/`index-61` 下溢、`_load` 未校验 `execution_dates ⊆ snapshot.dates`）未改；跨进程 5 s 锁/`observe`-under-lock 代码本轮未改（沿用 REVIEW-2 实测），本轮未重跑；3+ 并发与 Unix `flock` 未测。

### R5 [P3，畸形形状] G9 覆盖外的残余
- `review_projection` 已覆盖 15 类非对象/非 list 形状；未穷举如 `trajectory` 缺失/非对象组合、`steps` 内元素为标量时的 `_contains`/`_metric_values` 路径（Python `row.get` vs Rust）、`counterfactuals` 行内字段畸形、以及 `program_result` 为 dict 但 `counterfactuals` 为标量/对象时的 Python 迭代差异。均为公共 API/crafted 输入；持久化路径由 `_review` 保证形状。建议在 PORT-NOTES typed boundary 列明“仅覆盖 15 类；其余按 Python 异常原文另行记录”。

### R6 [P3，py_eq/数值边界]
- `py_eq` 大整数修复逻辑核对通过；未 fuzz `f64::MAX`（约 1.8e308 精确整数展开）、subnormal 非整数、`Int` 超出内存的位数等极端；`Json::Float` 与 `Int` 的 `{b:.0}` 在极大值下依赖 Rust 精确格式化（正确性高但未调用验证）。`Decimal` 极端指数/`-0` 等沿用前轮未穷举结论。

### R7 [P3，WinError/repr 残余]
- `python_errno_error` 仅映射 32/33/267 等新增码；其它 WinError（如 123 无效名、206 文件名过长、112 磁盘满、122 缓冲区过小）仍会 `[Errno <winerror>] <本地化文本>` 而 Python 走 `_winerror_to_errno` 归一；`py_repr` 只转义 C0/C1/0x7f，非 C1 非打印 Unicode（如 U+00AD、U+2028/U+2029 等，Python `repr` 会转义）仍不同；只影响含这类字符的路径/字符串的 OSError 文案。未在系统错误上实测新增映射（代码核对）。

### R8 [P3，时间戳] 281 形态 0 分歧；仍未穷举
- 覆盖 111+119+51 形态（含 REVIEW-3 N4 全部、偏移长度、`:FF`、无分隔、`z` 分隔、溢出字段等）0 分歧；但 CPython `fromisoformat` 的未穷举宽松组合仍在（如更怪的 ordinal/混合 basic-extended/尾随垃圾/夏令时相关 offset 归一），`_timestamp` >80 / `_when` 无上限已对齐。建议把 281 形态表作为可复用 fixture 或抽样加入 `timestamp_grammar_edges`，避免回归。

### R9 [P3，e2e 范围] 真实度已够，错误面仍偏窄
- `qagent-integration` 3 tests 确实经真实 `qagent_agent::run_research`+`EpisodeBridge`+`RunnerBackend`（`ScriptedModelClient` 为真实 `ModelClient` 实现；`tool_start/tool_end/tool` 事件与 `episode_decision` 均到达；`failures` 共享生效）。但 e2e 只覆盖：完整生命周期、复盘未提交、零步决策；**未覆盖** agent 侧工具参数非法/未知工具/伪造引用/early outcome/stale/并发/`include_review=false`/`episode_outcome` 超 110k/`client_is_openai` 真值分支/真实 SSE；它与 app 适配器（真实 Store + fixture seam + `set_uuid_sequence`）仍是两套实现，e2e 用 `MemoryStore`+`agent-run-N`；app 路径另有 app-cases 覆盖。建议把 integration e2e 扩展 2–3 个错误面（伪造引用、early outcome、defer review）并在 app `episode_commands` 里至少并入 1 个 run/create golden，避免只依赖外部 81 harness。

## 可信范围（本次验证过的）

- 干净/当前 HEAD 上独立执行：episode 14 tests；differential 502/502；integration 3 tests；app episode golden 15 cases；281 形态时间戳对照；代码核对 N1 trait/调用/透传、N6、py_eq、50MB 单测、WinError/repr、app create/run 接线与 fixture/录制 seam、8 个 create/run app case 的 toml/stdout/exit/effects（`review-text-only`、`zero-decision`、`continue-after-partial`、`stream`、`review-success`、`fixture`、`create-fixture`、`create-invalid-cash`）。
- 未独立重跑：81-case 外部 replay harness；全 1.1M casefold（代码未改，沿用 REVIEW-3 0 差异）；跨进程锁（代码未改，沿用 REVIEW-2）；完整原 Python 套件；真实网络/真实模型/安装态 release。

## 是否建议 episode 设为默认

**建议：可以设为 CLI 默认 Rust 路径**，理由是：N1–N6/G9/50MB/py_eq/WinError 均已修且有差分/e2e/app 期望证据；status/export/assess/create/run 全部已接 Rust 且 fixture 下无回退；`--stream`、review 成功/未提交、零步、continue-after-partial、create 负向都有 Python 录制对照；真实 `Store` 逻辑行与 episode state 也进入 `.effects` 对照。
**默认前/同时应完成的收口（不阻塞“fixture/离线默认”，但阻塞“生产等价”宣称）**：
1. 把 81-case replay + app `episode_commands`（并入至少 1 个 run/create golden）收进可重复命令/CI（R2）；在 PORT-NOTES 写明录制 patch seam 与“只验证确定性 fixture 等价”的边界。
2. 做一次显式 opt-in online/release 冒烟：真实 DataClient + owned OpenAI client/SSE + 安装包资源布局（R3）；未通过前不要把 `episode create/run` 标为“生产已验证”。
3. 将 R1（全局 uuid seam）、R4（畸形状态 panic 面/锁边界）、R5–R8 的已知残余写入 `LIFT-BLOCKERS`/PORT-NOTES 已知限制；保留 Python 回退仅限 argparse 未认领形态。
4. agent+episode e2e 增 2–3 个错误面（R9）；app 适配器与 integration 适配器合并或共用一套（避免 `MemoryStore/agent-run-N` 与 `AppRunnerBackend` 两套行为漂移）。

## 留档（临时，`%TEMP%`，非仓库文件）

- 探针 `%TEMP%\ep-probe`（path 指向当前 `rust/qagent-episode`）：`probe_time2.py`（111）、`probe_time3.py`（119）、`probe_time4.py`（51，N2/N3/N4 边角）；`probe_bridge.py`/`probe_qsplit.py`/`probe_remaining.py` 等前轮脚本可复用；`probe_time4.py` 的 Python/Rust 错误串前缀差异为脚本显示问题，接受/拒绝与微秒值 0 分歧。
- 本轮未新增 Rust 探针 crate 修改以外的仓库文件；`REVIEW-4.md` 为唯一新增。
