# qagent Rust 重构：基础运行时 crate 调研

调研日期：2026-12-19。版本号取自当日 docs.rs / crates.io 页面；锁定依赖时仍以 `Cargo.lock` 与实际构建为准。
源码依据：`feat/rust-port` 分支的 Python 实现与测试；未修改源码、未提交。未核实项在文中明确标为“未验证”。

## 1. 结论速览

| 领域 | 推荐 | 版本（调研日） | 关键特性 / 说明 | 落层 |
| --- | --- | --- | --- | --- |
| SQLite | `rusqlite` | 0.44.0 | `bundled`；MSRV 1.89、edition 2024 | 核心存储 |
| JSON | `serde` + `serde_json` | 1.0.230 / 1.0.157 | 默认 `Map` 键有序；`preserve_order` 可选 | 核心 |
| 金额/份额 | `rust_decimal` | 1.43.0 | `RoundingStrategy::{ToZero, ToPositiveInfinity, MidpointNearestEven}` | 核心 |
| 日期时间/时区 | `jiff` | 1.1.1 | 自带 tzdb（Windows 内嵌）；`serde` 特性 | 核心 |
| CLI | `clap` | 4.6.10 | `derive`；业务参数在应用层解析以保留退出码/错误文本 | CLI |
| 异步/HTTP/取消 | `tokio`、`reqwest`、`tokio-util` | 1.54.2 / 0.13.5 / 0.7.20 | reqwest 默认 rustls；`json` | 仅 CLI/传输层 |
| 文件锁 | `fs4` | 1.1.1 | `sync` 特性；fs2 的维护分支 | 核心存储 |
| 原子写 | `tempfile` | 3.27.0 | 临时文件 + fsync + 替换 | 核心存储/导出 |
| 错误 | `thiserror`（核心）；`anyhow`（CLI） | 2.0.21 / 1.0.105 | 核心给类型化错误，CLI 收集上下文 | 分层 |
| ID | `uuid` | 1.29.3 | `v4`；`.simple()` 得 32 位小写 hex | 核心 |
| SHA-256 | `sha2`（RustCrypto） | **版本未核实** | 快照/`plan_id`/审计哈希 | 核心 |
| 密钥 | 默认**不引入** `keyring` | `keyring` 4.2.0（仅备选） | 4.x 已拆分为 `keyring-core` + 各平台 store crate | 仅 CLI，且需明确产品决定 |

**日期库变更（本次抓取的一手页面）**：docs.rs 的 chrono 0.4.46 页面顶部标注 Chrono 已弃用、不再维护，chrono-tz 也不再接收时区库更新，建议迁移到 `jiff` 或 `time`，并引用 RUSTSEC-2026-0543（<https://docs.rs/crate/chrono/latest>）。因此新代码首选 `jiff` 1.1.1；`chrono` 只在团队明确接受该风险时使用。未展开阅读该 RUSTSEC 公告正文。

## 2. Python 运行时语义基线（已逐文件核实）

### 2.1 SQLite 事务、状态与持久化（`src/qagent/store.py`）

- 连接：`sqlite3.connect(home / "research.db", timeout=15)`（[store.py:31](../../src/qagent/store.py)），即 15 秒 busy timeout；未设置 WAL 或 `journal_mode`，保持默认 rollback journal。每次连接执行 `PRAGMA foreign_keys = ON`（[store.py:33](../../src/qagent/store.py)），SQLite 该 PRAGMA 默认关闭且按连接生效。
- 表：`memories`、`runs`、`events`（`run_id` 外键）、`snapshots`、`experiments`（`run_id`、`snapshot_id` 外键，`holdout_previously_viewed INTEGER`）、`channel_bindings`、`channel_pairings`、`channel_sessions`（[store.py:34-82](../../src/qagent/store.py)）。旧库通过 `PRAGMA table_info` 检测后 `ALTER TABLE memories ADD COLUMN category ... DEFAULT 'general'` 迁移（[store.py:83-85](../../src/qagent/store.py)；测试 [test_store.py:38-50](../../tests/test_store.py)）。
- 事务：写操作放在 `with self.connection:` 中；Python 旧式隔离级别下该上下文在退出时 commit、异常时 rollback；只有 `memory_approve/reject`（[store.py:126-136](../../src/qagent/store.py)）与 `record_experiment`（[store.py:222-232](../../src/qagent/store.py)）显式 `BEGIN IMMEDIATE`，把“读-改-写”串行化。测试用触发器模拟磁盘失败，验证批准失败会回滚（[test_store.py:62-71](../../tests/test_store.py)）。
- 记忆状态机：`approved/pending/rejected`；批准/拒绝幂等（同状态直接返回），但只有 `pending` 可变更，已拒绝不能批准（[test_store.py:52-60](../../tests/test_store.py)）；编辑不改状态；`delete` 对不存在 ID 返回 `deleted:false` 而非报错。
- 运行与事件：`create_run` 写入 `status='running'`；`finish_run` 仅接受 `completed/partial/failed/cancelled`，不存在则 `ValueError("运行不存在")`；`get_run` 按 `id` 升序返回事件、按 `created_at,id` 升序返回实验；`list_runs` 按 `created_at DESC,id`。`result` 和事件 `payload` 以 JSON 文本落库，读取时反序列化。
- 快照：`save_snapshot` 先对 payload 做规范化 JSON，再取 UTF-8 字节 SHA-256 作为 `id`，`INSERT OR IGNORE`（相同内容天然幂等）；`get_snapshot` 读回后**重新计算哈希校验**，不匹配报 `ValueError("快照哈希校验失败")`（[store.py:186-200](../../src/qagent/store.py)；[test_store.py:73-89](../../tests/test_store.py)）。
- 实验重看标记：`record_experiment` 先把 `result` 做一次 JSON 往返，要求 `status` 为 `completed/failed`；`completed` 要求 `date.fromisoformat` 可解析的 `holdout_start/end`、`start<=end` 且 `snapshot_id` 非空；在 `BEGIN IMMEDIATE` 内用**全局**重叠条件 `holdout_start <= end AND holdout_end >= start`（只看 `completed`）计算 `holdout_previously_viewed`，并写入结果与列。失败尝试也保留，但不参与重叠标记；外键保证 `snapshot_id` 必须存在（[test_store.py:91-120](../../tests/test_store.py)）；`result` 中的非有限数会因 `allow_nan=False` 失败（[test_store.py:80-81](../../tests/test_store.py)）。
- 错误分类：领域错误抛 `ValueError`（中文消息）；存储层 `sqlite3.IntegrityError` 直接上抛（[test_store.py:68,118](../../tests/test_store.py)）。CLI/Agent 对非 `ValueError` 只展示异常类名（见 2.6）。

### 2.2 UTF-8 JSON 与导出格式

- **规范化 JSON**：`json.dumps(value, ensure_ascii=False, sort_keys=True, separators=(",", ":"), allow_nan=False)`，UTF-8 编码；用于 SQLite 内 `result/params/events/experiments`、`snapshot` 哈希、`plan_id`（[store.py:17-18](../../src/qagent/store.py)、[planning.py:85-89](../../src/qagent/planning.py)）、paper/episode 状态文件及其摘要（[paper.py:49-55](../../src/qagent/paper.py)、[episode.py:115-119](../../src/qagent/episode.py)）。嵌套对象也按键排序。
- **状态文件**：`QAGENT_HOME/paper/<32hex>.json`、`QAGENT_HOME/episodes/<32hex>.json`；大小上限 50,000,000 字节；写入为“同目录临时文件 → 写入 → `flush` → `fsync` → `os.replace`”，失败清理临时文件（[paper.py:129-148](../../src/qagent/paper.py)；[episode.py:115-119, 267-268](../../src/qagent/episode.py)）。写入前有版本、ID、快照哈希、游标范围、轨迹长度校验；损坏或超限统一报 `Paper session unavailable or invalid` / `Episode unavailable or invalid`，不回显存储内容（避免未来价泄露，[paper.py:144-157](../../src/qagent/paper.py)、[episode.py:98-112](../../src/qagent/episode.py)）。临时文件清理有测试（[test_paper.py:148](../../tests/test_paper.py)、[test_episode.py:186-195](../../tests/test_episode.py)）。
- **人类导出**：memory 导出（`QAGENT_HOME/memory/<run_id>.json|md`）、paper 导出（`paper/exports/<id>.json`）、episode 导出（`episode_exports/`）使用 `json.dumps(..., ensure_ascii=False, indent=2, allow_nan=False) + "\n"`，**不排序**，保持 Python 字典插入序；`memory._atomic_write` 只有 replace、没有 `fsync`（[memory.py:232-242](../../src/qagent/memory.py)），与 paper/episode 的 `_save` 不同。导出是从 SQLite 重新生成的派生物，重启恢复不读取导出文件，手改导出会被重新导出覆盖（[test_memory.py:161-180](../../tests/test_memory.py)）。
- **ID 与路径安全**：run_id/episode/paper ID 均先按正则校验再拼路径；paper/episode 还检查符号链接和 `resolve().parent`；导出目录固定。`memory.export` 的 ID 正则为 `[A-Za-z0-9_-]{1,100}`，paper/episode 为 `[0-9a-f]{32}`（[memory.py:245-250](../../src/qagent/memory.py)、[paper.py:80-87](../../src/qagent/paper.py)、[episode.py:52-58](../../src/qagent/episode.py)）。
- **CLI 输出**：`output(value)` 对非字符串打印 `json.dumps(..., ensure_ascii=False, indent=2)`，对字符串原样打印；报告写入 `QAGENT_HOME/reports/<run_id>.md`（[cli.py:92-110](../../src/qagent/cli.py)）。

### 2.3 Decimal 金额/份额精度

- 入口换算：`Decimal(str(value))`；拒绝 `bool`、非有限、越界值（[planning.py:17-20](../../src/qagent/planning.py)、[paper.py:58-67](../../src/qagent/paper.py)）。
- 计划（`planning.py`）：现金/费用/权益用 `Decimal`；费用 `max(notional*rate, minimum).quantize(Decimal("0.01"), rounding=ROUND_CEILING)`，零名义费用为 0（[planning.py:61-62](../../src/qagent/planning.py)）；买入按 100 份整数倍；卖出可用量不足时按 `// LOT * LOT` 取整，奇零可全卖；先卖后买，卖出所得仅作为**条件资金**，买入预算二分求最大整手数；`cash < 0` 或负持仓抛 `ArithmeticError("计划违反现金或只做多约束")`。输出前把 Decimal 转 `float`（报告用 `:.2f`、`:.3f`、`:.1%`、`:g`、`+d`）。
- paper（`paper.py`）：`FEE=Decimal("0.0005")`、`UNIT=Decimal("0.000000000001")`；`_execute` 先按前收盘权益算目标份额，`quantize(UNIT, ROUND_DOWN)`，再先卖后买；买入量还受 `cash / price / (1+FEE)` 限制（跳空部分成交）；账户现金/持仓/费用/名义额在状态中以 `str(Decimal)` **字符串**保存，输出时转 float（[paper.py:371-415](../../src/qagent/paper.py)）；`step_session` 计算包在 `localcontext(prec=40)` 内（[paper.py:468-469](../../src/qagent/paper.py)）。初始资金范围 `0 < cash <= 1_000_000_000`；日期区间最多 6 年、评价段 1–1250 个交易日。
- episode（`episode.py`）：同样 5bp、`UNIT` 1e-12、前收盘定量/次开盘成交、先卖后买；目标权重上限 0.6；`_metrics` 的收益率、均线、波动率、回撤等由 Decimal 收价与 Python float 混合计算，输出 float（[episode.py:303-325](../../src/qagent/episode.py)）。
- 现有测试用 `assertAlmostEqual` 验数值，也有整数精确断言（如 `estimated_cash_after == 1990`、`estimated_fees == 10`、`valid_until` 精确字符串，[test_planning.py:47-54](../../tests/test_planning.py)）。

### 2.4 日期时间与交易市场时区

- 两套时钟：**UTC** 用于 `created_at/updated_at/fetched_at/created_at`（`datetime.now(timezone.utc).isoformat()`，输出 `+00:00`，有微秒时保留 6 位）；**市场时区**固定 `timezone(timedelta(hours=8))`，用于交易日、报价新鲜度、15:00 截止、`_today()`（[planning.py:9](../../src/qagent/planning.py)、[paper.py:33](../../src/qagent/paper.py)、[episode.py:27](../../src/qagent/episode.py)、[data.py:26](../../src/qagent/data.py)）。本地实测：`2026-12-19T12:14:31.358374+00:00`、`2026-12-19T20:14:31.358374+08:00`。
- `planning` 新鲜度：`now` 统一转 `MARKET_TZ`；`quote_time` 必须带时区、同一市场日、`age = now - quote_time` 满足 `-60s <= age < 300s`；`portfolio.as_of` 必须带时区，日期须等于今天且不得晚于 `now+60s`；非调仓日不取报价；执行日盘中 >=15:00 即过期；`valid_until = min(各 quote_time+5min, now+5min, 当日15:00)`（[planning.py:65-82, 107-112, 122-125, 205-206](../../src/qagent/planning.py)）。
- `review_plan`：新报价必须严格晚于原 `quote_time` 才纳入；比较只算价格变化，不含费用/分红/成交（[planning.py:284-297](../../src/qagent/planning.py)）。
- `episode` 证据可得时间：日期精度 `YYYY-MM-DD` 视为该市场时区当日 `23:59:59.999999`；时间戳必须带时区（`Z` 按 `+00:00`）；长度 >80 拒绝；截至观察日 `15:00 +08:00` 的资料才可见（[episode.py:122-133, 298-300](../../src/qagent/episode.py)）。
- 交易日历：来自数据源（Sina 交易日）的**无时区**日期序列。`validate_calendar` 要求非空、无 NaN/重复、单调递增、`tz is None`、已 `normalize()`；`weekly_schedule` 返回“本周最后交易日 → 下周首个交易日”的相邻对（以 pandas `W-FRI` 周期间变化判断，[strategy.py:13-26](../../src/qagent/strategy.py)）；`episode` 反事实用 `date.isocalendar()[:2]` 判断跨周（[episode.py:651-652](../../src/qagent/episode.py)）。对周一至周五的交易日，二者等价；Rust 可用 ISO 周/周一为周首比较，需用真实日历黄金样例验证跨年周。行情校验要求日期精确等于预期交易日序列、OHLC 合法、价格/成交量非零有限（[strategy.py:68-87](../../src/qagent/strategy.py)）。
- 输出格式：`isoformat()` 默认 `+08:00`/`+00:00`；`datetime.combine(date, time.max, MARKET_TZ)` 输出 `.999999+08:00`；`date.fromisoformat` 严格往返校验日期（如 paper/episode 要求 `date.isoformat() == 输入`）。`store.record_experiment` 仅做 `date.fromisoformat(...).isoformat()` 归一化，Python 3.11+ 可接受部分非 `YYYY-MM-DD` 形式，Rust 若严格 `%Y-%m-%d` 会更窄，属于可接受的收紧但需在差异清单登记。

### 2.5 随机、时间依赖与确定性

- 无统计随机数用于金融计算；排名同分按代码字符串升序破平（[strategy.py:36-41](../../src/qagent/strategy.py)）。
- `uuid.uuid4().hex` 生成 32 位小写 hex（会话/运行/记忆/实验/step ID）；飞书配对码用 `secrets.choice("ABCDEFGHJKLMNPQRSTUVWXYZ23456789")` 取 8 位（[feishu.py:12, 47-48](../../src/qagent/feishu.py)）。
- `time.monotonic()` 用于流式预览 50ms 节流、工具耗时、锁等待 5s 截止（[agent.py:415-418, 873-874, 950](../../src/qagent/agent.py)、[paper.py:101-116](../../src/qagent/paper.py)）；`datetime.now` 用于展示/校验时间戳。测试通过注入 `now=`、patch `_today`/`get_calendar`/`get_history` 固定时钟与数据（[test_planning.py:12](../../tests/test_planning.py)、[test_paper.py:182](../../tests/test_paper.py)）。

### 2.6 CLI 子命令、参数错误、配置与密钥

- 子命令树（[cli.py:11-89](../../src/qagent/cli.py)）：`ask`、`chat`（`--plain/--no-thinking/--portfolio/--file`）、`allocation`、`plan --cash --position(可重复) --fee-bps --min-fee`、`review ID`、`backtest`（`--lookback {20,60,120}`、`--top-k {1,2}`、`--rebalance {daily,weekly}`）、`paper {create,list,status,step,run,export}`、`episode {create,status,export,assess,run}`、`memory {add,edit,delete,approve,reject,state,export,list,pending}`、`runs {list,show}`、`doctor [--online]`。
- 裸 `qagent` 等价 `qagent chat`（`argv` 为空时注入 `["chat"]`，[cli.py:201-208](../../src/qagent/cli.py)）；`chat` 仅在 stdin/stdout 都是 TTY 且非 `--plain` 时进 TUI，否则行模式；管道/EOF 正常退出 0。
- 退出码：正常 0；业务 `partial/failed` 等返回 1；`KeyboardInterrupt` 打印 `已取消。` 到 stderr 并返回 130；未捕获异常打印 `错误: <detail>` 到 stderr 返回 1（[cli.py:424-433](../../src/qagent/cli.py)）。`detail` 仅对 `ValueError`/`FileNotFoundError` 使用消息文本，其余只用异常类名（避免泄露底层信息）。argparse 用法错误由 argparse 自行退出（通常为 2，且发生在 `try` 之前）。
- 参数校验时机：`--cash` 等是 `type=float`，`--portfolio`、`--position` 在应用层校验——`parse_portfolio` 坏 JSON 报 `请输入 JSON，例如 {"cash":10000,"positions":[]}`；`_position` 坏格式报 `--position 格式为 CODE:QUANTITY:AVAILABLE，例如 510300:1000:1000`；两者都走 `错误: ...` + 返回 1，而不是参数解析退出 2（[cli.py:161-166, 285-288](../../src/qagent/cli.py)；[test_cli.py:66-73](../../tests/test_cli.py)）。
- 配置解析：[agent.py:61-83](../../src/qagent/agent.py)。逐字段优先环境变量 `LLM_BASE_URL/LLM_MODEL/LLM_API_KEY`；仅当三者不全时读取 `QAGENT_CONFIG` 或 `~/.reasonix/config.json` 的 `apiKey/model/baseUrl|base_url` 补缺；合并后只要读过配置文件且任一值存在，`source` 记为配置文件路径，否则为 `environment`；默认 `base_url=https://api.deepseek.com`、`model=deepseek-flash`；别名 `deepseek-v4-flash* → deepseek-flash`；从配置导入的 key 通过 `os.environ.setdefault("LLM_API_KEY", ...)`（仅在环境未设置时）注入当前进程，**不写回任何文件**。`QAGENT_CONFIG` 不做 `~` 展开；`QAGENT_HOME` 做 `expanduser().resolve()`，默认 `~/.qagent`（[cli.py:214](../../src/qagent/cli.py)）。
- URL 校验：仅 HTTPS，或主机为字面 `127.0.0.1`/`::1` 的 HTTP；拒绝内嵌用户名/密码、query、fragment；端口非法报错；无供应商回退（[agent.py:86-103](../../src/qagent/agent.py)）。OpenAI 客户端 `timeout=45.0, max_retries=0`。
- `doctor` 离线只报告配置存在性与来源、模型，不创建客户端、不打印 key；`doctor --online` 才发一次真实工具调用探测（[cli.py:113-128](../../src/qagent/cli.py)；[test_cli.py:153-172](../../tests/test_cli.py)）。
- 飞书配置：`FEISHU_APP_ID`/`FEISHU_APP_SECRET` 二者必须同时提供（strip 后判断），否则 `ValueError("飞书配置必须同时提供 ...")`（[feishu.py:20-28](../../src/qagent/feishu.py)）。
- 脱敏：`clean(value)` 先 `json.dumps(..., default=str, allow_nan=False)`，再把当前环境变量 `LLM_API_KEY`、`FEISHU_APP_SECRET` 的**完整值**替换为 `[REDACTED]`，并用 `sk-[A-Za-z0-9_-]{12,}` 兜底，最后 `json.loads` 回结构（[agent.py:23-31](../../src/qagent/agent.py)）。流式预览 `stream_preview(text, final=False)` 额外处理“密钥被切成两片”：未结束时把与密钥前缀匹配的尾部暂扣；对 `sk-[A-Za-z0-9_-]*` 替换，并移除除 `\t\n\r` 外的控制字符（[agent.py:371-382](../../src/qagent/agent.py)）。`_snapshot` 在进入模型/报告前剥离，只留哈希（[planning.py:233-238](../../src/qagent/planning.py)）。

### 2.7 流式输出、超时与取消

- `run_research` 主循环最多 12 次模型调用、24 次工具调用、12 次实验；每轮检查 `cancelled()`；流式/非流式均由同一循环消费（[agent.py:658-700, 838-953](../../src/qagent/agent.py)）。
- `streamed_message`：拼接 `content`、`reasoning_content`、按 `index` 拼接 `tool_calls` 的 id/name/arguments；限制总文本 160,000 字符、单个工具参数 16,000 字符、工具数 >24 报错；`finish_reason` 只接受 `stop`/`tool_calls`，否则报 `模型输出未完整结束（截断或连接中断），草稿未发布`；`finally` 关闭流；50ms 合并预览；结束后才发最终事件和 usage；取消后再次抛 `KeyboardInterrupt`（[agent.py:385-434](../../src/qagent/agent.py)）。
- 取消/超时：`KeyboardInterrupt` 和普通异常都被 `run_research` 捕获为 `cancelled`/`partial`，保留已完成工具结果并 `finish_run`；工具循环内异常转成 `{"error": ..., "retryable": false, ...}` 并记入失败缓存，不重试相同调用；推理内容只用于本轮显示/回传，不落盘（[agent.py:860-865, 932-958, 988-1007](../../src/qagent/agent.py)；测试 [test_agent.py:211-216, 268-274](../../tests/test_agent.py)）。
- 外呼超时：AKShare 调用用守护线程 + `join(30s)`，超时抛 `TimeoutError`，线程无法被杀（[data.py:29-56](../../src/qagent/data.py)）；行情快照 5s、材料抓取有总 deadline；无重试。
- 取消在 TUI 中是 `cancel_event`（线程安全事件），API/研究任务在线程内自建/自关 `Store`，UI 不跨线程使用 SQLite；退出前等待保存（[docs/DEVELOPMENT.md:64](../../docs/DEVELOPMENT.md)）。当前项目没有 Shell/子进程工具；npm 启动器是独立外部层。

### 2.8 并发锁与并发观察（paper / episode）

- 每会话侧车锁文件 `<32hex>.lock`：非阻塞 OS 锁（Windows `msvcrt.locking` 1 字节，POSIX `flock`），20ms 重试至 5s，超时报 `Paper session is busy` / `Episode is busy`（[paper.py:90-126](../../src/qagent/paper.py)、[episode.py:61-95](../../src/qagent/episode.py)）。
- 锁内完整执行：**加锁 → 读盘并校验 → 复制/校验 → 修改候选状态 → 原子持久化 → 释放**。`paper` 在候选失败时丢弃候选、追加 `outcome="failed"`、不推进游标，并删除任何可能含未来价的字段（[paper.py:440-499](../../src/qagent/paper.py)；[test_paper.py:150-160](../../tests/test_paper.py)）。
- 并发测试：两个线程同时 `step_session` 必须串行并恰好推进两次（`completed_steps` 为 `[1,2]`，`attempt_count=2`，[test_paper.py:120-128](../../tests/test_paper.py)）；两个线程用同一 `expected_as_of` 调 `decide_episode` 只允许一个推进，另一个得到 `Stale` 错误且不留新行情；拒绝记录 `rejected_stale` 仍写入 `attempts`（[episode.py:573-609](../../src/qagent/episode.py)；[test_episode.py:172-184](../../tests/test_episode.py)）。
- 持久化失败（`os.replace` 抛错）后重启不得推进、不得残留 `*.tmp`（[test_episode.py:186-195](../../tests/test_episode.py)）；日志/轨迹上限：paper 轨迹 2500 次尝试、episode attempts 2500、steps 与 cursor 相等。

## 3. 候选 crate 逐项结论

> 下列版本/特性均来自 2026-12-19 抓取的 docs.rs 或 crates.io 页面；“未核实”表示本次未打开对应文档页。

### 3.1 SQLite：`rusqlite` 0.44.0

- 来源：<https://crates.io/api/v1/crates/rusqlite>、<https://docs.rs/crate/rusqlite/latest>。
- 版本事实：0.44.0（2026-12-10），`rust_version = 1.89.0`，edition 2024，MIT。特性表含 `bundled = ["libsqlite3-sys/bundled", "modern_sqlite"]`、`bundled-windows`、`bundled-full`、`cache`、`wal`、`hooks`、`chrono/time/uuid/serde_json` 等；默认特性为 `cache`、`ffi-sqlite-wasm-rs`（后者用途/目标平台本次未核实）。
- 推荐：`rusqlite = { version = "0.44", features = ["bundled"] }`，保留默认特性。`bundled` 将 SQLite 源码编进二进制，避免依赖系统库版本差异；需要 C 编译器（Windows 通常为 MSVC Build Tools），本次未在本机实际编译验证。
- 工具链权衡：0.43.0/0.42.0/0.41.1/0.41.0 同样要求 Rust 1.89；若团队必须用更旧工具链，crates.io 显示 0.40.2（2026-08-08，edition 2021，`rust_version` 未声明）可作为备选，但需重新核对 API 与安全修复。建议直接采用 Rust ≥1.89 + 0.44.0。
- 必需配置：
  - 每连接 `PRAGMA foreign_keys = ON`（`pragma_update` 或 `execute_batch`），否则 FK/`IntegrityError` 行为与 Python 不同。
  - `conn.busy_timeout(Duration::from_secs(15))` 对应 Python `timeout=15`。
  - 不启用 WAL（保持默认 journal），除非专门评审并发/崩溃语义；Python 未设置 WAL。
  - 写路径显式事务：普通写入用 `unchecked_transaction()`/`transaction()`；`memory_approve/reject` 与 `record_experiment` 用 `transaction_with_behavior(TransactionBehavior::Immediate)`，在事务内完成读-校验-写，异常自动 rollback（`Transaction` drop 默认回滚）。不能用 `execute_batch` 代替事务。
  - 语句 `INSERT OR IGNORE`、`ON CONFLICT ... DO UPDATE` 需要 SQLite ≥3.24；`bundled` 满足。
- 存储结构建议：保留现有表与列名/文本 SQL 兼容，直接读取旧 `research.db`；`Store` 持有 `Connection`（`Send` 但非 `Sync`），每线程/每 worker 独立连接或加 `Mutex`，不要把连接跨 `await` 持有。
- 备选：`sqlx`（异步、编译期 SQL 检查、离线模式）会引入 async 与宏/构建期复杂度，且对旧库兼容/事务显式性不如 rusqlite 直接；不推荐用于本地单机存储。版本未核实。

### 3.2 JSON：`serde` 1.0.230 + `serde_json` 1.0.157

- 来源：<https://docs.rs/crate/serde/latest>、<https://docs.rs/crate/serde_json/latest>、<https://docs.rs/serde_json/latest/serde_json/struct.Map.html>。
- 事实：serde_json 1.0.157（2026-12-07）；依赖含 `serde_core ^1.0.220`、`itoa`、`memchr`、`zmij`（用途与浮点格式规则本次未核实）、可选 `indexmap ^2.2.3`/`foldhash`。`Map` 默认有序（文档称未启用 `preserve_order` 时“所有 JSON map 始终保持有序状态”，`sort_keys` 无所事事）；启用 `preserve_order` 后改用插入序，并需用 `shift_remove` 保持相对顺序。
- 推荐：`serde = { version = "1", features = ["derive"] }`、`serde_json = "1"`。核心默认**不启用** `preserve_order`，让嵌套对象天然按 key 排序，贴合 Python `sort_keys=True` 的规范化输出；只有需要复刻 Python 插入序的“漂亮导出”路径才启用 `preserve_order`（或在 CLI/导出层单独使用保持字段声明顺序的 struct）。
- 重要限制：
  - `serde_json` 无法表示 NaN/Infinity，不会像 Python `allow_nan=False` 那样抛错；必须在领域层先做 `is_finite()` 校验，禁止依赖序列化器兜底。
  - 不能假定 serde_json 的浮点文本与 Python `repr(float)` 逐字节相同。本地已确证 Python 输出形态：`1.0`、`0.0005`、`1e-07`、`1e+16`、`-0.0`、`0.0001`、`1e-05`、`0.30000000000000004`（见 §5 黄金向量）。serde_json/`zmij` 的指数零填充、正号、负零、整数浮点写法本次未核实，必须用黄金向量实测；不要用 hash 是否相等来推断。
  - JSON 字符串转义：Python `ensure_ascii=False` 保留非 ASCII 原名，控制字符用 `\uXXXX`/短转义；serde_json 具体转义集合（尤其 0x7F、`/`）未逐字节核实，同样纳入黄金向量。

### 3.3 Decimal：`rust_decimal` 1.43.0

- 来源：<https://docs.rs/crate/rust_decimal/latest>、<https://docs.rs/rust_decimal/latest/rust_decimal/enum.RoundingStrategy.html>。
- 事实：1.43.0（2026-09-02）；表示是 96 位整数 + 缩放因子 + 符号，保留尾随零（可用 `normalize`/`round_dp` 截断）；特性含 `macros`、`maths`、`serde-float`、`serde-str`、`serde-arbitrary-precision`、`serde-with-float/str/arbitrary-precision`、`db-*`。
- 舍入枚举已核实：`ToZero`（向零）、`ToPositiveInfinity`（向正无穷）、`ToNegativeInfinity`、`AwayFromZero`、`MidpointNearestEven`（银行家舍入）、`MidpointAwayFromZero`、`MidpointTowardZero` 等；`RoundDown/RoundUp/BankersRounding/RoundHalfUp/RoundHalfDown` 已弃用。对应关系：`ROUND_DOWN → ToZero`、`ROUND_CEILING → ToPositiveInfinity`、Python 默认 `ROUND_HALF_EVEN → MidpointNearestEven`。
- 推荐：核心用 `Decimal`，特性建议 `serde-with-str`（或在字段上显式 `serialize_with`/`deserialize_with` 字符串），因为 paper/episode 状态文件把金额/份额存为字符串；对外 API/报告再显式转 `f64`（对应 Python `float(Decimal)`）。需要测试常量时再开 `macros`。
- 语义差异与限制：
  - 96 位可表示约 29 位十进制有效数字（`2^96 ≈ 7.92e28`，由结构推导），并受 scale/范围限制；Python `Decimal` 精度由上下文决定（默认 28，paper 撮合时 40），且指数范围大得多。结合域约束（初始资金 ≤1e9、`UNIT=1e-12`），正常 ETF 价格下结果约 23–25 位以内，通常不溢出；但把价格压到极低值时余量变窄，应在边界校验中拒绝不可表示的值并返回领域错误，而不是 panic/静默舍入。
  - `Decimal(str(float))` 与 `Decimal::from_f64*` 的转换路径是否一致**未核实**。建议金额/份额入参尽量以字符串或 JSON 数字的原始文本解析，落库统一 Decimal；若必须从 f64 构造，先验证其是否等价于 Python 的“最短表示字符串再解析”，否则用 `format!("{}", x)`（Rust 最短往返）再 `Decimal::from_str` 并加黄金测试。
  - `quantize(UNIT, ROUND_DOWN)` 与 `round_dp_with_strategy` 在尾随零、scale 保留上是否一致**未核实**；状态文件中的字符串表示（如 `"0.100000000000"`）若要求逐字节兼容，需专门测试 scale 行为。
  - 报告格式 `:.1%`、`:.2f`、`:.3f`、`:g` 与 Rust 格式化不同（百分比、舍入、科学计数阈值），应写领域格式化函数并用 Python 输出做黄金样例。

### 3.4 日期时间/时区：`jiff` 1.1.1（推荐）；`chrono` 0.4.46 已标注弃用；`time` 备选

- 来源：<https://docs.rs/crate/jiff/latest>、<https://docs.rs/crate/chrono/latest>。
- jiff 1.1.1（2026-12-09），MSRV 1.85；Temporal 风格，支持 IANA 时区、DST 运算、无损解析格式化、可选 Serde。文档明确：Unix 用系统 tzdb（尊重 `TZDIR`），**Windows 自动内嵌 tzdb 副本**，读取系统时区并映射 IANA ID。因此 `Asia/Shanghai` 可在三平台使用，无需额外 `chrono-tz`/`time-tz` 数据依赖。特性名（如 `serde`）本次未打开 features 页逐字核实。
- chrono 0.4.46（2026-12-10）MSRV 1.62；docs.rs 页面现含弃用/不再维护警告并建议迁移 jiff/time（见 §1）。若团队已有大量 chrono 代码可评估，但新项目不建议首选。`time` 0.3 为备选；若选它，命名时区需要 `time-tz`（本次未核实版本/特性）。
- 推荐：核心依赖 `jiff = { version = "1", features = ["serde"] }`（特性名待核实）。内部时间模型：
  - `Timestamp`（UTC 瞬时）用于 `created_at/updated_at/fetched_at/available_at`；
  - 带 `Asia/Shanghai` 时区的 `ZonedDateTime` 或固定 `+08:00` 偏移用于市场日/15:00 截止/报价新鲜度；
  - `civil::Date` 用于交易日（无时区），`civil::DateTime` 仅用于解析外部无时区输入（若业务要求拒绝无时区则解析后立即检查）。
- 与 Python 格式的差异（必须写适配器）：
  - jiff 示例中 `Timestamp` 的 RFC3339 输出是 `2024-07-11T01:14:00Z`，`ZonedDateTime` 还会带 `[America/New_York]` 后缀；Python 是 `+00:00`、`+08:00`、无后缀、有微秒时为 6 位。需要自定义 formatter 输出 `YYYY-MM-DDTHH:MM:SS(.ffffff)+00:00`，并在解析时接受 `Z` 与 `+00:00`、任意小数位（归一化到微秒或按需截断，具体舍入需与 Python `fromisoformat` 对齐；Python 3.12 对超过 6 位小数的处理行为本次未实测）。
  - Python `datetime.fromisoformat` 在 3.11+ 接受空格分隔、`Z`、`+08:00`、部分紧凑/周日期形式；业务代码多数字段会再做范围/往返校验。Rust 侧应显式定义接受格式，拒绝无时区输入（planning/portfolio/quote、episode `_timestamp`）和空串。
  - Python `date.fromisoformat` 与 Rust `civil::Date` 的宽松度不同；paper/episode 的 start/end 用“解析后再 `isoformat()` 相等”强制规范 `YYYY-MM-DD`，Rust 可直接以正则 + 解析实现等价校验。

### 3.5 CLI：`clap` 4.6.10

- 来源：<https://docs.rs/crate/clap/latest>。
- 事实：4.6.10（2026-11-24）；`clap_derive 4.6.9` 为可选依赖，`clap_builder` 必需；特性页本次未逐项核实。
- 推荐：`clap = { version = "4.6", features = ["derive"] }`，只放在 CLI crate。子命令用 `#[derive(Subcommand)]` 表达层级；`ask` 的位置参数、`--file` 可重复、`--position` 可重复用 `Vec`/`action=Append`；`--lookback`/`--top-k`/`--rebalance`/`--source`/`--category`/`--action` 用 `ValueEnum` 或 `value_parser` 限定取值。
- 需在应用层而不是 clap 层处理的语义：
  - **空参数默认 `chat`**：在解析前判断 `args.is_empty()` 并注入 `"chat"`；或把子命令设为可选后手动分发。不要用 `arg_required_else_help`（会显示帮助退出）。
  - **负数值**：Python argparse 接受 `--cash -1`、`--initial-cash -5`、`--fee-bps -1` 等并在业务校验阶段报领域错误；clap 默认可能把 `-1` 当选项解析失败（`allow_negative_numbers`/`allow_hyphen_values` 可改）。建议数值参数接受字符串或开启负数支持，再走统一业务校验，保持退出码 1 与错误文案。
  - **`--portfolio` JSON、`--position` 格式、`--file` 存在性**：保持 `String`/`PathBuf` 接收，业务层解析/`resolve(strict)`，以复刻 `错误: ...` + 退出码 1；若交给 clap 的 `value_parser`，非法值会变成解析错误（退出码 2、文案不同）。
  - **浮点解析差异**：Python `float()` 接受 `1_000`、大小写 `inf/nan` 等；Rust `f64::from_str` 接受 `inf/NaN` 但不接受下划线。若要求完全一致，保留原始字符串自定义解析；至少确保 `nan/inf` 最终被有限性校验拒绝。
  - **错误文本/退出码**：argparse 用法错误输出 `usage:` + `error:` 并退出 2；clap 默认用法错误通常也退出 2（本次未逐字核实 clap 文档），但 help/错误格式不同。若有脚本/测试断言 stderr 文案，需要 golden 测试并决定保留 argparse 风格还是接受新文案；业务错误 `错误: ...` 与取消 `已取消。`/130 必须由应用层统一输出。
  - `--help`、`-h` 由 clap 生成；如需中文帮助，用 `about`/`help` 字符串并验证混排。
- 环境变量不推荐用 clap 的 `env` 特性：现有优先级是“逐字段 env 优先，但三者不全时与配置文件的字段合并，`source` 取决于是否读过配置文件”，且需模型别名与密钥不落盘/不回显；统一放到 `qagent-config` 模块，CLI 只传入 `QAGENT_HOME`/`QAGENT_CONFIG` 路径（也可用 clap `env` 仅取路径）。

### 3.6 异步、HTTP、流式与取消：`tokio` 1.54.2、`reqwest` 0.13.5、`tokio-util` 0.7.20

- 来源：<https://docs.rs/crate/tokio/latest>、<https://docs.rs/crate/reqwest/latest>、<https://docs.rs/crate/tokio-util/latest>。
- 事实：tokio 1.54.2（2026-12-11）；reqwest 0.13.5（2026-09-08），README 说明默认使用 rustls，示例启用 `json` 特性；流式响应所需 feature 名本次未核实。tokio-util 0.7.20（2026-10-09），提供 `CancellationToken`（模块路径与所需 feature 以文档为准，本次未打开该页）。三者均仅应出现在 CLI/传输层。
- 架构建议：**核心（store/planning/paper/episode/memory/strategy/domain）全部同步、无 tokio 依赖**；`qagent-cli` 内建 tokio runtime，模型 HTTP 与流式 SSE 用 reqwest；SQLite、文件锁、计算留在同步层，需要时用 `spawn_blocking` 或独立工作线程。这样单测无需 runtime，也能保留“同一引擎可被行模式/TUI/飞书通道复用”的结构。
- 流式与取消语义对齐：
  - 取消：用 `CancellationToken` 对应 `cancel_event`；在模型调用前、流式每块、工具调用边界、压缩前检查；取消后保存已完成工作并返回 `cancelled`/`partial`，CLI 输出 `已取消。` 并返回 130。`CancellationToken::cancel()` 可跨线程触发，适合 TUI Esc。
  - 超时：Python OpenAI 客户端 `timeout=45.0` 的精确语义（httpx 按连接/读操作计时，还是总时限）本次未实测；reqwest `ClientBuilder::timeout` 是包含响应体读取的总时限，直接套在长 SSE 流上可能误杀正常长回答。建议用 `connect_timeout` + 每块 `tokio::time::timeout` 的空闲超时，并记录两者差异；工具/数据源按各自 deadline（AKShare 30s、行情 5s、材料总 deadline）实现，**不自动重试**。
  - 阻塞工作不可强杀：Python 用守护线程 + `join(timeout)` 后丢弃线程，Rust 的 `spawn_blocking`/同步任务同样不能在超时后终止正在跑的函数；超时后返回错误并让后台任务自然结束，取消只在协作边界生效。绝不能在状态持久化中途 abort（必须保证“要么旧状态、要么完整新状态”）。
  - 子进程：当前 runtime 无 Shell/子进程工具；Rust 版不应新增进程执行能力。若未来 TUI 需要外部编辑/打开文件，放到 CLI 层并明确白名单，不进入核心。
  - 流式脱敏：保留 `stream_preview` 的行为——未完成时扣留与当前密钥前缀匹配的尾部，避免密钥跨 chunk 泄露；仅在 `final` 时收尾。实现上用一个 `Redactor`（持有当前密钥与 `sk-` 规则）而不是依赖读取进程环境变量。

### 3.7 密钥与凭据：默认不引入 `keyring`；如需要，`keyring` 4.2.0 只放 CLI 可选特性

- 来源：<https://docs.rs/crate/keyring/latest>。
- 事实：keyring 4.2.0（2026-08-29）。README 说明：默认 `v1` 特性保留原 API，可访问各平台原生安全存储；4.x 已把核心拆到 `keyring-core`，各平台存储拆为独立 crate（依赖表列有 `windows-native-keyring-store`、`apple-native-keyring-store`、`linux-keyutils-keyring-store`、`dbus/zbus-secret-service-keyring-store` 等）；需要精细控制时应直接依赖 `keyring-core` + 所需 store crate，而不是带 `cli` 特性。
- 与现有产品语义的冲突：当前明确“密钥仅存在于当前进程，不写入报告或 SQLite”，用户自管的 `~/.reasonix/config.json` 是显式回退来源，应用本身不落盘 key；引入 keyring 会新增“应用写入/读取系统凭据库”的行为、平台后台依赖与测试环境差异（无桌面会话/Linux secret-service 可能不可用，本次未实测各平台可用性）。因此建议第一阶段**不引入** keyring，保持 env + 只读配置文件；把配置读取封装成 `SecretSource` trait，未来若要“记住密钥”再在 CLI 层加 opt-in feature，并保持 env 覆盖、日志/导出脱敏、`doctor` 不回显。
- 内存清零：`zeroize`/`secrecy` 可作为可选加固（版本/特性本次未核实）；注意 Rust 字符串/`String` 克隆与 `format!` 可能留下副本，不能把 zeroize 当作唯一防线。最重要仍是：不写日志、不进 SQLite、不进报告、导出前统一 `clean`、流式预览扣留前缀。
- edition 2024 提示：rusqlite 0.44 为 edition 2024；该 edition 中 `std::env::set_var`/`remove_var` 为 `unsafe`。现有 `model_config` 通过 `setdefault` 把导入的 key 写进进程环境以便后续 `clean` 读取；Rust 版应改为显式构造 `AppConfig`/`Redactor` 并传递，避免核心层每一步都读全局环境，也让测试无需改进程环境。

### 3.8 文件锁：`fs4` 1.1.1（不用 `fs2`）

- 来源：<https://docs.rs/crate/fs4/latest>、<https://docs.rs/crate/fs2/latest>。
- 事实：fs4 1.1.1（2026-12-02），自述为 fs2 的 fork，用 rustix/windows-sys 替代 libc，支持 sync 与 async；安装示例 `fs4 = { version = "1", features = ["sync"] }`，默认 `sync` 覆盖的 MSRV 为 Rust 1.75.0。fs2 0.4.3 最后一次发布为 2018-01-06，依赖旧 `winapi 0.3`/`libc` 0.2；不建议新项目采用。
- 使用方式与 Python 对齐：
  - 锁**侧车 `.lock` 文件**，不要锁数据文件（数据文件会被 `rename`/`replace` 换 inode，锁随旧 inode 失效）；锁文件保留、不删除（删除会破坏其他进程互斥），Python 也是打开 `a+b` 并在首字节写 `"0"`。
  - 非阻塞 `try_lock_exclusive`（名称按 1.x 文档核对）循环 + 20ms sleep + 5s `Instant` deadline；失败返回 `Paper session is busy`/`Episode is busy`。
  - 持锁句柄必须在整个“读 → 改 → 原子替换”期间存活，drop 即解锁；错误路径也由 RAII 释放。
  - 平台语义：Windows 文件锁是强制性的（按句柄/字节范围），Unix `flock` 是建议锁且按打开文件描述；两平台对“同进程不同 fd/线程”都会冲突，因此 Python 的线程并发测试语义可用 `Barrier` 双线程复刻。跨进程测试应另起子进程。NFS/网络盘、容器挂载上的 `flock` 可靠性不在保证范围（未实测）。
  - 只读 `status_session`/`list_sessions` 在 Python 中不加锁，依赖原子替换读到完整旧/新文件；Rust 保持同样策略即可（替换原子性由文件系统保证，Windows 上若目标被其他句柄打开导致替换失败需重试/报错——本次未实测）。

### 3.9 原子写：`tempfile` 3.27.0

- 来源：<https://docs.rs/crate/tempfile/latest>。
- 事实：3.27.0（2026-03-11），README 标 MSRV 1.63.0，跨平台（Linux/macOS/Windows/BSD 等），依赖 `fastrand`、`rustix`、`windows-sys`（按平台）。
- 推荐用法：在目标目录内创建命名临时文件（同文件系统），写入完整 UTF-8 字节 → `flush` → `sync_all()`（对应 paper/episode 的 `fsync`）→ 原子替换目标（`os.replace` 等价）；失败路径显式清理临时文件，保证测试断言的“无 `*.tmp` 残留”。`tempfile` 的 `persist`/`persist_noclobber` 在 Windows 上覆盖已存在目标的具体行为本次未实测，需用测试确认；也可用 `std::fs::rename`（Windows 下覆盖已有文件的行为同样要实测）。
- 注意差异：`memory._atomic_write`（memory/paper 导出）在 Python 中**没有** fsync；paper/episode 状态 `_save` 有 fsync。Rust 统一 fsync 更强，但属于可观察的持久性变化；建议状态文件保持 fsync，导出至少 replace 原子，是否 fsync 由配置/文档明确。
- 更简单替代：`std::fs::File` + `std::io::Write` + 手动临时名 + `sync_all` + `rename` 也能实现；`tempfile` 的价值在安全命名、清理与跨平台细节，体积小，建议保留。

### 3.10 错误：`thiserror` 2.0.21（核心）+ `anyhow` 1.0.105（CLI）

- 来源：<https://docs.rs/crate/thiserror/latest>、<https://docs.rs/crate/anyhow/latest>。
- 事实：thiserror 2.0.21（2026-09-23），`#[derive(Error)]` 不进入公开 API；anyhow 1.0.105（2026-11-23），面向应用的 trait-object 错误与 `Context`，Rust ≥1.65 自动捕获 backtrace；文档都说明“库设计错误类型用 thiserror，应用不关心类型用 anyhow”。
- 推荐分层：
  - 核心 crate（store/planning/paper/episode/memory/agent-domain）公开 `Result<T, QagentError>`（thiserror enum），至少区分：`Domain`（对应 Python `ValueError`，消息可展示）、`NotFound`（对应 `FileNotFoundError`，消息可展示）、`Storage`（SQLite/IO/锁超时）、`Transport`（HTTP/模型/解析）、`Cancelled`。业务校验中文消息与现有文案保持同一常量表，便于 golden 测试。
  - CLI 边界用 anyhow 组织上下文，但在最终输出时匹配核心错误：`Domain`/`NotFound` 打印 `错误: {msg}` 返回 1；其他只打印类别名（或稳定短名），避免把底层路径/SQL/网络细节/密钥打到终端或落库。对应 Python 现有行为 [cli.py:424-433](../../src/qagent/cli.py)、[agent.py:932-938, 959-961](../../src/qagent/agent.py)。
  - 存储约束错误：现有测试期望 `sqlite3.IntegrityError` 直接上抛；Rust 若把 FK/trigger 错误统一包装为 `Storage`，CLI 仍只显示类别名，但若现有测试/调用方依赖类名，需在错误类型中保留可识别的类别名（映射表）。不要把 SQL 文本直接回显给模型或终端。
  - `Result` 不要用 `unwrap/expect` 处理用户输入或外部数据；只在程序不变量处使用并有测试覆盖。

### 3.11 ID 与哈希

- `uuid` 1.29.3（2026-11-17）：`features = ["v4"]`，`Uuid::new_v4()`；`Uuid::simple().to_string()`（或 `format!("{:x}", ...)`）得到 32 位小写 hex，匹配 Python `uuid4().hex`；解析/校验可用 `Uuid::parse_str`，但现有路径安全校验是对 32 位小写 hex 的严格正则，建议仍显式 `^[0-9a-f]{32}$` 校验后再拼路径（`Uuid` 解析会接受带连字符等形式）。
- 配对码：`PAIRING_ALPHABET = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789"`（32 个字符，去掉易混 0/O/1/I），长度 8；Rust 可用 `rand`/`getrandom` 做拒绝采样（版本未核实），或直接 `uuid` 的随机源（需评估是否复用 `getrandom`）；不要用取模造成偏差。`feishu.split_message` 按 4000 字符切分并优先在换行处切（[feishu.py:31-44](../../src/qagent/feishu.py)）。
- SHA-256：`sha2`（RustCrypto）为候选；版本/特性本次未核实。用于 `save_snapshot`、`get_snapshot` 校验、`plan_id`、审计 hash（`_digest`）。输出用 64 位小写 hex，与 Python `hashlib.sha256(...).hexdigest()` 一致。哈希输入必须是 §5 验证过的规范化字节。

## 4. 从 Python 行为到 Rust 的语义陷阱（实现清单）

### 4.1 浮点 vs Decimal

1. **不要用 `f64` 做账**。所有金额、份额、费用、权益、目标权重计算在 `Decimal`；`f64` 仅用于输出与统计指标（波动率等指标本身在 Python 就是 float）。若用 `f64` 重算 `_execute`/`build_plan`，舍入边界会漂移（测试有 `assertAlmostEqual(places=7)` 与精确整数断言）。
2. **Decimal 精度模型不同**：Python 上下文 28（默认）/40（paper 撮合）与 rust_decimal 96 位（~28–29 位有效数字、受限 scale/指数）不是同一模型。对 `UNIT=1e-12`、低价、极大资金组合做边界测试；溢出/不可表示必须变成领域错误而不是 panic。
3. **舍入枚举映射**：`ROUND_CEILING → ToPositiveInfinity`、`ROUND_DOWN → ToZero`、默认 `ROUND_HALF_EVEN → MidpointNearestEven`；已弃用的 `RoundDown/RoundUp` 不要用。`quantize` 的 scale/尾随零行为需黄金测试。
4. **`Decimal(str(x))` 与 `from_f64`**：Python 先把 float 转最短十进制字符串再构造 Decimal；Rust 直接用二进制 f64 构造可能得到不同值。入参尽量保留字符串/原始 JSON 文本；必须从 f64 转换时先做黄金测试。
5. **JSON 浮点文本不是“值相等”就够**：`plan_id`、`snapshot_id` 是对序列化字节做 SHA-256；`0.495`、`1.0`、`1e-7`、`1e+16`、`-0.0` 的文本差异会直接改变哈希。要么实现 Python 兼容规范化器，要么为新数据引入带版本号的规范化（见 §4.2）。
6. **报告格式**：`:.1%`、`:g`、`:+.d`、`%` 转义、千分位/舍入与 Rust 默认格式不同；为 `render_plan`/报告写格式化 helper 并做逐字符 golden。
7. **bool 不是数字**：Python `type(value) not in (float,int)` 显式拒绝 `True/False`；Rust 若把 JSON `true` 反序列化到 `f64`/`Decimal` 会失败（好），但自定义解析路径需显式排除布尔。

### 4.2 JSON 键序、哈希与 NaN

1. **两套序列化**：规范化（排序、紧凑、UTF-8、无 NaN）用于哈希/SQLite/状态文件；展示（`indent=2`、保持插入序、末尾换行）用于导出/CLI。不要一套配置到处用。
2. **键序**：Python `sort_keys=True` 对每一层按字符串码点排序；serde_json 默认 `Map` 也是排序（BTreeMap 语义），通常一致；`preserve_order` 会破坏这一默认，只有导出层需要插入序时才开。若用 `#[derive(Serialize)]` struct 直接规范序列化，字段顺序是声明顺序，**不会**自动按 key 排序——规范化必须走 `serde_json::Value`（默认 Map）或自定义 canonical writer。
3. **哈希兼容策略**：
   - 若 Rust 必须继续校验/生成与 Python 完全一致的 `snapshot_id`、`plan_id`、paper/episode 文件摘要：实现 `python_canonical_json` 并用 Python 生成的黄金向量逐字节验证（覆盖非 ASCII、控制字符、整数外观的浮点、负零、`1e-07`/`1e+16`/`1e-05` 等）。
   - 若允许新版本数据使用新哈希：定义 `canonical_version`（例如 v2），旧记录继续按 v1 校验/读取，新写入用 v2；不要在同一记录上混用。无论哪种方案，都禁止“先序列化再看能不能对上”的模糊兼容。
4. **NaN/Inf**：Python `allow_nan=False` 直接报错；serde_json 不能表示非有限数（通常落成 `null`）。在进入任何序列化前统一 `is_finite()` 校验（对应 `_number`、`_decimal`、`validate`），否则数据会静默变 `null`。
5. **反序列化宽松度**：Python `json.loads` 默认接受 `NaN/Infinity`（随后由业务校验拒绝），Rust serde_json 默认拒绝非标准常量；若外部输入可能含这些字面量，错误会在解析层而不是领域层出现。需要明确差异并在 CLI 错误映射里保持一致分类。
6. **字符串长度 ≠ 字节长度**：Python 预算（`len(encoded(...))`、`_text` 的 12000、`MAX_CONTEXT=160000`、工具参数 16000、摘要 4000、问题 12000、paper summary 600 等）统计的是 **Unicode 码点计数**（JSON 字符串的字符数，包含转义后的反斜杠等字符）。Rust `String::len()` 是字节数，中文会放大 3 倍，导致上下文/记忆预算提前触发。必须写 `json_char_len`（序列化后的字符串 `.chars().count()`），并统一以字符数做截断/预算。
7. **截断按码点**：Python `text[:n]`/`text[-(n):]` 按码点切；Rust 用 `char_indices`/`chars`，不要按字节切（会 panic 或产生非法 UTF-8）。
8. **导出/恢复**：导出是派生物，恢复只认 SQLite；Rust 不要新增“从导出 JSON 导入覆盖”的路径。导出文件与原始快照的语义等价按解析后的值比较，不要求字节相同（测试 [test_memory.py:161-180](../../tests/test_memory.py) 用 `json.loads` 相等）。

### 4.3 日期解析与时区

1. **双时钟**：UTC（`+00:00`）用于记录时间；市场时区固定 `+08:00` 用于交易日/15:00/新鲜度/证据截止。不要用系统本地时区；不要用 `Local::now()` 做业务判断（除 `~` 路径外）。
2. **输出形状**：Python 输出 `+00:00`/`+08:00`，有微秒才带 `.ffffff`，不输出 `Z`、不带 `[Asia/Shanghai]`。jiff 默认 `Z`/带时区名/纳秒，必须经自定义 formatter；解析时兼容 `Z`、偏移、空格分隔（若与旧数据兼容需要），拒绝无时区（`portfolio.as_of`、`quote_time`、episode 证据时间）。
3. **日期精度证据**：仅日期时按该市场时区当天 `23:59:59.999999` 视为可得，不是 `00:00`；并用观察日 15:00 `+08:00` 截止过滤。这是防止未来信息泄露的核心逻辑（[episode.py:122-133, 298-300](../../src/qagent/episode.py)；[test_episode.py:86-103](../../tests/test_episode.py)）。
4. **新鲜度边界**：`age < 300s` 有效、`age >= 300s` 无效；`age < -60s` 无效（允许 60 秒未来容忍）；`portfolio.as_of > now + 60s` 无效；`valid_until` 取 `min` 时注意任一报价过期即整体早于 15:00；`now` 必须转市场时区后再取 `.date()`/`.hour`。
5. **严格日期校验**：paper/episode 的 `start/end` 必须 `YYYY-MM-DD`（往返相等）；`store.record_experiment` 只做 `fromisoformat(...).isoformat()` 归一化，可能接受更宽形式；Rust 若统一严格解析，需要确认 DB 中旧值都以 `YYYY-MM-DD` 保存。review 的“新报价严格晚于旧报价”按瞬时比较，不是字符串比较；但存储的 ISO 字符串在同时区/固定格式下恰好可按字典序，Rust 应用解析后的时间比较。
6. **交易日/周规则**：日历是输入数据，不要内置“工作日=交易日”代替真实日历；周规则是“本周最后交易日 → 下周首个交易日”，周一至周五场景下 ISO 周/周一为周首与 pandas `W-FRI` 等价，但请用 2023–2026 真实日历（含跨年、春节长假前后）做黄金测试。数据库/状态里的日期均为无时区 `date`。
7. **jiff 的 tzdb 与可迁移性**：Windows 内嵌 tzdb 会增大二进制；若团队只关心中国市场，可用固定 `+08:00` 偏移（与 Python 当前 `timezone(timedelta(hours=8))` 完全一致，且不受 tzdb 版本影响），同时保留 `Asia/Shanghai` 用于展示/未来扩展。固定偏移还能避免 jiff 在极端日期/时区规则变化时与 Python 行为分歧；`Asia/Shanghai` 在 1991 年后无 DST，与 +08:00 等价。

### 4.4 SQLite 锁、事务与错误

1. **自动提交差异**：rusqlite 默认 autocommit，Python sqlite3 旧式模式有隐式事务且 `with connection:` 提交/回滚。Rust 必须显式事务；不要在 `Transaction` 尚未结束时再执行 `BEGIN`（会报 “cannot start a transaction within a transaction”）。
2. **`BEGIN IMMEDIATE` 不能省**：`memory_approve/reject` 和 `record_experiment` 的读-改-写（幂等判断、全局 holdout 重叠）必须在 immediate 事务内；否则在 WAL/多连接下会双批准或双写，且“先查后插”有 TOCTOU。
3. **每连接 PRAGMA**：`foreign_keys` 按连接，`pool`/重连后要重设；`busy_timeout` 同样。不要忘了 `INSERT OR IGNORE` 与 `ON CONFLICT` 的 SQL 语法。
4. **错误映射**：`SQLITE_BUSY`（超时）、约束/外键/触发器错误、`NOT NULL`/CHECK 约束要映射到稳定错误类别；现有测试依赖“触发器失败回滚 + 不留下新状态”（[test_store.py:62-71](../../tests/test_store.py)），Rust 用事务保证。CLI 对非领域错误只给类别名，不要把 SQL 语句回显。
5. **只读与并发**：`list_runs/get_run/memory_list` 等在 Python 中不加锁；`Store` 单连接在多线程下需外部互斥或每线程连接。TUI/并行任务使用独立 `Store` 实例（[docs/DEVELOPMENT.md:64](../../docs/DEVELOPMENT.md)），Rust 沿用“每 worker 一连接”，避免 `Connection` 跨线程/跨 await。
6. **不要顺手开 WAL 或外键宽松**：会改变崩溃恢复、文件集合（`-wal/-shm`）和与旧 CLI 的并发行为；若确需 WAL，作为独立设计决策并做并发/迁移测试。

### 4.5 文件锁与原子替换

1. **锁侧车文件**，不是数据文件；持锁覆盖整个读-改-写；失败/超时文案与 5s 截止保持（`Paper session is busy` / `Episode is busy`）。
2. **Windows 强制锁/打开句柄**：替换目标时若读者仍持有旧文件句柄，`rename`/`replace` 可能失败；`status_session` 读取不应长期持有句柄；错误要有重试/清理策略（Python 未显式重试，属于已知平台差异，需实测）。
3. **失败清理**：任何写入失败不得留下 `.tmp`；不得覆盖旧状态；异常时内存中“候选状态”不得替换已发布状态（Rust 用 clone 后仅在持久化成功后赋值/返回）。
4. **状态上限与防泄露**：写入前检查 50MB；损坏读取统一通用错误，不回显存储数据；路径先校验 ID 正则、符号链接与父目录关系。
5. **并发测试**：paper 两次并发推进恰好两次；episode 同一 `expected_as_of` 只有一次推进，另一次记 `rejected_stale`。注意 episode 的 `rejected_stale` 本身会追加并落盘，所以 `attempts` 增加而 `steps` 不增；Rust 若用“失败不写盘”会与测试/审计语义不符。

### 4.6 CLI、错误文本与退出码

1. **退出码表**：0 成功；1 业务失败/部分完成/配置缺失/文件不存在/参数业务错误；130 用户取消；2 用法错误（参数解析）。不要把业务校验错误变成 2，也不要把取消变成 1。
2. **输出通道**：正常结果走 stdout；`错误:`/`已取消。` 走 stderr；`--json` 之类不存在的选项不要凭空加。`output` 的字符串 vs JSON 分支、`indent=2`、中文不转义需保持。
3. **契约文案**：`错误: ` 前缀、`已取消。`、`无效的运行 ID`、`--position 格式为 ...`、`请输入 JSON，例如 ...`、`模型输出未完整结束（截断或连接中断），草稿未发布` 等是用户可见/测试可见文本；集中到错误常量表并用 golden 测试，避免散落 `anyhow!` 文案漂移。
4. **裸命令、TTY 与管道**：空 argv 默认 `chat`；`chat` 在 TTY 且非 `--plain` 才进 TUI，管道强制行模式；EOF 退出 0；`/exit`、`/quit`、`/new`、`/portfolio`、`/context`、`/state`、`/memory`、`/approve`、`/reject`、`/thinking`、`/open`、`/resume` 等交互命令的语义见 [cli.py:131-158, 321-392](../../src/qagent/cli.py)；Rust 若先用 `--plain` 等价实现，先保证管道/脚本兼容，再迁 TUI。
5. **配置**：保留逐字段 env 优先/配置文件补缺/默认值/别名/`source` 报告；不要自动回退其他供应商；校验 URL（HTTPS 或字面回环 HTTP、禁止内嵌凭据/query/fragment）；`QAGENT_HOME` 展开 `~` 并 resolve；`QAGENT_CONFIG` 在 Python 中不展开 `~`，若 Rust 改成展开属于行为改进，需记录。
6. **密钥**：不打印、不落盘、不进报告/SQLite/临时文件；`doctor` 离线不创建客户端；`clean` 在写入报告、事件、工具结果、导出前统一执行；流式预览单独做跨 chunk 扣留。注意 `clean` 会把当前 key 的**明文**在 JSON 文本中替换；若未来 `Redactor` 采用结构化遍历，需覆盖嵌套字符串与键名（现有实现连键名/任意字符串值都替换），并对 `sk-` 规则保持兜底。

### 4.7 流式、取消、超时与并发

1. **草稿不落盘**：流式内容是未校验草稿；只在 `finish_reason` 合法后组装最终消息；断流/截断不得标 `completed`，也不得发布草稿（[agent.py:424-427](../../src/qagent/agent.py)；[docs/DEVELOPMENT.md:54](../../docs/DEVELOPMENT.md)）。
2. **取消保留已完成工作**：取消不是回滚已提交工具结果/已执行 paper/episode 步骤；它停止后续模型/工具，把 `status` 设为 `cancelled`（若已有失败/未完成则相应为 partial），保存 report/run 状态，CLI 返回 130。对 paper/episode，一旦 `step_session`/`decide_episode` 已持久化就是已推进，后续模型解释失败也不得重做该日（[paper_runner.py:27-40](../../src/qagent/paper_runner.py)；[episode_runner.py:37-52](../../src/qagent/episode_runner.py)）。
3. **预算**：模型 12 次、工具 24 次、实验 12 次，失败/被拒绝调用也计数；上下文 160,000 **字符**；单工具结果/参数 16,000 字符；流式拼接总量 160,000 字符；`MAX_TOOL_CALLS` 与工具数限制在流式拼装中也要拦截。
4. **工具缓存**：按规范化名称+参数缓存成功/失败结果；同一失败不重复打外部 provider；`update_working_state` 为支持 A→B→A 绕过普通缓存。Rust 需对序列化后的参数做稳定键（排序、规范化）。
5. **不自动重试**：外部 provider（行情/新闻/模型）失败不重试、不编造；`max_retries=0`。超时/连接错误归为失败/partial，保留已完成结果；显式确认并固定 HTTP 客户端的重试/连接池行为，保持 no-retry 语义（版本行为本次未核实）。
6. **阻塞操作**：SQLite、文件锁、PDF/行情解析不应阻塞异步 executor 的 worker；用 `spawn_blocking`/独立线程。取消后不要等待无限阻塞的任务才返回（Python 的 `join(30s)` 也是有限等待）；提供超时与丢弃策略并明确记录“后台线程可能继续到自然完成”。
7. **并发与 UI**：TUI 的 Esc/取消、流式事件、工具卡片与保存是跨线程的；Rust 版如保留终端 UI，建议引擎在工作线程运行，通过有界/可合并通道发事件（对应 50ms 合并），UI 线程不直接访问 `Store`；退出前等待保存完成并保证状态文件/ SQLite 不丢。

## 5. 黄金向量与测试策略

### 5.1 先固化跨语言黄金向量（建议放 `rust/tests/golden/`，由 Python 现有实现一次性生成并提交）

至少覆盖：

1. **规范化 JSON / 哈希**：含中文、控制字符（`\n\t\x01`）、`0.495`、`1.0`、`0.0005`、`1e-05`、`1e-07`、`1e+16`、`-0.0`、`0.30000000000000004`、整数与布尔、空对象/数组；对应 `plan_id`、`snapshot_id`、paper state `snapshot_id` 与完整 state 文件字节。
2. **时间格式**：UTC 记录时间（含/不含微秒）、`+08:00` 市场时间、`fromisoformat` 接受/拒绝样例、`23:59:59.999999+08:00` 截止、`15:00` 当日收盘、`valid_until` 边界；以及 jiff 格式化后再解析的往返。
3. **Decimal/格式**：论文中所有舍入样例：`_fee`（最小费用 5 元、费率 5bp、0.01 向上取整）、`ROUND_DOWN` 份额到 1e-12、整数手数、现金不足二分、跳空部分成交；报告 `49.5%`、`5`、`5.5`、`+400`、`-155`、`10.00`。
4. **交易日历/周规则**：一组含跨年、长假的合成日历，输出 `weekly_schedule` 与 `episode._baseline` 的周判断；与行情校验失败样例。
5. **格式/状态**：paper `_public` 与 episode `_observe` 的 JSON 字段集合/类型；SQLite 中 `snapshot` 原始文本、`result/params` 文本；`memory` 导出 Markdown/JSON 的键顺序与换行。
6. **错误文案**：所有用户可见中文错误、paper/episode 英文错误、CLI `错误:`/`已取消。`、退出码表。
7. **脱敏**：key 完整出现、跨 chunk 切分、`sk-` 规则、飞书 secret、报告/导出/事件/SQLite 全路径无明文。

> 注：生成黄金向量需要 Python 3.12 环境与现有依赖；测试运行时只读取提交的 fixture，不依赖 Python。

### 5.2 Rust 测试层次

- **纯单元测试（无网络、无 TUI）**：`Decimal`/费用/份额/现金约束；JSON 规范化与反规范化；时间解析/格式化；周规则；schema 校验与长度预算（字符 vs 字节）；脱敏；误差字典。
- **SQLite**：内存库或 `tempfile::tempdir()`；覆盖迁移（旧 `memories` 无 `category`）、事务回滚（触发器模拟失败）、幂等批准、已拒绝不可批准、FK、重叠检测、快照哈希校验、重启重连持久性、失败实验保留。与旧 Python 生成的 `research.db` 兼容 fixture 做只读/读写测试。
- **文件状态与并发**：`Barrier` 双线程 paper 两次推进、episode 同 observation 仅一次推进；`os.replace` 等价失败注入（可注入 `persist`/rename 失败）后重启验证旧状态与无 `.tmp`；锁超时测试（缩短 deadline 或持锁不释放）；路径穿越/符号链接/非法 ID/超 50MB 损坏文件；不可读状态不泄露未来价。
- **导出**：memory/paper/episode 导出与解析后值比较、临时文件清理、导出失败可重试且 SQLite 不受损、篡改导出不影响恢复。
- **CLI（建议 `assert_cmd` + `tempfile`，版本未核实）**：子命令 help/解析错误退出码；裸命令默认 chat 且无 TTY 行模式；`ask/plan/allocation/review/paper/episode` 业务失败退出 1 并写 run 记录；`--portfolio`/`--position` 错误在应用层；`doctor` 离线不调用客户端且不打印 key；取消返回 130；stdout/stderr 分离；报告与导出路径。
- **Agent 流式/取消**：用 mock transport 推送合成 chunk（含分片 tool_calls、usage、非 `stop` finish、超长输出、取消）；验证 50ms 合并（可注入时钟）、草稿不发布、断流 partial、取消保留已完成工具方案；不把合成测试称为真实 API 验证。
- **锁/并发跨进程**：至少一条 spawn 子进程的集成测试验证 OS 级锁互斥（Python 测试只覆盖线程；Rust 可直接起子进程），并验证 Unix/Windows 行为差异的已知限制。
- **只读/无网络默认**：CI 默认离线；真实行情/模型探测严格 opt-in、单独记录；不把合成数据收益/质量当真实能力（沿用 [docs/DEVELOPMENT.md:86](../../docs/DEVELOPMENT.md)）。
- **属性测试**：对 Decimal 现金守恒（非负、先卖后买、份额守恒）、JSON canonicalizer 幂等、日期-around-trip；随机种子固定并记录。

## 6. 推荐依赖分层

```text
qagent-core（同步、无 tokio、无 clap、无 reqwest）
  ├─ domain：Decimal 金额/份额、时间、交易规则、错误类型（thiserror）、脱敏 Redactor、规范化 JSON/哈希
  ├─ rusqlite（bundled）、sha2、uuid(v4)、rust_decimal、jiff、serde/serde_json、thiserror
  └─ 不依赖：tokio、clap、reqwest、keyring、TUI

qagent-store / qagent-files（若拆 crate；也可并入 core）
  ├─ rusqlite、fs4(sync)、tempfile、serde_json、sha2、thiserror
  └─ paper/episode 状态锁、原子写、导出；不感知模型与网络

qagent-engine（bounded agent 循环，同步接口）
  ├─ core + 模型/工具 trait（transport 抽象）
  ├─ 可注入时钟、取消回调、进度回调、数据源/模型客户端 trait
  └─ 仅 std/anyhow 可选；不依赖具体 HTTP 实现

qagent-transport（CLI/传输层，异步或同步适配）
  ├─ tokio、reqwest（rustls、json、stream-once-verified）、tokio-util（CancellationToken）
  ├─ OpenAI Chat Completions 兼容客户端、SSE 解析、超时/取消、工具调用
  └─ 数据源 HTTP 适配器（AKShare/Tencent 接口若 Rust 化，另行评估）

qagent-cli（二进制 qagent）
  ├─ clap(derive)、tokio、anyhow、qagent-engine/transport/store/core
  ├─ 配置解析（env + 只读 config 文件）、doctor、子命令分发、Markdown 报告、退出码
  ├─ keyring（可选 feature，默认关闭；不进入 core）
  └─ TUI/行模式/飞书适配（若保留，置于上层或独立 crate）
```

- **共享核心**只放：领域模型、Decimal/时间/规则、SQLite 存储、文件锁/状态、导出、错误与脱敏、canonical JSON。核心必须是确定性、可离线测试、无运行时全局配置。
- **只在 CLI/传输层**：tokio/reqwest/SSE、clap、anyhow、keyring、终端/TUI、环境变量解析、网络数据源。核心通过 trait 接收“现在时间、取消检查、进度、模型/数据适配器”，测试用假实现注入（对应 Python 的 `now=`/patch/`FakeClient`）。
- **`keyring` 与 `zeroize`**：默认不进依赖树；若做，作为 CLI 的显式 opt-in feature，配置读取接口抽象在 core 之外。
- 建议 workspace：`crates/qagent-core`、`crates/qagent-store`（可选）、`crates/qagent-engine`、`crates/qagent-transport`、`crates/qagent-cli`；测试 fixture 放 `rust/tests/golden` 或各 crate `tests/`。不要为“以后可能用”提前引入 async 到核心。

## 7. 本次未核实 / 需在实现前补齐的点

1. `serde_json`/`zmij` 的浮点与字符串转义逐字节行为；与 Python `json.dumps(sort_keys=True, ensure_ascii=False, separators=(",", ":"), allow_nan=False)` 的哈希兼容性（需黄金向量实测）。
2. `rust_decimal` 的 `from_f64*` 与 Python `Decimal(str(float))` 等价性；`round_dp_with_strategy` 与 `quantize` 在 scale/尾随零上的差异；96 位精度在极端价格/资金下的边界。
3. `jiff` 的精确格式化选项、微秒/纳秒截断、从 RFC3339 接受范围；`serde` 特性名；`Asia/Shanghai` 与固定 `+08:00` 的取舍对旧数据字符串的影响。
4. `rusqlite` 0.44 在 Windows（MSVC）`bundled` 的实际编译与 CI 环境；`ffi-sqlite-wasm-rs` 默认特性的实际影响；`TransactionBehavior::Immediate` 下与 `busy_timeout` 的交互。
5. `fs4` 1.1.1 的准确 API 路径/方法名、`try_lock_exclusive` 在 Windows 同进程多线程的行为；`tempfile`/`std::fs::rename` 在 Windows 覆盖已存在目标的语义；原子替换被其他句柄打开时的错误与重试。
6. `clap` 4.6.10 的精确错误文案/退出码与 `allow_negative_numbers` 行为；`--help` 中文输出；`derive` 特性细节。
7. `reqwest` 0.13.5 的流式读取 feature 名与 SSE 支持方式、总超时 vs 空闲超时语义；Python OpenAI SDK `timeout=45` 的精确计时模型；取消/丢弃 future 时连接关闭行为。
8. `keyring` 4.2.0 的 `v1`/store crate 特性组合、三平台可用性；`zeroize`/`secrecy`、`sha2`、`rand`/`getrandom`、`home`/`dirs` 的版本与特性。
9. 时间解析差异：Python 3.12 `datetime.fromisoformat` 对 >6 位小数、周日期、紧凑格式的接受范围；`date.fromisoformat` 在 `store.record_experiment` 中的宽松形式是否已存在于旧数据。
10. 未运行 `cargo build/test`（本次仅做依赖与语义调研，未在本机编译验证）；所有版本均以实际 `Cargo.lock` 为准。

## 8. 参考链接

- 源码与测试：`src/qagent/{store,memory,planning,paper,episode,paper_runner,episode_runner,agent,cli,data,strategy,feishu}.py`、`tests/test_{store,cli,planning,paper,episode,memory,agent,paper_cli,episode_runner}.py`、`docs/DEVELOPMENT.md`。
- crates.io / docs.rs（2026-12-19 访问）：
  - rusqlite：<https://crates.io/api/v1/crates/rusqlite>、<https://docs.rs/crate/rusqlite/latest>
  - serde / serde_json：<https://docs.rs/crate/serde/latest>、<https://docs.rs/crate/serde_json/latest>、<https://docs.rs/serde_json/latest/serde_json/struct.Map.html>
  - rust_decimal：<https://docs.rs/crate/rust_decimal/latest>、<https://docs.rs/rust_decimal/latest/rust_decimal/enum.RoundingStrategy.html>
  - jiff：<https://docs.rs/crate/jiff/latest>
  - chrono（弃用标注）：<https://docs.rs/crate/chrono/latest>
  - clap：<https://docs.rs/crate/clap/latest>
  - tokio / reqwest / tokio-util：<https://docs.rs/crate/tokio/latest>、<https://docs.rs/crate/reqwest/latest>、<https://docs.rs/crate/tokio-util/latest>
  - keyring：<https://docs.rs/crate/keyring/latest>
  - fs4 / fs2：<https://docs.rs/crate/fs4/latest>、<https://docs.rs/crate/fs2/latest>
  - tempfile：<https://docs.rs/crate/tempfile/latest>
  - thiserror / anyhow：<https://docs.rs/crate/thiserror/latest>、<https://docs.rs/crate/anyhow/latest>
  - uuid：<https://docs.rs/crate/uuid/latest>
