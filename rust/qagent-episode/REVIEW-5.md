# `qagent-episode` 第五次独立复审（REVIEW-5）— R1/R3/R9 与 app 接线收口

复审对象：HEAD `ca2a20e` 的 `qagent-episode`、`qagent-integration`、`qagent-agent`（`run_research` 线程策略）、`rust/app` 的 episode 接线、`rust/app-cases`（101 例）与打包脚本/文档；对照原 Python `episode*.py`/`trajectory.py`/`agent.py`/`cli.py`。
复审日期：2026-12-23。只写了本文件；工作树复审时干净，未改源码/tests/录制/MAP/原 Python，未 commit/push，未联网，未调真实模型。临时探针在 `%TEMP%`。

## 验证数字（本轮独立执行）

- `qagent-episode` `cargo test --offline`：**15 passed, 0 failed, 1 ignored**（lib 7、`episode_test` 7、golden 1；golden 7.62 s）。
- `tests/differential.py`：**502/502 一致，0 mismatch，341 断言**；golden 502 行 stale 0 matches True。
- `qagent-integration` `cargo test --offline`：**7 passed**（3.87 s）：happy、复盘未提交、零步决策、forged ref、early outcome、重复 decide、真实 SQLite Store。
- `rust/app --test episode_commands`：**1 passed**（15 个 status/export/assess golden case，2.64 s）。
- 未独立重跑：`scripts/replay-app-cases.ps1` 的 101-case 全量 replay（`rust/app-cases/replay-report.md` 记录 **Passed 101/101, fallback 0.0%**）；`scripts/package-rust.ps1` 的 release 打包验证（`rust/PACKAGING.md` 记录 **VERIFY 31 PASS/0 FAIL**）；全 1.1M casefold、跨进程锁（代码本轮未变，沿用前轮）。

## R1（thread-local + RAII/clear-on-exit）核验

- `qagent-episode/src/episode.rs:41-104`：`FIXED_UUIDS` 改为 `thread_local! RefCell<Option<VecDeque<String>>>`；新增 `UuidSequenceGuard`、`scoped_uuid_sequence`、`clear_uuid_sequence_on_exit`；`next_uuid_hex` 用于 `decide` step id（`1718`）与默认 `create` id（`2506`），序列耗尽回退随机 32-hex。`runner.rs:166-170` 在 `run_episode` 入口安装 clear-on-exit guard（返回/错误/panic 展开均清当前线程序列）；`episode_test` 单测验证子线程隔离、RAII drop、`catch_unwind` panic 后不残留。**已修**（对当前调用路径）。
- **R1-1 [P2，残余] 有 tokio runtime 时 fixture UUID 不可见**：`qagent-agent/src/loop_.rs:669-696`：无 runtime 时在**调用线程** `block_on`（thread-local 可见，app CLI 与 integration 的同步 `#[test]` 均走此分支，实测通过）；**已有 runtime** 时 `std::thread::scope` 新建 OS 线程再 `block_on`——Rust thread-local 不跨线程继承，调用线程的 `FIXED_UUIDS` 在新线程为 `None`，`episode_decide` 将静默用随机 step id（录制/回放失配）。当前 `#[tokio::test]`/async/Tauri 运行时调用尚未出现在 app/integration，故未触发；但“scoped 线程保 fixture UUID 可见”的说法不成立。建议：进入 scoped 线程前捕获当前线程序列并在子线程 `scoped_uuid_sequence` 重装（或把序列显式放进 `RunOptions`），加一个 `#[tokio::test]` 可见性用例；同时把 `next_uuid_hex` 文档改为“仅同步/无 runtime 路径保证”。
- 其他：`run_episode` 的 guard 是无嵌套栈的“清当前线程”；若外层用 `scoped_uuid_sequence` 包住 `run_episode`，返回后外层序列也被清（仅 fixture 语义，未在 app 使用，建议文档注明）。app `run_episode_cli` 仍用 legacy `set_uuid_sequence`/`clear_uuid_sequence`（`units/episode.rs:638-645`），在 run 返回后 guard 已清，显式 clear 冗余但无害。

## R3（真实 SQLite + 打包/安装态）核验

- `qagent-integration/tests/e2e.rs:917-1022` `real_sqlite_store_drives_full_lifecycle_with_scripted_model`：真实 `store::Store` + 真实 `qagent_agent::run_research` + `EpisodeBridge` + `ScriptedModelClient`，6 日决策 + 复盘；断言 7 次 run `completed`、`store.list_runs()` 7 行且 `status=completed`/`kind=research`/id 与 agent run_id 一致、轨迹 6 步 + review、assessment `closed_trade_episode`/`research_chain_complete=true`/`countable=false`。**真实 SQLite 逻辑行与 episode 状态/轨迹/复盘/评估已覆盖**；e2e 7 tests 全通过。
- 打包/安装态：`scripts/package-rust.ps1` 已把 `episode_pilot_sources.json`/`expert_protocol.json` 放入 `resources/qagent/knowledge/`；`PACKAGING.md:64-84` 记录 release 安装态（仓库外临时安装目录 + 另一空 cwd）`VERIFY.txt` **31 PASS**：含 `episode run` 从包内协议加载成功（status=completed/errors=[]）、删除 `expert_protocol.json` 后 exit 1（含 `expert_protocol` 文本、无源码回退/无 fallback）；`package_layout_test.rs` 覆盖 agent 侧 exe-side 资源（expert/framework/cases）。**`load_default_protocol` 安装态已由 package 脚本验证**（artifact，本轮未重跑 release 构建）。
- **R3-1 [P2，残余] 安装态 `episode create` 的 DefaultArchive / `load_default_sources` 未实跑**：`episode_pilot_sources.json` 在打包中仅做“存在/合法 JSON/1 条档案”检查（`PACKAGING.md:84`）；安装态验证的 `episode run` 使用预置 seed（sources 已在快照中），不经过 `SourcesInput::DefaultArchive`/`resource_path("episode_pilot_sources.json")` 的 release 查找；app-cases 的 `episode-create-fixture` 走 fixture `episode_sources`，也绕过默认档案。建议在 packaged VERIFY 加一条 `episode create`（fixture 数据 + 不传 `--source-packet`，或用 `QAGENT_APP_FIXTURE` 但无 `episode_sources`）验证 release 默认资料包读取与 archive 不可用错误路径。
- **R3-2 [P2，残余] 真实网络/模型仍离线未测**：真实 AKShare/Tencent `DataClientProvider` 取数/日历错误、真实 owned OpenAI client（`client=None` → `client_from_env`）与 SSE 流（`--stream` 仅用 `ScriptedModelClient`/fixture）、生产 SQLite 二进制与真实 `QAGENT_HOME` 仍未验证；app-cases 覆盖的是真实 SQLite 逻辑行（`app_db_dump`）与 fixture data/model seam，不能宣称生产网络/模型等价。

## R9（错误面 e2e）与 Python 对齐

- 新增 3 个 e2e（`e2e.rs:779-914`）：
  1. `forged_reference...`：`evidence_ids=["future"]` → 工具失败 `evidence_ids: duplicated or unobserved reference`、无 step、agent/report `partial`、报告含“未形成已执行决策”+`## 运行缺口`、batch `partial`/`generated_steps=0`/`episode_status=active`/`errors=["本轮未执行新决策，保留调查和失败，停止自动推进。"]`、cursor=0。符合 Python `episode_runtime.validate_decision` 抛 ValueError → agent 失败包装 → 无 decide 行 → render gap → status partial 的路径。
  2. `early_outcome...`：决策轮先调 `episode_outcome` → agent 白名单外失败 `工具不在本轮白名单中`（Python 同：决策阶段 available_tools 已过滤）；随后正常 decide；step 1 个、5 tools（首 failed 其余 success）、动作 buy；batch `partial`/`generated_steps=1`/`errors=["决策已执行并保存，但运行含缺口；已推进日不会重做。"]`、cursor=1。与 Python 一致。
  3. `duplicate_decision...`：单 run 两次 decide 均 success 且 `result` 相同、1 个 step、5 tools、agent `completed`、`usage.tool_calls=5`、cursor=1；与 Python `episode_decide` 已推进后返回 `steps[0]` 副本一致。
- **R9-1 [P3] 错误面覆盖仍在 integration 适配器（MemoryStore）而非 app 适配器**：app-cases 覆盖了 review 未提交/零步/continue-after-partial/create 负向，但 forged-ref/early-outcome/duplicate-decide 仅 e2e（integration `AgentRunnerBackend` + `MemoryStore`）；app `AppRunnerBackend` 另用真实 Store、`on_progress`、`client_is_openai`，未直接跑这 3 个负向。建议 app-cases 再加 1–2 个（forged-ref、early-outcome），或让 integration/app 共用同一 adapter，避免行为漂移。

## app 接线 / 101 cases 核验

- `rust/app-cases` 现有 **101** 个 `.toml`（独立清点），其中 episode 18 个：status 3、export 3、assess 4、**create 2**（fixture、invalid-cash）、**run 6**（fixture、stream-fixture、review-success、review-text-only、zero-decision-text-only、continue-after-partial）；`replay-report.md` 记录 **Passed 101/101、fallback 0.0%、every case matches**（artifact，本轮未重跑整个 replay 脚本）。逐文件核对：`episode-run-review-text-only` exit 1/`partial`/`runs[0].status=partial`/`errors=["结果与反事实复盘尚未完整保存。"]`，`zero-decision` exit 1/`partial`，`continue-after-partial` exit 1，`review-success` exit 0/`completed`，`stream-fixture` args 含 `--stream`/exit 0；`.effects` 含 pinned `step_id`（等于 episode id）与 run 行/state/report 逻辑内容。
- 录制 seam：`record_original.py:168-210` patch `episode.uuid`（episode id + step ids）、`datetime`、`_source_snapshot`、`client_from_env`、store uuid；Rust 对称使用 `create_episode_with_id`/`set_uuid_sequence`/fixture `episode_sources`/`ScriptedModelClient`/`client_is_openai`。**R2 残余仍在**：`scripts/replay-app-cases.ps1` 已提供可重复入口（改进），但 `cargo test` 的 app golden 仍只有 15 个 status/export/assess（`episode_commands.rs`），create/run 8 例只在外部 replay；且录制 patch 只证明 deterministic fixture seam 等价，不代表生产随机 uuid/时钟/资料包/真实 client 等价。建议把 `replay-app-cases.ps1` 纳入固定验收/CI 命令，并把至少 1 个 create/run case 并入 `episode_commands`。

## 新差异/残余（R4–R8 未改，另列本轮观察）

- **R1-1**（上）：有 runtime 的 scoped 线程不继承 thread-local fixture 序列。
- **R3-1/R3-2/R9-1/R2**（上）：安装态 create 默认档案未实跑、真实网络/owned client/SSE 未测、app 侧错误面不对称、101 replay 不入 cargo test。
- **R4 状态/锁**：`_load` 超大文件读路径、磁盘满/截断、`os.replace` 状态失败注入未测；malformed-but-rehashed 状态 panic 面（`execution_dates[0]`/`index-1`/`index-61`、`_load` 未校验 `execution_dates ⊆ snapshot.dates`）未改；跨进程 5 s 锁代码本轮未改（沿用前轮 5.00/5.03 s 实测）。
- **R5 畸形形状**：仍为已覆盖 15 类；`steps` 内标量行的 `_contains`/`_metric_values` 组合等未穷举。
- **R6 数值**：`py_eq` 大整数修复后未 fuzz `f64::MAX`/subnormal；`Decimal` 极端指数沿用未穷举。
- **R7 OSError/repr**：未知 WinError（123/206/112/122…）与 C0-C1 之外的非打印 Unicode repr 仍残余。
- **R8 时间戳**：本轮未改 `time.rs`；REVIEW-4 的 281 形态 0 分歧结论沿用（未重跑），CPython 余下宽松组合未穷举。
- **R10 线程策略副作用（观察）**：`run_research` 无 runtime 时改在调用线程 `block_on`（而非 scoped 线程）：app/CLI/同步测试正常且 golden/差分通过；副作用是调用线程的 thread-local/执行器上下文被占用，若有调用方在“已有线程本地状态但无 tokio runtime”的线程里期望隔离，行为会变；有 runtime 时仍走 scoped 线程。建议在 `qagent-agent` PORT-NOTES 记录该线程亲和性契约（fixture seam 依赖它）。
- **真实 SQLite/导出**：e2e #7 覆盖真实 SQLite 逻辑行（`list_runs`）与 episode 轨迹/复盘/评估；`episode_exports` 落盘由周知 app export case 与 e2e #1 覆盖；SQLite 二进制不逐字节比较（`qhome` 在 cwd 外，仅逻辑 dump），导出文件字节未与 Python 逐字节对拍（app export case 为期望文件/effects；本轮未重跑）。

## 结论 / 是否建议 episode 默认

**建议：可以把 episode（`create/run/status/export/assess`）设为 CLI 默认 Rust 路径。** 依据：本轮实测 episode 15 tests、差分 502/502、integration 7 tests（含真实 SQLite、R9 三个错误面）、app episode golden 15 cases 全绿；app-cases 101 例与 replay-report 101/101/0.0% fallback、PACKAGING 31 PASS（含 episode run 安装态协议与缺协议负例）作为记录证据；R1 的 thread-local/RAII/clear-on-exit 在 app 同步 CLI 与 integration 同步测试路径上有效；N1–N6/G9/50MB 等前轮问题有回归证据。
**但不要把“生产等价”写成已完成**。默认/发布前收口（按优先级）：
1. 修 **R1-1**（runtime 分支捕获并重装 uuid 序列，或显式传参）+ `#[tokio::test]` 可见性用例；文档写明线程亲和性（R10）。
2. packaged VERIFY 增加安装态 `episode create` DefaultArchive 路径（R3-1）；保留真实网络/owned client/SSE 为显式 opt-in 冒烟并如实标注未验证（R3-2）。
3. app-cases 补 forged-ref/early-outcome（或统一 adapter，R9-1）；把 `scripts/replay-app-cases.ps1` 纳入固定验收/CI，至少 1 个 create/run golden 进 `episode_commands`（R2）；录制 seam 的 fixture 语义写入 PORT-NOTES。
4. R4–R8 已知残余写入 `LIFT-BLOCKERS`；维持 Python 回退仅 argparse 未认领形态。

## 留档

- 本轮为只读复审 + 既有测试/差分执行；未新增仓库文件（除本报告）。`%TEMP%\ep-probe` 等前轮探针仍可用于时间戳/畸形状态复核；`scripts/replay-app-cases.ps1`、`scripts/package-rust.ps1` 为可重复验证入口（本轮未跑全量）。
