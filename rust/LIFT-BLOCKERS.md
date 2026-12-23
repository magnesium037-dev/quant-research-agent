# qagent 距离 `app lift` / 纯 Rust 还差什么

> 注：本文件是 2026-12-22 的快照（当时 63 cases / 687 block）。之后 case 已到 203、proposed bindings 到 227、第六次模拟残余 203；最新数字与剩余项以 `HANDOFF.md`、`MAP.md`、`OBLIGATIONS-REACHABILITY.md` 为准。

日期：2026-12-22（只读分析；未改源码、tests、录制；未 commit/push）。
范围：qagent CLI (`src/qagent`、`scripts/` 仅作对照) 的纯 Rust 交付；TUI、Feishu、简历脚本、`check_expert_paper.py`、`run_episode_pilot.py`、Node/npm 启动器按 `rust/DECISIONS.md` ADR-001 与 `rust/MAP.md` 不移植，旧 Python 留档。

本次实测（2026-12-22，只读命令）：

- `rust-anything obligations <repo> --check`（exe 直接调用，PATH 前置 `F:\环境\rust\cargo\bin`，清代理）：
  **687 项 block `app lift`** = **681 uncovered** + **6 个 ledger 无法证明完整的 family**；
  `waived: []`、`attested: []`，`rust/` 下尚无 `obligations-decisions.toml` / `obligations-bindings.toml` / `obligations-fallbacks.jsonl`。
- `rust-anything app replay <repo> --build rust\app\target\debug\qagent.exe`：
  **63/63 cases passed，fallback 0.0%（0/63）**（`rust/app-cases/replay-report.md` 已由该命令刷新；未改任何 case/录制）。
- 参考：`rust/HANDOFF.md` 记录的 `rust/app` cargo test **53 passed**、clippy/fmt 干净；`trajectory` 最新 gate passed 338/338（未 wire）；`qagent-episode` 445/445；`qagent-agent` 159/159；`qagent-paper` 332/332 但 REVIEW-2 F1–F4 未修；`qagent-llm` 545/545 缺 REVIEW-3。本次未重跑这些测试。

---

## 1. 当前 Python fallback 清单（命令 / 参数形态）

机制：`rust/app/src/main.rs` 先让 `clap` `try_get_matches_from`；解析失败或 `units::dispatch` 返回 `None` 时走 `original::run(argv[1..])`，即原样启动 `python scripts/record_original.py <argv>` 并透传 stdout/stderr/退出码（每调用记一条 fallback，`RUST_ANYTHING_FALLBACK_LOG` 可审计）。`RUST_ANYTHING_MODE=old` 强制全走原实现；`RUST_ANYTHING_MODE=new`（或未设）才启用 Rust。`units::dispatch` 未认领任何形态即回退：**未认领的 argparse 形态、help、错误文本与退出码 2 目前全部由 Python 提供**。

| 命令 | Rust 已认领形态（`units/*.rs`） | 仍回退到 Python 的形态 |
|---|---|---|
| （无子命令 / 根） | 无（`ROOT="qagent"` 无 parser 认领） | 裸 `qagent`（原实现等价 `qagent chat`：TTY→Textual TUI，非 TTY→plain 循环）；`qagent --help/-h`；`--version`；未知子命令；任何根级/子命令级未知或缩写选项、`--`、非 UTF-8 argv；clap 解析失败的所有形态 |
| `ask` | `ask <question>` + 可重复 `--file VALUE`、`--no-thinking`、`--portfolio VALUE`（空格/`=`，值不得像选项；无 `--`/缩写/help/额外位置参数） | `ask` 缺 question、多个位置参数、`--unknown`、`--plain`、`--help/-h`、`--`、缩写如 `--port`、`-q`、非 UTF-8、`--file` 缺值或值以 `-` 开头等（`ask.rs` 单测列明） |
| `chat` | **仅 `chat --plain`** + `--file/--no-thinking/--portfolio` 的规范形态 | **`chat` 不带 `--plain`（一律回退）**：TTY+TTY → `from .tui import ResearchApp` 启动 Textual TUI；管道/非 TTY → 原实现走 plain 循环；`chat --plain extra/--/--unknown/--file 缺值/缩写/--help` 等 |
| `doctor` | 仅无参数 `doctor`（离线报告，`qagent_llm::model_config`） | **`doctor --online`（真实能力探测）**；`--help`、未知/缩写选项、多余参数 |
| `allocation` | 仅无参数 `allocation`（`plan::parse`） | `--help`、任何选项/位置参数、`--` 等 |
| `plan` | `--cash`（必填）、可重复 `--position CODE:QUANTITY:AVAILABLE`、`--fee-bps`、`--min-fee`（规范空格/`=`、负数字面量） | `--help`、未知/缩写选项、`--`、缺 `--cash`、额外位置参数、非 ASCII/带空白/下划线的 Python int/float、非有限独立 token（如 `-inf`）、非 UTF-8、`--position` 非 3 段等 |
| `review` | 仅 `review <id>` | `--help`、选项、多余/缺失位置参数、`-` 开头 id、`--`、非 UTF-8 |
| `backtest` | `--symbols`（单个值，空格/`=`）、`--start`、`--end`、`--lookback 20\|60\|120`、`--top-k 1\|2`、`--rebalance daily\|weekly`、`--initial-cash`（Rust f64 可解析形态） | 多值 `--symbols a b`（`nargs="+"` 完整形态）、`--symbols` 遇 `-` token、`--help`、缩写/未知、`--`、非 UTF-8、选项式独立值（除 `-\d+(\.\d+)?`）、Python 特有 int/float 文本（下划线/空白/非 ASCII 数字）、choices 外整数、非有限独立值等 |
| `paper` | `list`、`status ID`、`export ID [--limit 规范 int]`、`create --start --end [--initial-cash float] [--source akshare\|tencent]`、`step ID --action execute\|hold --summary TEXT`（规范形态） | **`paper run ID [--steps N]`（agent 驱动，永不认领）**；裸 `paper`（argparse 错误）；`--help`、未知/缩写、`--`、缺/多参数、非法 choice、非规范 int（`1_0`/溢出）、选项式值、非 UTF-8、非有限 `--initial-cash` 等；store 打开失败的 `sqlite3.*` 错误类映射边界 |
| `episode` | `create`（`--start/--end/--event/--hypothesis` 必填 + `--symbols/--initial-cash/--source/--source-packet`）、`status ID`、`export ID`、`assess ID`、`run ID [--steps N] [--stream] [--continue-after-partial]`（规范形态） | 裸 `episode`/缺 action、缺/多参数、`--help`、未知/缩写、`--`、非法 choice、`--steps` 非规范 int、`--stream=1`、选项式值、非 UTF-8；`create --source-packet` 路径不可解析/不可读/JSON 非法时在 `run` 内**动态返回 None 回退**（>2 MB 由 Rust 报 `来源包超过大小上限`）；负向模型路径与 `--stream` 无 app case |
| `memory` | `list`、`pending`、`state ID`、`export ID`、`add TEXT [--category 6 值]`、`edit ID TEXT`、`delete/approve/reject ID` 的规范形态 | 裸 `memory`、缺/多参数、`--help`、未知/缩写、`--`、非法 category、非规范/`-` 开头 id、非 UTF-8 等；`add`/`edit` 成功路径无 app case |
| `runs` | `runs list`、`runs show ID` 规范形态 | 裸 `runs`、缺/多参数、`--help`、未知/缩写、`--`、非 UTF-8 等；裸 `runs` 无 case |
| 全局/非命令 | — | 未移植功能：Textual TUI（`tui.py`）、Feishu 通道（`feishu.py`，无 CLI 子命令，env `FEISHU_APP_ID/SECRET`）、简历脚本/`resume_*`、`scripts/check_expert_paper.py`、`scripts/run_episode_pilot.py`、Node/npm 启动器（`bin/bootstrap.cjs`、`bin/qagent.cjs` 等）。纯 Rust 二进制下这些脚本/启动器不出现在 `qagent` CLI 中；TUI 的入口是 `chat` 无 `--plain` + TTY；`doctor --online`、`paper run` 是仍在 CLI 中的未移植行为 |

补充：`episode` 的 `assess` 目前走 `qagent-episode` 内嵌的 trajectory 子集（`rust/qagent-episode`），`rust/trajectory` gate 已过但未 wire；二者关系需在 lift 前定案（见 §3）。

---

## 2. `obligations --check` 的 687 个 blocker：分类、数量与关闭方式

原始输出（`--json` 汇总）：

- `blocking.uncovered`：681；`blocking.fallbacks`：0；`blocking.wildcards`：[]；`waived`：[]；`attested`：[]。
- 已枚举 obligation 共 **743**（export 266、command 23、flag 66、env 14、error-path 374），其中 62 条已被 case 读到，**681 条未覆盖**：
  **error-path 350、export 249、flag 66、command 8、env 8**。
- 另 **6 个 family blocker**：`export` partial（266 listed / 1 unlisted）、`command` partial（23/13）、`flag` partial（66/13）、`route` unknown（0 listed / 7 unlisted）、`env` partial（14/20）、`error-path` partial（374/1）。unlisted 原因均为扫描器读不了 4 个 JS/Node 文件（首指 `bin/bootstrap.cjs:1`，另含 `bin/qagent.cjs`、`tests/npm-bootstrap.test.cjs` 等）。`route` family 0 listed、7 unlisted：qagent 是 CLI，无 HTTP route；来源应是 Node launcher/前端工具链。

未覆盖项按“是否在用户确认范围内”（ADR-001/MAP 排除项 vs qagent 源码）拆分：

| family | in-scope（qagent 模块） | out-of-scope（已确认不移植） | 主要来源（out-of-scope） |
|---|---:|---:|---|
| export | 172 | 77 | `tui.py` 42、`feishu.py` 10、`scripts/` 25（run_episode_pilot 15、check_expert_paper 7、record_original 1、app_db_* 2） |
| error-path | 320 | 30 | `scripts/` 28（run_episode_pilot 16、record_original 9、check_expert 2、app_db_reset 1）、`feishu.py` 2 |
| flag | 50 | 16 | `scripts/check_expert_paper.py` 6、`scripts/run_episode_pilot.py` 10 |
| command | 8 | 0 | — |
| env | 5 | 3 | `FEISHU_APP_ID`、`FEISHU_APP_SECRET`、`QAGENT_GATEWAY_STATE`（仅 `run_episode_pilot.py` 使用） |
| **合计** | **555** | **126** | 另 6 family blocker 与 `bin/*.cjs`/`bin/bootstrap.cjs` 有关 |

In-scope 172 exports 的形态（按源码定义粗分）：约 **76 个函数、70 个模块常量/别名、26 个类/其他**（如 `agent.py` 的 `clean`/`dispatch`/`run_research`、`store.py` 的 `Store`、`data.py` 适配器、`expert.py`、`planning.py` 等）。原因是 ADR-007 把 `store/strategy/planning/data/memory/materials/backtest/paper/episode*/agent` 做成**直接 Rust 端口**而非 rust-anything bridged unit，`obligations` 按“Python 模块导出/错误路径/flag/命令/env”记账，不会因 golden 测试存在而自动销账。

按关闭方式分类（列出事实与所需动作，不代为决定；whole-app 规则规定 waiver/attest/绑定都是用户决定）：

### A. 需要补 app case / 录制（或由用户批准的 case 绑定）——主要部分

- **command 8（全部 in-scope）**：
  - `memory add`（无 case 运行成功路径）、`memory edit`（仅 missing 失败 case；且 "records exit code 1" 不被读）、`ask`（现有 `ask-empty-question` 等 exit 1 case "not read"）、`episode`（`assess`/`delete` 是 `for` 循环动态加的子命令，扫描器不认，已有 assess 5 case、delete 2 case 未被读）、`memory`（approve/delete 等 missing exit 1 未被读）、`paper`、`paper run`、`runs`（无 recorded case 运行裸命令/相应形态）。
  - 关闭：补 exit 0 的对应命令 case（`memory add`/`edit` 成功、`runs`/`paper` 规范子命令或 argparse 错误形态、case 录到扫描器能识别的形状），或对已存在但扫描器不读的 case 用用户批准的 `[[bind]]`（`cases` 引用 `cli:<name>` + `reason`）；`paper run` 需先完成实现后才能加 case。
- **flag 50（qagent 的 argparse 声明，含 12 个位置参数元变量如 `ask/<question>`、`episode/<id>`、`paper status/<id>`）**：条目 note 均为“flag declaration is not read（`bin/bootstrap.cjs` 等 4 个 JS 文件不可读）：bind a case”。现有 63 个 app case 已实际经过大量 flag（`--cash/--position/--fee-bps/--min-fee/--symbols/--start/--end/--lookback/--top-k/--rebalance/--initial-cash/--source/--steps/--summary/--action/--limit/--category/--plain/--file/--no-thinking/--portfolio/--source-packet` 等），但需要按 flag 逐条绑定或补 case；目前没有 case 覆盖的：`doctor --online`、`paper run --steps`、`episode run --stream`、`--continue-after-partial`、部分错误形态等。`--help/-h` 不在声明 flag 列表内，但仍属于 §1 的回退面。
- **error-path 320（in-scope）**：分布 `episode.py` 77、`agent.py` 47、`paper.py` 35、`expert.py` 26、`data.py` 25、`materials.py` 25、`store.py` 18、`episode_runtime.py` 12、`backtest.py` 9、`cli.py` 9、`planning.py` 8、`strategy.py` 8、`paper_data.py` 7、`memory.py` 6、`trajectory.py` 5、`episode_runner.py` 1、`paper_runner.py` 1、`__main__.py` 1、`feishu.py` 2（已列 out-of-scope）。每条在 JSON 里有 `candidate`（如 `{"fn":"client_from_env","args":["<input that reaches: ...>"]}`）。一部分已有 golden/app case 实际走到（可绑定，需逐条核对 case 名与 reason），一部分是库级/进程内不可达（如 `tui`/signal/`KeyboardInterrupt`、仅在类/回调内抛出的错误、被上层校验提前拦截的 raise），还有一部分需要新的 CLI app case 或产线负向 case（`episode run` 负向、`paper` 错误类、`data` 网络/解析错误经 fixture transport 注入等）。
- **export 172（in-scope）**：76 个函数/26 个类与其他可用 `app` case 绑定、bridge 成 unit（`app wire`/unit gate）或补直接端口差分；70 个模块常量/别名（如 `agent.py` 的 `MODEL_ALIASES`/`TOOLS`/`SOURCES`、`store.py` 的 schema/常量、`cli.py` 的 `parser` 内部名）通常不是独立行为，需要用户决定逐项 waiver 或绑定（若计划把 `trajectory`/`qagent-*` 作为 drop-in shadow 公共 API，则需按导出面全量处理，而不是只按 CLI 行为）。
- **env 5（in-scope）**：`HOME`、`TEMP`、`TMP`、`TMPDIR`、`USERPROFILE`。这些是 Python `pathlib`/`tempfile`/`Path.home()` 的平台环境；当前 case 统一用 `QAGENT_HOME`。可补 env case（验证 `QAGENT_HOME` 未设时的默认 home/临时目录行为），或由用户决定以平台环境噪声豁免（Rust 标准库路径解析与 Python 不完全同源，不能假装已测）。
- 可补充的 case 素材：现有 63 个 app case（`rust/app-cases/`）+ 各 crate 的 golden/integration 测试（plan 38、backtest 19、paper 23、episode 15、agent 20、memory 51、store 等）。`app-cases` 录制脚本 `scripts/record_original.py` 已支持 fixture/DB effects/normalizers；新增 case 必须按 staging 流程录制并保持已有 case 字节不变，不能改已有录制来变绿。

### B. 需要 unit gate / 复审 / 实现（不是 case 或 waiver 能关的）

- `rust/trajectory`：unit gate 已 passed（338/338、coverage 365/365、held-out 109、REVIEW-2 N1/N2/N9 已修；N4–N8 非 JSON 类型记录为边界），但 **未 wire**；需要独立复审接受（或用户对非 JSON 契约的决策）+ 决定是否替换 `qagent-episode` 内嵌 trajectory 子集后再 wire。gate 本身无剩余工作。
- `rust/expert`：bridge crate **gate 失败**（size 4.1x + runtime asset/data 检查），**未 wire**；`expert.py` 在 qagent 范围内（`agent.py` 框架/专家工具使用），若纯 Rust 需该能力则必须缩体重写/使用 crate 达到 gate，或用户决定 `[[size]]`/范围调整（不接受默认放宽）。粗估 0.5–1 人日 + 复审。`rust/planning` bridge gate 失败但已被直接端口 `qagent-planning` 取代并接入 `allocation/plan/review`；`rust/strategy` gate passed、`qagent-core` 已在用；这两个桥接 crate 应在 lift 前明确归档/删除或说明不再作为 unit，避免"unit gate"口径含混。
- 直接端口 crate 无 rust-anything gate，其验收是 cargo tests + golden/differential + 独立复审；当前未清的验收债：`qagent-paper` REVIEW-2 **F1–F4**（P1：裸 NaN/Infinity token、in-band 哨兵、`Dec::add_window` 大指数差、runner 短路求值；MAP 要求修完前不把 paper 模式接默认）、`qagent-llm` 缺 REVIEW-3、`qagent-data` D15/DailyFrame/格式推断残余、`qagent-agent`/`qagent-episode` REVIEW 残余（`episode` 已有 445/445 与 e2e 2 tests，N4/N5–N10 未处理）、`qagent-backtest`/`qagent-materials`/`qagent-memory` 复审缺失/残余。它们不直接出现在 `obligations --check`，但决定能否诚实声明"每个 unit 等价"。

### C. 只能由用户 waiver / attest / 契约决定（列出，不代为绕过）

- **126 个 out-of-scope uncovered**：`tui.py` 42 exports；`feishu.py` 10 exports + 2 errors；`scripts/` 25 exports + 28 errors + 16 flags；`FEISHU_APP_ID`/`FEISHU_APP_SECRET`/`QAGENT_GATEWAY_STATE` 3 env。用户已确认不移植这些文件；`obligations --check` 仍把它们记为 blocker，需要用户按 ADR-001 决定 waiver 或 attest（或把不移植项从 obligation 范围正式排除），不能由实现方自行 waive。
- **6 个 family blocker**（partial/unknown）：4 个 JS/Node 文件不可读导致 `export/command/flag/route/env/error-path` 的 unlisted 站点（command +13、flag +13、env +20、route +7、export +1、error-path +1）。其中 Node/npm 启动器按 ADR-001 不移植；`route` 无对应 CLI 路由；需要用户 attest family 完整性或明确范围排除。
- **70 个模块常量/别名 + 不可达 error-path + 平台 env**：按 CLI 行为验收可考虑 waiver，但这是用户的逐项决定；若要求 shadow/drop-in API 等价则必须绑定/实现。不要用 `*` 模式批量掩盖未展示项。
- **expert gate 的 size/runtime 例外**（若存在）也是用户决定；`trajectory` 非 JSON 边界（N4–N8）、`qagent-paper` 已知差异、`qagent-data`/`qagent-llm` 已知差异若保留，须用户逐项同意并写入相应 `known-diffs.jsonl`/ADR/契约，不能由实现方放宽。
- **行为契约决定**（见 §4）：TUI 入口、`--help`/argparse 错误文本是否逐字节兼容、`doctor` 报告里的 `python` 字段、`doctor --online` 是否要求——都会改变需要实现的范围与义务口径。

---

## 3. 达到 `app lift` 的最小工作列表（粗估）

前提（whole-app 规则）：fallback rate 为 0、每个 bridged unit gate 通过、`obligations --check` 无 blocker、app lift 清单（assets/targets/测试/cutover）通过；`app lift` 会删除 fallback 与 kill switch、把 unit crate 改为纯库并由 `rust/app` 直接调用。

优先级 P0（不完成就无法 lift）：

1. **关闭 687 obligations（或取得用户对其中不可关闭项的正式 waiver/attest）** — 约 **3–6 人日 + 用户评审周期**。
   依据：681 uncovered 中 in-scope 555（export 172、error-path 320、flag 50、command 8、env 5）+ out-of-scope 126 + 6 family。动作：先跑 `obligations <repo> --evidence`/`--json` 导出候选清单 → 用户逐项决定 bind/waive/attest → 绑定现有 63 个 app case（及可映射的 golden？绑定只认 app-case/unit 引用，golden 需转成 app case 或另建）→ 为无 case 的 command/flag/error/export 新增 app case 并录制（估计 50–120 个新 case；`paper run`/`doctor --online` 的 case 待实现后补）→ 清理 family 未枚举项。绑定/豁免均需用户明确批准，本报告不代为选择。
2. **移除剩余 Python fallback 形态并定义纯 Rust 行为** — 约 **4–7 人日**（不含可选的完整 argparse 逐字节兼容则 1–2 人日）。
   - `chat` 无 `--plain`：非 TTY 直接进入 Rust plain 循环（约 0.5 人日，复用 `ask.rs` plain 循环）；TTY + 无 `--plain` 的 TUI 入口按 §4 决策实现显式拒绝或切 plain。
   - `paper run`：先修 `qagent-paper` REVIEW-2 F1–F4（约 1–1.5 人日 + 复审），再接 `paper::run` 的 agent runner/`--steps 1..150`/状态与导出、app case（约 0.5–1 人日）。
   - `doctor --online`：实现/接线 `probe_tools` 在线探测与输出/退出码（约 0.5–1 人日；真实模型在线探测需用户授权，约 0.5 人日验证）。
   - argparse 未认领形态：`--help/-h`（根+全部子命令）、未知/缩写选项、非法 choice/int/float、缺/多余位置参数、`--`、非 UTF-8、`-inf` 等独立 token、`--symbols` 多值、`--source-packet` 不可读/非法 JSON 等。建议把原始 argparse 的 help/usage/error stdout/stderr/exit 2 录成 golden，再在 Rust 中按命令声明生成同字节文本（约 2–4 人日；最小实现 = 规范形态全部 claim + 静态 help + 常见错误 exit 2，约 1–2 人日，残余边缘形态由用户决定是否要求逐字节）。
3. **episode 负向与残余** — 约 **1–2 人日**：补 app 级负向 case（复盘未提交、零步决策、review 轮、`--continue-after-partial`）、`episode run --stream` 离线 case、`create --source-packet` 失败文本；处理 `qagent-episode` REVIEW-3 剩余 N4/N5–N10（含 110k 上限/时间戳/错误类/资源布局）；确保 `--source-packet` 的 `FileNotFoundError`/`JSONDecodeError` 文本与 Python 一致或由用户接受差异。
4. **lift 机械验收与打包** — 约 **1–2 人日**：`load_default_protocol`/技能/资料资产在 repo 布局之外的 release 定位（当前依赖 repo/debug 资源布局，REVIEW-3 N10）；Windows x64 release 构建与安装位置验证；替换 Node/npm 启动器为原生二进制/安装包（ADR-001/004）；对 `rust/app` 及所有在用 crate 跑 fmt/clippy `-D warnings`/`cargo test`/app golden；在副本上 dry-run `app lift`，确认 fallback/kill switch 删除后 `app replay`（纯二进制）100%，`obligations --check` 清零；最后按 `DECISIONS.md` 的 checkpoint 由用户决定 cutover。

优先级 P1（决定能否"诚实声明等价"，可与 P0 并行但需在 lift/交付前闭环）：

5. **unit/复审闭环** — 约 **2–4 人日**：`expert` gate（0.5–1 人日）与是否 wire；`trajectory` 独立复审接受与 wire/去重（0.5 人日）；`qagent-paper` REVIEW-2 F1–F4（已在 §3.2 计入）；`qagent-llm` REVIEW-3；`qagent-data` D15/DailyFrame/格式推断；`qagent-agent`/`qagent-episode` REVIEW 残余、真实 paper/episode 适配器与 `client.close()`、资产路径；`qagent-paper` 真实数据/状态互操作边界；清点 `rust/planning`/`rust/strategy` 桥接 crate 的去留与口径。
6. **可选 live 验证**（用户 opt-in，约 1–2 人日）：真实 AKShare/Tencent 行情/日历、真实 OpenAI-compatible 模型与 SSE、`doctor --online`、网络代理/TLS/证书库；租户/真实账号数据须脱敏，不在离线 gate 内。

粗结论：**工程侧约 9–16 人日（单人 2–3 周），加上用户逐项 decisions（binding/waive/attest、TUI/help 契约、是否接受已知差异）的评审周期**；关键路径是 ① obligations 的用户决策与补 case，② `paper run`（依赖 paper F1–F4）与 argparse/help 兼容，③ 资产打包与纯二进制 lift 验证。最小可行 lift 的"硬"部分集中在 §3.1–3.4；§3.5 的复审债不阻塞机械 lift，但影响"等价"结论的可信度，必须在最终报告里逐项披露或由用户接受。

---

## 4. 已确认不移植功能在纯 Rust 二进制中的合理行为建议

建议原则：**不悄悄改变或假装保留原行为**（ADR-002 要求正常输出/错误文本精确，失败保留原文）；纯 Rust 不再能启动 Python，因此这些入口要么给出明确、稳定的 Rust 原生行为，要么由用户先确认契约。以下为建议，具体需用户确认。

1. **`chat` 无 `--plain`（Textual TUI 不移植）**
   - **非 TTY（stdin/stdout 任一不是终端）**：原实现不启 TUI，直接跑 plain 行循环。纯 Rust 应把"无 `--plain` + 非 TTY"视为 plain 模式并完整复刻（同样提示/命令、`/exit`/EOF 退出 0、错误文本与退出码和不带 `--plain` 的原实现一致）；这保持管道/脚本调用兼容，且不引入 TUI 依赖。
   - **TTY 交互**：原实现启动 Textual `ResearchApp`，该功能明确不移植。不要静默退化成 plain（脚本行为会变）也不要启动 Python。建议显式失败：stderr 输出一条固定说明（如 `错误: 交互式 TUI 未包含在纯 Rust 版本中；请使用 \`qagent chat --plain\` 或管道输入。`）并返回非 0（建议 2，与用法错误一致；或 1，由用户定），同时把该行为与文案写进 ADR/`--help`；若用户更希望无缝体验，可另选"TTY 无 `--plain` 时自动进入 plain 并打印一行提示"，但需明确这是有意的行为差异。
   - `ask`、`chat --plain` 的现有输出/退出码/文件写入保持精确；`doctor` 的 `python` 字段在纯 Rust 下保留原值（当前 `3.12.10`）还是改为说明字段，属于用户契约决定（若保留，须在文档解释其为兼容字段而非运行解释器；若改，需 ADR 记录为有意差异）。
2. **`--help` / `-h` / usage / argparse 错误文本**
   - 原实现由 argparse 在根与每个子命令生成 `usage: qagent ...`、帮助文本（含中文 help 串与子命令列表）和错误行（`error: ...`，exit 2，stderr）。当前 Rust 的 clap 关闭了 help 并从 `try_get_matches_from` 失败直接回退，所以这些全由 Python 输出。
   - 纯 Rust 若要满足 ADR-002 的"错误原文精确"，建议将根与各子命令的 `--help`/usage、以及常见 argparse 错误（缺必填、未知/缩写选项、非法 choice、非法 int/float、多余/缺位置参数、`--` 形态）的原 Python 输出录成 golden（stdout/stderr/exit code），Rust 端用同一份参数声明表生成/查表输出同字节文本；至少 `--help` 每个命令、`--version`（原为未知选项 exit 2，不新增 version 以免改变契约）、裸 `qagent`（见下）要覆盖。若完整 argparse 兼容成本高于收益，用户可批准"Rust 风格 help/错误文案"作为已知差异并写入 ADR/known-diff，但不能未经同意就默认偏离。注意不要在纯 Rust 里保留 `--help` 的 Python 回退。
   - 裸 `qagent`（无 argv）：原实现等价 `qagent chat`。建议保持这一入口语义（非 TTY→plain；TTY→按上条显式拒绝或用户选定的行为），并把原 argparse 对"无子命令"的解析等价性写进契约。
3. **`doctor --online`**：这是仍在 CLI 中的真实功能（能力探测），不宜简单删除。若纯 Rust 需要保留，按 `qagent-llm` 的模型配置/客户端实现探测并逐字节对齐原输出/退出码，在线仅用户开启；若用户决定不移植在线探测，应保留 `--online` 并明确报错（如 `错误: 在线探测未包含在纯 Rust 版本中`，exit 1/2 由用户定），不要静默忽略 flag 或偷偷联网。`doctor` 离线路径保持现状（已 golden）。
4. **`paper run`**：仍在 CLI 中且是产品功能；完成 paper F1–F4 后应实现并接入（非"不移植"），不可删。若因风险暂不发布，应保留 flag 但显式拒绝并说明原因，而不是回退 Python。
5. **Feishu**：无 CLI 子命令；纯 Rust 忽略 `FEISHU_APP_ID`/`FEISHU_APP_SECRET` 即可，不应报错或联网，也不应读取本地 Feishu 状态；文档标明该通道不在纯 Rust 版本中。`QAGENT_GATEWAY_STATE` 仅旧 pilot 脚本使用，纯 Rust 无对应入口。`HOME`/`TEMP`/`TMP`/`TMPDIR`/`USERPROFILE`：Rust 侧按 `QAGENT_HOME`（显式）与平台标准 home/temp 路径工作；若要与 Python 默认 `~/.qagent` 一致，应补 env/默认路径测试并记录平台差异（Windows `USERPROFILE` 等）。
6. **Node/npm 启动器、简历脚本、`check_expert_paper.py`、`run_episode_pilot.py`**：ADR-001 明确不移植且不是 `qagent` 子命令；纯 Rust 发布物中不提供这些命令，文档/README 说明用原生二进制或安装包启动；不要伪造同名子命令或保留脚本回退。`route` 类 obligation（7 个 JS 未枚举站点）随 Node 启动器退出范围。
7. **审计/回退设施**：`RUST_ANYTHING_MODE=old` 与 Python 回退在 lift 时删除（whole-app 规则）；`RUST_ANYTHING_FALLBACK_LOG` 不再产生。纯 Rust 二进制不应设置任何隐藏的 Python 调用路径；`app lift` 后 `app replay` 必须以无 Python 环境的纯二进制重跑 100%。
8. **文档/契约**：把上述决定补进 `rust/DECISIONS.md`（新 ADR 记录 TUI 入口行为、help/错误文本口径、`doctor --online`/Feishu/Node 范围），并在 `rust/MAP.md` 更新 `trajectory`/`expert`/`planning`/`strategy` 与 `app-cases` 状态；不要把本报告的建议直接当作已批准决策。

---

## 附：本次只读证据索引

- `rust-anything obligations <repo> --check` 输出（本次 `--json` 摘要）：blocking 687；uncovered 681：error-path 350 / export 249 / flag 66 / command 8 / env 8；families 6；waived/attested 空；in-scope 555 vs out-of-scope 126（分类见 §2）。
- `rust-anything app replay <repo> --build rust\app\target\debug\qagent.exe`：63/63 passed，fallback 0.0%（0/63）。
- 代码/文档依据：`rust/app/src/main.rs`、`cli.rs`、`original.rs`、`units/{mod,ask,doctor,episode,paper,plan,backtest,commands,home}.rs` 及其 `unclaimed_or_argparse_owned_shapes_fall_back` 单测；`rust/app/PORT-NOTES.md`；`rust/HANDOFF.md`；`rust/MAP.md`；`rust/DECISIONS.md` ADR-001/002/004/005/007；`src/qagent/cli.py` 的 argparse 声明与 `main()`；`rust/app-cases/rust-anything.json`（63 个 recorded case 名）。
- 本次未执行/未验证：未重跑 cargo test/clippy/fmt、未做 `app lift`（会改文件，需在副本上经用户批准执行）、未做真实网络/模型/在线 doctor/paper run、未逐条核对 63 个 app case 与每个 obligation 的绑定关系（需 `--evidence` + 用户逐项决定）。
