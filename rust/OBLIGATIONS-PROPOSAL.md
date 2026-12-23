# Obligations 收尾提案（waive / attest / bindings 草案）

日期：2026-12-23（Asia/Taipei）。**本文件是供用户逐项审阅的提案，不是已执行决定**：未执行 `waive`/`attest`，未写 active `rust/obligations-bindings.toml`，未改源码/tests/旧录制，未 commit/push。实验/统计基于 `rust/OBLIGATIONS.evidence.json`（由 `obligations --evidence --write` 刷新）与 `rust/OBLIGATIONS.json`。

> **后续快照更新**：之后已补 8 个正向 + 16 个负向 app case（总数 101→125，Rust/Python 125/125、fallback 0）；最新 `obligations --check` 仍为 **677 uncovered + 6 family = 683 block**（负向 exit≠0 case 不自动匹配，需显式 `[[bind]]`；`OBLIGATIONS.evidence.json` 已按 125-case 刷新）。本提案正文的 131/73/8/36 分组与 16 条（15 verified）绑定 id 基于较早快照；执行前须按最新 evidence 复核，并可从新增 16 个负向 case 中补充 error-path/flag 显式绑定以进一步降低 uncovered（具体以 `--check` 为准）。

## 0. 快照与汇总

- `obligations --check`：**686 block** = **680 uncovered**（error-path 350 / export 249 / flag 66 / env 8 / command 7）+ **6 family**；`waived: []`、`attested: []`。
- Ledger 共 743 条；63 matched；来源：**101** 个 CLI app case + 4 个 bridged unit 的 cases（expert 267 / planning 447 / strategy 354 / trajectory 338）。**app-agent 仍在新增 case（本轮快照 101；上一轮 97→101），执行前必须重新 `--evidence --write` 并复核数量。**
- **复核快照（2026-12-23 晚些时候，app-agent 新增 case 后）**：app-cases **109**、matched **66**、uncovered **677**、block **683**（command 4 / export 249 / flag 66 / env 8 / error-path 350）；本文件 §1–§5 的 exact 列表基于初稿 101-case/680 快照（未重算，执行前须以最新 evidence 重算），§6 的 15 条绑定已在 109-case 快照的临时副本中实测（见 §8）。
- 本提案展开：out-of-scope waive **131**（exact id，§1）；in-scope 常量 **73**（§2）；Feishu-only Store 方法 **8**（§3）；内部/不可达 error-path 候选 **36**（§4，需逐条复核）；6 个 family attest 草案（§5）；**15** 条已逐条核实的 `[[bind]]` 示例（§6，另存 `rust/obligations-bindings.proposed.toml`，未激活）。
- 若 §1–§4 全部经用户批准并执行、且 §6 的 15 条绑定在 ledger 不变时应用，uncovered 将先从 680 减至 **417**（680−131−73−8−36−15=417）；其余 417 条仍需按 `OBLIGATIONS-PLAN.md` §2 继续绑定/补 case/逐项 waive。attest 6 family 只能在 ledger 稳定后做。

> 命令草案使用 PowerShell 单引号转义（`''` 表示 id 内单引号）；`<repo>` 替换为仓库绝对路径。**所有 `*` 已禁止：下面每一行都是 exact id**。执行 `waive` 前请先核对 id 与理由；执行 `attest` 前确认 family 指纹是最终 ledger。

## 1. 建议 waive：out-of-scope 131 条 exact id（按 family/文件分组）

这些条目来自 ADR-001/MAP 明确不移植的文件（TUI、Feishu、scripts/*、Node 启动器相关）。即使不移植，`obligations --check` 仍把它们计为 blocker；下面列出 exact id、理由和可直接审阅的 `waive` 命令草案，供用户决定是否 waiver/attest。

### 1.1 `out-export-tui`（42 条）

IDs：

```text
export:src/qagent/tui.py#BindingsScreen.BINDINGS
export:src/qagent/tui.py#BindingsScreen.DEFAULT_CSS
export:src/qagent/tui.py#BindingsScreen.compose
export:src/qagent/tui.py#Composer.BINDINGS
export:src/qagent/tui.py#Composer.Submit
export:src/qagent/tui.py#Composer.action_newline
export:src/qagent/tui.py#Composer.action_submit
export:src/qagent/tui.py#DetailScreen.BINDINGS
export:src/qagent/tui.py#DetailScreen.DEFAULT_CSS
export:src/qagent/tui.py#DetailScreen.compose
export:src/qagent/tui.py#PairingScreen.BINDINGS
export:src/qagent/tui.py#PairingScreen.DEFAULT_CSS
export:src/qagent/tui.py#PairingScreen.compose
export:src/qagent/tui.py#ResearchApp.BINDINGS
export:src/qagent/tui.py#ResearchApp.CSS
export:src/qagent/tui.py#ResearchApp.TITLE
export:src/qagent/tui.py#ResearchApp.action_cancel
export:src/qagent/tui.py#ResearchApp.action_context
export:src/qagent/tui.py#ResearchApp.action_feishu
export:src/qagent/tui.py#ResearchApp.action_feishu_unbind
export:src/qagent/tui.py#ResearchApp.action_interrupt
export:src/qagent/tui.py#ResearchApp.action_new
export:src/qagent/tui.py#ResearchApp.action_quit
export:src/qagent/tui.py#ResearchApp.action_recall
export:src/qagent/tui.py#ResearchApp.action_send
export:src/qagent/tui.py#ResearchApp.action_sessions
export:src/qagent/tui.py#ResearchApp.action_thinking
export:src/qagent/tui.py#ResearchApp.compose
export:src/qagent/tui.py#ResearchApp.drain_events
export:src/qagent/tui.py#ResearchApp.handle_feishu_message
export:src/qagent/tui.py#ResearchApp.handle_pairing_decision
export:src/qagent/tui.py#ResearchApp.handle_progress
export:src/qagent/tui.py#ResearchApp.handle_unbind_decision
export:src/qagent/tui.py#ResearchApp.load_session
export:src/qagent/tui.py#ResearchApp.on_mount
export:src/qagent/tui.py#ResearchApp.on_resize
export:src/qagent/tui.py#ResearchApp.on_unmount
export:src/qagent/tui.py#ResearchApp.paint_stream
export:src/qagent/tui.py#ResearchApp.refresh_sessions
export:src/qagent/tui.py#ResearchApp.send_feishu
export:src/qagent/tui.py#SessionsScreen.compose
export:src/qagent/tui.py#conversation
```

理由：ADR-001 明确不移植 Textual TUI（src/qagent/tui.py）；这些导出属于 TUI 界面模块，纯 Rust CLI v1 不提供 TUI，保留旧 Python 归档。

命令草案：

```powershell
rust-anything obligations waive 'export:src/qagent/tui.py#BindingsScreen.BINDINGS' 'export:src/qagent/tui.py#BindingsScreen.DEFAULT_CSS' 'export:src/qagent/tui.py#BindingsScreen.compose' 'export:src/qagent/tui.py#Composer.BINDINGS' 'export:src/qagent/tui.py#Composer.Submit' 'export:src/qagent/tui.py#Composer.action_newline' 'export:src/qagent/tui.py#Composer.action_submit' 'export:src/qagent/tui.py#DetailScreen.BINDINGS' 'export:src/qagent/tui.py#DetailScreen.DEFAULT_CSS' 'export:src/qagent/tui.py#DetailScreen.compose' 'export:src/qagent/tui.py#PairingScreen.BINDINGS' 'export:src/qagent/tui.py#PairingScreen.DEFAULT_CSS' 'export:src/qagent/tui.py#PairingScreen.compose' 'export:src/qagent/tui.py#ResearchApp.BINDINGS' 'export:src/qagent/tui.py#ResearchApp.CSS' 'export:src/qagent/tui.py#ResearchApp.TITLE' 'export:src/qagent/tui.py#ResearchApp.action_cancel' 'export:src/qagent/tui.py#ResearchApp.action_context' 'export:src/qagent/tui.py#ResearchApp.action_feishu' 'export:src/qagent/tui.py#ResearchApp.action_feishu_unbind' 'export:src/qagent/tui.py#ResearchApp.action_interrupt' 'export:src/qagent/tui.py#ResearchApp.action_new' 'export:src/qagent/tui.py#ResearchApp.action_quit' 'export:src/qagent/tui.py#ResearchApp.action_recall' 'export:src/qagent/tui.py#ResearchApp.action_send' 'export:src/qagent/tui.py#ResearchApp.action_sessions' 'export:src/qagent/tui.py#ResearchApp.action_thinking' 'export:src/qagent/tui.py#ResearchApp.compose' 'export:src/qagent/tui.py#ResearchApp.drain_events' 'export:src/qagent/tui.py#ResearchApp.handle_feishu_message' 'export:src/qagent/tui.py#ResearchApp.handle_pairing_decision' 'export:src/qagent/tui.py#ResearchApp.handle_progress' 'export:src/qagent/tui.py#ResearchApp.handle_unbind_decision' 'export:src/qagent/tui.py#ResearchApp.load_session' 'export:src/qagent/tui.py#ResearchApp.on_mount' 'export:src/qagent/tui.py#ResearchApp.on_resize' 'export:src/qagent/tui.py#ResearchApp.on_unmount' 'export:src/qagent/tui.py#ResearchApp.paint_stream' 'export:src/qagent/tui.py#ResearchApp.refresh_sessions' 'export:src/qagent/tui.py#ResearchApp.send_feishu' 'export:src/qagent/tui.py#SessionsScreen.compose' 'export:src/qagent/tui.py#conversation' --reason 'ADR-001 明确不移植 Textual TUI（src/qagent/tui.py）；这些导出属于 TUI 界面模块，纯 Rust CLI v1 不提供 TUI，保留旧 Python 归档。' --repo '<repo>'
```

### 1.2 `out-export-feishu`（10 条）

IDs：

```text
export:src/qagent/feishu.py#CHANNEL
export:src/qagent/feishu.py#FeishuBridge.send
export:src/qagent/feishu.py#FeishuBridge.start
export:src/qagent/feishu.py#FeishuBridge.stop
export:src/qagent/feishu.py#FeishuConfig
export:src/qagent/feishu.py#FeishuConfig.app_id
export:src/qagent/feishu.py#FeishuConfig.app_secret
export:src/qagent/feishu.py#PAIRING_ALPHABET
export:src/qagent/feishu.py#pairing_code
export:src/qagent/feishu.py#split_message
```

理由：ADR-001 明确不移植 Feishu 通道（src/qagent/feishu.py）；纯 Rust 二进制不提供 Feishu 子命令/工具。

命令草案：

```powershell
rust-anything obligations waive 'export:src/qagent/feishu.py#CHANNEL' 'export:src/qagent/feishu.py#FeishuBridge.send' 'export:src/qagent/feishu.py#FeishuBridge.start' 'export:src/qagent/feishu.py#FeishuBridge.stop' 'export:src/qagent/feishu.py#FeishuConfig' 'export:src/qagent/feishu.py#FeishuConfig.app_id' 'export:src/qagent/feishu.py#FeishuConfig.app_secret' 'export:src/qagent/feishu.py#PAIRING_ALPHABET' 'export:src/qagent/feishu.py#pairing_code' 'export:src/qagent/feishu.py#split_message' --reason 'ADR-001 明确不移植 Feishu 通道（src/qagent/feishu.py）；纯 Rust 二进制不提供 Feishu 子命令/工具。' --repo '<repo>'
```

### 1.3 `out-export-scripts/check_expert_paper.py`（7 条）

IDs：

```text
export:scripts/check_expert_paper.py#MODEL
export:scripts/check_expert_paper.py#QUESTION
export:scripts/check_expert_paper.py#check
export:scripts/check_expert_paper.py#main
export:scripts/check_expert_paper.py#process_config
export:scripts/check_expert_paper.py#synthetic_histories
export:scripts/check_expert_paper.py#validate_online
```

理由：ADR-001/MAP：scripts/（验证脚本、录制/DB 辅助脚本、pilot）不移植，旧 Python 留档；这些导出不是 qagent CLI 契约。

命令草案：

```powershell
rust-anything obligations waive 'export:scripts/check_expert_paper.py#MODEL' 'export:scripts/check_expert_paper.py#QUESTION' 'export:scripts/check_expert_paper.py#check' 'export:scripts/check_expert_paper.py#main' 'export:scripts/check_expert_paper.py#process_config' 'export:scripts/check_expert_paper.py#synthetic_histories' 'export:scripts/check_expert_paper.py#validate_online' --reason 'ADR-001/MAP：scripts/（验证脚本、录制/DB 辅助脚本、pilot）不移植，旧 Python 留档；这些导出不是 qagent CLI 契约。' --repo '<repo>'
```

### 1.4 `out-export-scripts/run_episode_pilot.py`（15 条）

IDs：

```text
export:scripts/run_episode_pilot.py#BASE_URL
export:scripts/run_episode_pilot.py#MODEL
export:scripts/run_episode_pilot.py#PROJECT
export:scripts/run_episode_pilot.py#QUESTION
export:scripts/run_episode_pilot.py#REVIEW_QUESTION
export:scripts/run_episode_pilot.py#archive_sources
export:scripts/run_episode_pilot.py#audited_stream
export:scripts/run_episode_pilot.py#export_attempt
export:scripts/run_episode_pilot.py#main
export:scripts/run_episode_pilot.py#new_home
export:scripts/run_episode_pilot.py#online
export:scripts/run_episode_pilot.py#probe_online
export:scripts/run_episode_pilot.py#process_config
export:scripts/run_episode_pilot.py#safe_model_error
export:scripts/run_episode_pilot.py#write_new
```

理由：ADR-001/MAP：scripts/（验证脚本、录制/DB 辅助脚本、pilot）不移植，旧 Python 留档；这些导出不是 qagent CLI 契约。

命令草案：

```powershell
rust-anything obligations waive 'export:scripts/run_episode_pilot.py#BASE_URL' 'export:scripts/run_episode_pilot.py#MODEL' 'export:scripts/run_episode_pilot.py#PROJECT' 'export:scripts/run_episode_pilot.py#QUESTION' 'export:scripts/run_episode_pilot.py#REVIEW_QUESTION' 'export:scripts/run_episode_pilot.py#archive_sources' 'export:scripts/run_episode_pilot.py#audited_stream' 'export:scripts/run_episode_pilot.py#export_attempt' 'export:scripts/run_episode_pilot.py#main' 'export:scripts/run_episode_pilot.py#new_home' 'export:scripts/run_episode_pilot.py#online' 'export:scripts/run_episode_pilot.py#probe_online' 'export:scripts/run_episode_pilot.py#process_config' 'export:scripts/run_episode_pilot.py#safe_model_error' 'export:scripts/run_episode_pilot.py#write_new' --reason 'ADR-001/MAP：scripts/（验证脚本、录制/DB 辅助脚本、pilot）不移植，旧 Python 留档；这些导出不是 qagent CLI 契约。' --repo '<repo>'
```

### 1.5 `out-export-scripts/record_original.py`（1 条）

IDs：

```text
export:scripts/record_original.py#ROOT
```

理由：ADR-001/MAP：scripts/（验证脚本、录制/DB 辅助脚本、pilot）不移植，旧 Python 留档；这些导出不是 qagent CLI 契约。

命令草案：

```powershell
rust-anything obligations waive 'export:scripts/record_original.py#ROOT' --reason 'ADR-001/MAP：scripts/（验证脚本、录制/DB 辅助脚本、pilot）不移植，旧 Python 留档；这些导出不是 qagent CLI 契约。' --repo '<repo>'
```

### 1.6 `out-export-scripts/app_db_dump.py`（1 条）

IDs：

```text
export:scripts/app_db_dump.py#dump
```

理由：ADR-001/MAP：scripts/（验证脚本、录制/DB 辅助脚本、pilot）不移植，旧 Python 留档；这些导出不是 qagent CLI 契约。

命令草案：

```powershell
rust-anything obligations waive 'export:scripts/app_db_dump.py#dump' --reason 'ADR-001/MAP：scripts/（验证脚本、录制/DB 辅助脚本、pilot）不移植，旧 Python 留档；这些导出不是 qagent CLI 契约。' --repo '<repo>'
```

### 1.7 `out-export-scripts/app_db_reset.py`（1 条）

IDs：

```text
export:scripts/app_db_reset.py#main
```

理由：ADR-001/MAP：scripts/（验证脚本、录制/DB 辅助脚本、pilot）不移植，旧 Python 留档；这些导出不是 qagent CLI 契约。

命令草案：

```powershell
rust-anything obligations waive 'export:scripts/app_db_reset.py#main' --reason 'ADR-001/MAP：scripts/（验证脚本、录制/DB 辅助脚本、pilot）不移植，旧 Python 留档；这些导出不是 qagent CLI 契约。' --repo '<repo>'
```

### 1.8 `out-error-feishu`（2 条）

IDs：

```text
error:src/qagent/feishu.py#FeishuBridge.send:raise RuntimeError("飞书连接尚未就绪")
error:src/qagent/feishu.py#FeishuConfig.from_env:raise ValueError("飞书配置必须同时提供 FEISHU_APP_ID 和 FEISHU_APP_SECR
```

理由：Feishu 通道不移植（ADR-001），其错误路径不属于纯 Rust CLI。

命令草案：

```powershell
rust-anything obligations waive 'error:src/qagent/feishu.py#FeishuBridge.send:raise RuntimeError("飞书连接尚未就绪")' 'error:src/qagent/feishu.py#FeishuConfig.from_env:raise ValueError("飞书配置必须同时提供 FEISHU_APP_ID 和 FEISHU_APP_SECR' --reason 'Feishu 通道不移植（ADR-001），其错误路径不属于纯 Rust CLI。' --repo '<repo>'
```

### 1.9 `out-error-scripts/run_episode_pilot.py`（16 条）

IDs：

```text
error:scripts/run_episode_pilot.py#(module):raise SystemExit(main())
error:scripts/run_episode_pilot.py#archive_sources:raise ValueError("Pilot source count differs from reviewed e
error:scripts/run_episode_pilot.py#archive_sources:raise ValueError("Source extract hash mismatch")
error:scripts/run_episode_pilot.py#audited_create:raise
error:scripts/run_episode_pilot.py#audited_stream:raise
error:scripts/run_episode_pilot.py#main:parser.error("--max-days must be 1..120")
error:scripts/run_episode_pilot.py#main:parser.error("--min-request-interval must be 0..30 seconds")
error:scripts/run_episode_pilot.py#main:parser.error("--thinking-budget requires a verified Bailian 
error:scripts/run_episode_pilot.py#main:parser.error("Pin a real model ID")
error:scripts/run_episode_pilot.py#new_home:raise ValueError("No unused validation directory")
error:scripts/run_episode_pilot.py#online:raise ValueError("Credential persistence check failed")
error:scripts/run_episode_pilot.py#online:raise ValueError("Process credential missing")
error:scripts/run_episode_pilot.py#online:raise ValueError("Use a new home or --episode-id to resume; 
error:scripts/run_episode_pilot.py#probe_online:raise ValueError("Explicit model is not in the current authe
error:scripts/run_episode_pilot.py#probe_online:raise ValueError("Probe did not call expected harmless tool"
error:scripts/run_episode_pilot.py#probe_online:raise ValueError("Probe did not finish after tool return")
```

理由：scripts/ 不移植（ADR-001/MAP）：这些 raise 只在录制/验证/pilot 脚本中，不是 CLI 行为。

命令草案：

```powershell
rust-anything obligations waive 'error:scripts/run_episode_pilot.py#(module):raise SystemExit(main())' 'error:scripts/run_episode_pilot.py#archive_sources:raise ValueError("Pilot source count differs from reviewed e' 'error:scripts/run_episode_pilot.py#archive_sources:raise ValueError("Source extract hash mismatch")' 'error:scripts/run_episode_pilot.py#audited_create:raise' 'error:scripts/run_episode_pilot.py#audited_stream:raise' 'error:scripts/run_episode_pilot.py#main:parser.error("--max-days must be 1..120")' 'error:scripts/run_episode_pilot.py#main:parser.error("--min-request-interval must be 0..30 seconds")' 'error:scripts/run_episode_pilot.py#main:parser.error("--thinking-budget requires a verified Bailian ' 'error:scripts/run_episode_pilot.py#main:parser.error("Pin a real model ID")' 'error:scripts/run_episode_pilot.py#new_home:raise ValueError("No unused validation directory")' 'error:scripts/run_episode_pilot.py#online:raise ValueError("Credential persistence check failed")' 'error:scripts/run_episode_pilot.py#online:raise ValueError("Process credential missing")' 'error:scripts/run_episode_pilot.py#online:raise ValueError("Use a new home or --episode-id to resume; ' 'error:scripts/run_episode_pilot.py#probe_online:raise ValueError("Explicit model is not in the current authe' 'error:scripts/run_episode_pilot.py#probe_online:raise ValueError("Probe did not call expected harmless tool"' 'error:scripts/run_episode_pilot.py#probe_online:raise ValueError("Probe did not finish after tool return")' --reason 'scripts/ 不移植（ADR-001/MAP）：这些 raise 只在录制/验证/pilot 脚本中，不是 CLI 行为。' --repo '<repo>'
```

### 1.10 `out-error-scripts/record_original.py`（9 条）

IDs：

```text
error:scripts/record_original.py#(module):raise SystemExit(_run())
error:scripts/record_original.py#FakeClient.create:raise KeyboardInterrupt()
error:scripts/record_original.py#FakeClient.create:raise mapping.get(error["class"], type(error["class"], (Exce
error:scripts/record_original.py#fake_call:raise ValueError("Unknown data API")
error:scripts/record_original.py#fake_call:raise ValueError(f"AKShare {name} failed ({detail}); no data
error:scripts/record_original.py#fake_call:raise ValueError(f"AKShare {name} failed ({detail}); no data~2
error:scripts/record_original.py#fake_urlopen:raise OSError("synthetic quote error")
error:scripts/record_original.py#fake_urlopen:raise TimeoutError("synthetic quote timeout")
error:scripts/record_original.py#fake_urlopen:raise data.URLError("synthetic quote network error")
```

理由：scripts/ 不移植（ADR-001/MAP）：这些 raise 只在录制/验证/pilot 脚本中，不是 CLI 行为。

命令草案：

```powershell
rust-anything obligations waive 'error:scripts/record_original.py#(module):raise SystemExit(_run())' 'error:scripts/record_original.py#FakeClient.create:raise KeyboardInterrupt()' 'error:scripts/record_original.py#FakeClient.create:raise mapping.get(error["class"], type(error["class"], (Exce' 'error:scripts/record_original.py#fake_call:raise ValueError("Unknown data API")' 'error:scripts/record_original.py#fake_call:raise ValueError(f"AKShare {name} failed ({detail}); no data' 'error:scripts/record_original.py#fake_call:raise ValueError(f"AKShare {name} failed ({detail}); no data~2' 'error:scripts/record_original.py#fake_urlopen:raise OSError("synthetic quote error")' 'error:scripts/record_original.py#fake_urlopen:raise TimeoutError("synthetic quote timeout")' 'error:scripts/record_original.py#fake_urlopen:raise data.URLError("synthetic quote network error")' --reason 'scripts/ 不移植（ADR-001/MAP）：这些 raise 只在录制/验证/pilot 脚本中，不是 CLI 行为。' --repo '<repo>'
```

### 1.11 `out-error-scripts/check_expert_paper.py`（2 条）

IDs：

```text
error:scripts/check_expert_paper.py#(module):raise SystemExit(main())
error:scripts/check_expert_paper.py#check:raise ValueError("Validation failed: " + label)
```

理由：scripts/ 不移植（ADR-001/MAP）：这些 raise 只在录制/验证/pilot 脚本中，不是 CLI 行为。

命令草案：

```powershell
rust-anything obligations waive 'error:scripts/check_expert_paper.py#(module):raise SystemExit(main())' 'error:scripts/check_expert_paper.py#check:raise ValueError("Validation failed: " + label)' --reason 'scripts/ 不移植（ADR-001/MAP）：这些 raise 只在录制/验证/pilot 脚本中，不是 CLI 行为。' --repo '<repo>'
```

### 1.12 `out-error-scripts/app_db_reset.py`（1 条）

IDs：

```text
error:scripts/app_db_reset.py#main:raise SystemExit( f"refusing to reset {home}: not inside a r
```

理由：scripts/ 不移植（ADR-001/MAP）：这些 raise 只在录制/验证/pilot 脚本中，不是 CLI 行为。

命令草案：

```powershell
rust-anything obligations waive 'error:scripts/app_db_reset.py#main:raise SystemExit( f"refusing to reset {home}: not inside a r' --reason 'scripts/ 不移植（ADR-001/MAP）：这些 raise 只在录制/验证/pilot 脚本中，不是 CLI 行为。' --repo '<repo>'
```

### 1.13 `out-flag-scripts/check_expert_paper.py`（6 条）

IDs：

```text
flag:scripts/check_expert_paper.py#--base-url
flag:scripts/check_expert_paper.py#--gateway-state
flag:scripts/check_expert_paper.py#--home
flag:scripts/check_expert_paper.py#--model
flag:scripts/check_expert_paper.py#--online
flag:scripts/check_expert_paper.py#--steps
```

理由：这些 argparse flag 声明属于不移植的 scripts/（ADR-001）。

命令草案：

```powershell
rust-anything obligations waive 'flag:scripts/check_expert_paper.py#--base-url' 'flag:scripts/check_expert_paper.py#--gateway-state' 'flag:scripts/check_expert_paper.py#--home' 'flag:scripts/check_expert_paper.py#--model' 'flag:scripts/check_expert_paper.py#--online' 'flag:scripts/check_expert_paper.py#--steps' --reason '这些 argparse flag 声明属于不移植的 scripts/（ADR-001）。' --repo '<repo>'
```

### 1.14 `out-flag-scripts/run_episode_pilot.py`（10 条）

IDs：

```text
flag:scripts/run_episode_pilot.py#--episode-id
flag:scripts/run_episode_pilot.py#--gateway-state
flag:scripts/run_episode_pilot.py#--home
flag:scripts/run_episode_pilot.py#--max-days
flag:scripts/run_episode_pilot.py#--min-request-interval
flag:scripts/run_episode_pilot.py#--model
flag:scripts/run_episode_pilot.py#--online
flag:scripts/run_episode_pilot.py#--probe-tools
flag:scripts/run_episode_pilot.py#--source-cache
flag:scripts/run_episode_pilot.py#--thinking-budget
```

理由：这些 argparse flag 声明属于不移植的 scripts/（ADR-001）。

命令草案：

```powershell
rust-anything obligations waive 'flag:scripts/run_episode_pilot.py#--episode-id' 'flag:scripts/run_episode_pilot.py#--gateway-state' 'flag:scripts/run_episode_pilot.py#--home' 'flag:scripts/run_episode_pilot.py#--max-days' 'flag:scripts/run_episode_pilot.py#--min-request-interval' 'flag:scripts/run_episode_pilot.py#--model' 'flag:scripts/run_episode_pilot.py#--online' 'flag:scripts/run_episode_pilot.py#--probe-tools' 'flag:scripts/run_episode_pilot.py#--source-cache' 'flag:scripts/run_episode_pilot.py#--thinking-budget' --reason '这些 argparse flag 声明属于不移植的 scripts/（ADR-001）。' --repo '<repo>'
```

### 1.15 `out-env-feishu`（2 条）

IDs：

```text
env:FEISHU_APP_ID
env:FEISHU_APP_SECRET
```

理由：Feishu 不移植，纯 Rust 忽略 FEISHU_APP_ID/FEISHU_APP_SECRET，不读取/不联网。

命令草案：

```powershell
rust-anything obligations waive 'env:FEISHU_APP_ID' 'env:FEISHU_APP_SECRET' --reason 'Feishu 不移植，纯 Rust 忽略 FEISHU_APP_ID/FEISHU_APP_SECRET，不读取/不联网。' --repo '<repo>'
```

### 1.16 `out-env-scripts`（6 条）

IDs：

```text
env:HOME
env:QAGENT_GATEWAY_STATE
env:TEMP
env:TMP
env:TMPDIR
env:USERPROFILE
```

理由：这些 env 的 ledger site 在 scripts/run_episode_pilot.py 或 scripts/check_expert_paper.py（不移植）；平台路径变量由 Python pathlib/tempfile 读取，纯 Rust 侧以 QAGENT_HOME 与标准库路径工作。

命令草案：

```powershell
rust-anything obligations waive 'env:HOME' 'env:QAGENT_GATEWAY_STATE' 'env:TEMP' 'env:TMP' 'env:TMPDIR' 'env:USERPROFILE' --reason '这些 env 的 ledger site 在 scripts/run_episode_pilot.py 或 scripts/check_expert_paper.py（不移植）；平台路径变量由 Python pathlib/tempfile 读取，纯 Rust 侧以 QAGENT_HOME 与标准库路径工作。' --repo '<repo>'
```

## 2. 建议 waive：in-scope 常量/别名 73 条 exact id（按文件分组）

这些是模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等），无独立可调用行为；实际 JSON/CLI 行为由对应 case 与直接端口测试覆盖。若用户要求 shadow/drop-in 全导出面等价，则应改为导出测试/绑定而非 waive——这是用户决定。

### 2.1 `src/qagent/agent.py`（14 条）

```text
export:src/qagent/agent.py#DATE
export:src/qagent/agent.py#FRAMEWORK_PATH
export:src/qagent/agent.py#FRAMEWORK_SECTIONS
export:src/qagent/agent.py#LIMIT
export:src/qagent/agent.py#MAX_CONTEXT
export:src/qagent/agent.py#MAX_EXPERIMENTS
export:src/qagent/agent.py#MAX_MODEL_CALLS
export:src/qagent/agent.py#MAX_TOOL_CALLS
export:src/qagent/agent.py#MODEL_ALIASES
export:src/qagent/agent.py#PAPER_TOOLS
export:src/qagent/agent.py#SECTIONS
export:src/qagent/agent.py#SYMBOL
export:src/qagent/agent.py#SYMBOLS
export:src/qagent/agent.py#TOOLS
```

理由：模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。

```powershell
rust-anything obligations waive 'export:src/qagent/agent.py#DATE' 'export:src/qagent/agent.py#FRAMEWORK_PATH' 'export:src/qagent/agent.py#FRAMEWORK_SECTIONS' 'export:src/qagent/agent.py#LIMIT' 'export:src/qagent/agent.py#MAX_CONTEXT' 'export:src/qagent/agent.py#MAX_EXPERIMENTS' 'export:src/qagent/agent.py#MAX_MODEL_CALLS' 'export:src/qagent/agent.py#MAX_TOOL_CALLS' 'export:src/qagent/agent.py#MODEL_ALIASES' 'export:src/qagent/agent.py#PAPER_TOOLS' 'export:src/qagent/agent.py#SECTIONS' 'export:src/qagent/agent.py#SYMBOL' 'export:src/qagent/agent.py#SYMBOLS' 'export:src/qagent/agent.py#TOOLS' --reason '模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。' --repo '<repo>'
```

### 2.2 `src/qagent/backtest.py`（1 条）

```text
export:src/qagent/backtest.py#LIMITATIONS
```

理由：模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。

```powershell
rust-anything obligations waive 'export:src/qagent/backtest.py#LIMITATIONS' --reason '模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。' --repo '<repo>'
```

### 2.3 `src/qagent/data.py`（7 条）

```text
export:src/qagent/data.py#APIS
export:src/qagent/data.py#CALL_TIMEOUT
export:src/qagent/data.py#ETF_UNIVERSE
export:src/qagent/data.py#KLINE_URL
export:src/qagent/data.py#MARKET_TZ
export:src/qagent/data.py#QUOTE_TIMEOUT
export:src/qagent/data.py#QUOTE_URL
```

理由：模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。

```powershell
rust-anything obligations waive 'export:src/qagent/data.py#APIS' 'export:src/qagent/data.py#CALL_TIMEOUT' 'export:src/qagent/data.py#ETF_UNIVERSE' 'export:src/qagent/data.py#KLINE_URL' 'export:src/qagent/data.py#MARKET_TZ' 'export:src/qagent/data.py#QUOTE_TIMEOUT' 'export:src/qagent/data.py#QUOTE_URL' --reason '模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。' --repo '<repo>'
```

### 2.4 `src/qagent/episode.py`（7 条）

```text
export:src/qagent/episode.py#ACTIONS
export:src/qagent/episode.py#COLUMNS
export:src/qagent/episode.py#FEE
export:src/qagent/episode.py#LIMITATIONS
export:src/qagent/episode.py#MARKET_TZ
export:src/qagent/episode.py#UNIT
export:src/qagent/episode.py#VERSION
```

理由：模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。

```powershell
rust-anything obligations waive 'export:src/qagent/episode.py#ACTIONS' 'export:src/qagent/episode.py#COLUMNS' 'export:src/qagent/episode.py#FEE' 'export:src/qagent/episode.py#LIMITATIONS' 'export:src/qagent/episode.py#MARKET_TZ' 'export:src/qagent/episode.py#UNIT' 'export:src/qagent/episode.py#VERSION' --reason '模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。' --repo '<repo>'
```

### 2.5 `src/qagent/episode_runner.py`（2 条）

```text
export:src/qagent/episode_runner.py#QUESTION
export:src/qagent/episode_runner.py#REVIEW_QUESTION
```

理由：模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。

```powershell
rust-anything obligations waive 'export:src/qagent/episode_runner.py#QUESTION' 'export:src/qagent/episode_runner.py#REVIEW_QUESTION' --reason '模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。' --repo '<repo>'
```

### 2.6 `src/qagent/episode_runtime.py`（3 条）

```text
export:src/qagent/episode_runtime.py#ACTIONS
export:src/qagent/episode_runtime.py#PROMPT_VERSION
export:src/qagent/episode_runtime.py#PROTOCOL_ID
```

理由：模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。

```powershell
rust-anything obligations waive 'export:src/qagent/episode_runtime.py#ACTIONS' 'export:src/qagent/episode_runtime.py#PROMPT_VERSION' 'export:src/qagent/episode_runtime.py#PROTOCOL_ID' --reason '模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。' --repo '<repo>'
```

### 2.7 `src/qagent/expert.py`（6 条）

```text
export:src/qagent/expert.py#CASES_PATH
export:src/qagent/expert.py#IDENTIFIER
export:src/qagent/expert.py#KNOWLEDGE
export:src/qagent/expert.py#MAX_FILE_BYTES
export:src/qagent/expert.py#MAX_OUTPUT_CHARACTERS
export:src/qagent/expert.py#PROTOCOL_PATH
```

理由：模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。

```powershell
rust-anything obligations waive 'export:src/qagent/expert.py#CASES_PATH' 'export:src/qagent/expert.py#IDENTIFIER' 'export:src/qagent/expert.py#KNOWLEDGE' 'export:src/qagent/expert.py#MAX_FILE_BYTES' 'export:src/qagent/expert.py#MAX_OUTPUT_CHARACTERS' 'export:src/qagent/expert.py#PROTOCOL_PATH' --reason '模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。' --repo '<repo>'
```

### 2.8 `src/qagent/materials.py`（3 条）

```text
export:src/qagent/materials.py#MAX_BYTES
export:src/qagent/materials.py#MAX_TEXT
export:src/qagent/materials.py#TIMEOUT
```

理由：模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。

```powershell
rust-anything obligations waive 'export:src/qagent/materials.py#MAX_BYTES' 'export:src/qagent/materials.py#MAX_TEXT' 'export:src/qagent/materials.py#TIMEOUT' --reason '模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。' --repo '<repo>'
```

### 2.9 `src/qagent/memory.py`（5 条）

```text
export:src/qagent/memory.py#COMPACT_INPUT_BUDGET
export:src/qagent/memory.py#MAX_CHAIN
export:src/qagent/memory.py#RECENT_BUDGET
export:src/qagent/memory.py#STATE_PROPERTIES
export:src/qagent/memory.py#SUMMARY_LIMIT
```

理由：模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。

```powershell
rust-anything obligations waive 'export:src/qagent/memory.py#COMPACT_INPUT_BUDGET' 'export:src/qagent/memory.py#MAX_CHAIN' 'export:src/qagent/memory.py#RECENT_BUDGET' 'export:src/qagent/memory.py#STATE_PROPERTIES' 'export:src/qagent/memory.py#SUMMARY_LIMIT' --reason '模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。' --repo '<repo>'
```

### 2.10 `src/qagent/paper.py`（12 条）

```text
export:src/qagent/paper.py#FEE
export:src/qagent/paper.py#FEE_BPS
export:src/qagent/paper.py#LIMITATIONS
export:src/qagent/paper.py#MARKET_TZ
export:src/qagent/paper.py#MAX_ATTEMPTS
export:src/qagent/paper.py#MAX_SESSIONS
export:src/qagent/paper.py#MAX_SUMMARY
export:src/qagent/paper.py#MAX_TRACE_LIMIT
export:src/qagent/paper.py#PRICE_COLUMNS
export:src/qagent/paper.py#STATE_VERSION
export:src/qagent/paper.py#SYMBOLS
export:src/qagent/paper.py#UNIT
```

理由：模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。

```powershell
rust-anything obligations waive 'export:src/qagent/paper.py#FEE' 'export:src/qagent/paper.py#FEE_BPS' 'export:src/qagent/paper.py#LIMITATIONS' 'export:src/qagent/paper.py#MARKET_TZ' 'export:src/qagent/paper.py#MAX_ATTEMPTS' 'export:src/qagent/paper.py#MAX_SESSIONS' 'export:src/qagent/paper.py#MAX_SUMMARY' 'export:src/qagent/paper.py#MAX_TRACE_LIMIT' 'export:src/qagent/paper.py#PRICE_COLUMNS' 'export:src/qagent/paper.py#STATE_VERSION' 'export:src/qagent/paper.py#SYMBOLS' 'export:src/qagent/paper.py#UNIT' --reason '模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。' --repo '<repo>'
```

### 2.11 `src/qagent/planning.py`（2 条）

```text
export:src/qagent/planning.py#LOT
export:src/qagent/planning.py#MARKET_TZ
```

理由：模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。

```powershell
rust-anything obligations waive 'export:src/qagent/planning.py#LOT' 'export:src/qagent/planning.py#MARKET_TZ' --reason '模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。' --repo '<repo>'
```

### 2.12 `src/qagent/store.py`（1 条）

```text
export:src/qagent/store.py#MEMORY_CATEGORIES
```

理由：模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。

```powershell
rust-anything obligations waive 'export:src/qagent/store.py#MEMORY_CATEGORIES' --reason '模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。' --repo '<repo>'
```

### 2.13 `src/qagent/strategy.py`（7 条）

```text
export:src/qagent/strategy.py#INVESTED_WEIGHT
export:src/qagent/strategy.py#LOOKBACK
export:src/qagent/strategy.py#REBALANCE
export:src/qagent/strategy.py#STRATEGY_ID
export:src/qagent/strategy.py#STRATEGY_VERSION
export:src/qagent/strategy.py#TOP_K
export:src/qagent/strategy.py#UNIVERSE_VERSION
```

理由：模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。

```powershell
rust-anything obligations waive 'export:src/qagent/strategy.py#INVESTED_WEIGHT' 'export:src/qagent/strategy.py#LOOKBACK' 'export:src/qagent/strategy.py#REBALANCE' 'export:src/qagent/strategy.py#STRATEGY_ID' 'export:src/qagent/strategy.py#STRATEGY_VERSION' 'export:src/qagent/strategy.py#TOP_K' 'export:src/qagent/strategy.py#UNIVERSE_VERSION' --reason '模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。' --repo '<repo>'
```

### 2.14 `src/qagent/trajectory.py`（3 条）

```text
export:src/qagent/trajectory.py#ACTIONS
export:src/qagent/trajectory.py#ORIGINS
export:src/qagent/trajectory.py#THESIS_STATES
```

理由：模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。

```powershell
rust-anything obligations waive 'export:src/qagent/trajectory.py#ACTIONS' 'export:src/qagent/trajectory.py#ORIGINS' 'export:src/qagent/trajectory.py#THESIS_STATES' --reason '模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。' --repo '<repo>'
```

## 3. 建议 waive：Feishu-only `Store` 方法 8 条

这 8 个方法只服务于不移植的 Feishu 通道（ADR-001）；runs/memory 的 CLI 路径不使用它们。

```text
export:src/qagent/store.py#Store.channel_binding
export:src/qagent/store.py#Store.channel_binding_list
export:src/qagent/store.py#Store.channel_session
export:src/qagent/store.py#Store.channel_session_set
export:src/qagent/store.py#Store.channel_unbind
export:src/qagent/store.py#Store.pairing_decide
export:src/qagent/store.py#Store.pairing_list
export:src/qagent/store.py#Store.pairing_request
```

```powershell
rust-anything obligations waive 'export:src/qagent/store.py#Store.channel_binding' 'export:src/qagent/store.py#Store.channel_binding_list' 'export:src/qagent/store.py#Store.channel_session' 'export:src/qagent/store.py#Store.channel_session_set' 'export:src/qagent/store.py#Store.channel_unbind' 'export:src/qagent/store.py#Store.pairing_decide' 'export:src/qagent/store.py#Store.pairing_list' 'export:src/qagent/store.py#Store.pairing_request' --reason 'Feishu 通道不移植（ADR-001）；这些 Store 方法（channel_binding*/channel_session*/channel_unbind/pairing_*）只被 feishu.py 使用，不属于纯 Rust qagent CLI 契约。' --repo '<repo>'
```

## 4. 建议 waive 候选：内部/不可达 error-path 36 条（**需逐条复核，不是全部自动 waive**）

筛选规则（仅在直接端口模块，排除可绑定的 bridged unit）：`KeyboardInterrupt`、`__main__` 的 `SystemExit(main())`、`_locked` 的 `TimeoutError` 锁竞态、`_execute` 的 `ArithmeticError` 账户不变量、无消息的 bare `raise`/`raise ValueError()`、`Trusted audit`/`trusted audit`/`Invalid trusted…` 内部受信上下文、`Invalid episode storage path`/`Invalid paper storage path`。这些没有正常 CLI 参数路径，但其中“损坏 fixture/种子状态”类**可能**可由负向 case 触发；用户审阅时若发现某条可 CLI 触发，应改为补 case/绑定而不是 waive。

### 4.1 `src/qagent/__main__.py`（1 条）

```text
error:src/qagent/__main__.py#(module):raise SystemExit(main())
```

### 4.2 `src/qagent/agent.py`（8 条）

```text
error:src/qagent/agent.py#compress_memory:raise
error:src/qagent/agent.py#compress_memory:raise KeyboardInterrupt()
error:src/qagent/agent.py#compress_memory:raise KeyboardInterrupt()~2
error:src/qagent/agent.py#run_research:raise KeyboardInterrupt()
error:src/qagent/agent.py#run_research:raise KeyboardInterrupt()~2
error:src/qagent/agent.py#run_research:raise KeyboardInterrupt()~3
error:src/qagent/agent.py#streamed_message:raise KeyboardInterrupt()
error:src/qagent/agent.py#streamed_message:raise KeyboardInterrupt()~2
```

### 4.3 `src/qagent/backtest.py`（2 条）

```text
error:src/qagent/backtest.py#run_backtest:raise
error:src/qagent/backtest.py#simulate:raise ArithmeticError("Portfolio violated long-only/shared-c
```

### 4.4 `src/qagent/cli.py`（4 条）

```text
error:src/qagent/cli.py#_direct_plan:raise
error:src/qagent/cli.py#main:raise
error:src/qagent/cli.py#main:raise~2
error:src/qagent/cli.py#main:raise~3
```

### 4.5 `src/qagent/data.py`（1 条）

```text
error:src/qagent/data.py#_call:raise TimeoutError(f"AKShare {name} exceeded {CALL_TIMEOUT}s
```

### 4.6 `src/qagent/episode.py`（7 条）

```text
error:src/qagent/episode.py#_audit_value:raise ValueError("Trusted audit context exceeds JSON bounds"
error:src/qagent/episode.py#_audit_value:raise ValueError("Trusted audit context must be an object")
error:src/qagent/episode.py#_execute:raise ArithmeticError("Episode account constraint violated")
error:src/qagent/episode.py#_folder:raise ValueError("Invalid episode storage path")
error:src/qagent/episode.py#_locked:raise TimeoutError("Episode is busy") from None
error:src/qagent/episode.py#_locked:raise ValueError("Invalid episode storage path")
error:src/qagent/episode.py#_path:raise ValueError("Invalid episode storage path")
```

### 4.7 `src/qagent/materials.py`（4 条）

```text
error:src/qagent/materials.py#_PinnedConnection.connect:raise
error:src/qagent/materials.py#_fetch:raise TimeoutError("Material download timed out")
error:src/qagent/materials.py#_fetch:raise TimeoutError("Material download timed out")~2
error:src/qagent/materials.py#read_material:raise TimeoutError("Material fetch or parsing exceeded 20s")
```

### 4.8 `src/qagent/paper.py`（9 条）

```text
error:src/qagent/paper.py#_execute:raise ArithmeticError("Paper account constraint violated")
error:src/qagent/paper.py#_folder:raise ValueError("Invalid paper storage path")
error:src/qagent/paper.py#_locked:raise TimeoutError("Paper session is busy") from None
error:src/qagent/paper.py#_locked:raise ValueError("Invalid paper storage path")
error:src/qagent/paper.py#_path:raise ValueError("Invalid paper storage path")
error:src/qagent/paper.py#step_session:raise ValueError("Invalid trusted paper audit context")
error:src/qagent/paper.py#step_session:raise ValueError("Invalid trusted paper audit context")~2
error:src/qagent/paper.py#step_session:raise ValueError("Invalid trusted paper observation date")
error:src/qagent/paper.py#step_session:raise ValueError("Invalid trusted paper prompt version")
```

统一理由草案：

```text
内部不变量/中断/锁竞态/受信上下文/损坏存储防御性错误，无正常 CLI 输入路径可触发；经用户逐条复核后确认不可由 CLI 负向 case 触发则 waive（若可触发须改为补 case 或绑定）。
```

命令草案（**逐条复核后**再使用；下面合并了所有候选，执行前请先删去你决定改为补 case 的 id）：

```powershell
rust-anything obligations waive 'error:src/qagent/__main__.py#(module):raise SystemExit(main())' 'error:src/qagent/agent.py#compress_memory:raise' 'error:src/qagent/agent.py#compress_memory:raise KeyboardInterrupt()' 'error:src/qagent/agent.py#compress_memory:raise KeyboardInterrupt()~2' 'error:src/qagent/agent.py#run_research:raise KeyboardInterrupt()' 'error:src/qagent/agent.py#run_research:raise KeyboardInterrupt()~2' 'error:src/qagent/agent.py#run_research:raise KeyboardInterrupt()~3' 'error:src/qagent/agent.py#streamed_message:raise KeyboardInterrupt()' 'error:src/qagent/agent.py#streamed_message:raise KeyboardInterrupt()~2' 'error:src/qagent/backtest.py#run_backtest:raise' 'error:src/qagent/backtest.py#simulate:raise ArithmeticError("Portfolio violated long-only/shared-c' 'error:src/qagent/cli.py#_direct_plan:raise' 'error:src/qagent/cli.py#main:raise' 'error:src/qagent/cli.py#main:raise~2' 'error:src/qagent/cli.py#main:raise~3' 'error:src/qagent/data.py#_call:raise TimeoutError(f"AKShare {name} exceeded {CALL_TIMEOUT}s' 'error:src/qagent/episode.py#_audit_value:raise ValueError("Trusted audit context exceeds JSON bounds"' 'error:src/qagent/episode.py#_audit_value:raise ValueError("Trusted audit context must be an object")' 'error:src/qagent/episode.py#_execute:raise ArithmeticError("Episode account constraint violated")' 'error:src/qagent/episode.py#_folder:raise ValueError("Invalid episode storage path")' 'error:src/qagent/episode.py#_locked:raise TimeoutError("Episode is busy") from None' 'error:src/qagent/episode.py#_locked:raise ValueError("Invalid episode storage path")' 'error:src/qagent/episode.py#_path:raise ValueError("Invalid episode storage path")' 'error:src/qagent/materials.py#_PinnedConnection.connect:raise' 'error:src/qagent/materials.py#_fetch:raise TimeoutError("Material download timed out")' 'error:src/qagent/materials.py#_fetch:raise TimeoutError("Material download timed out")~2' 'error:src/qagent/materials.py#read_material:raise TimeoutError("Material fetch or parsing exceeded 20s")' 'error:src/qagent/paper.py#_execute:raise ArithmeticError("Paper account constraint violated")' 'error:src/qagent/paper.py#_folder:raise ValueError("Invalid paper storage path")' 'error:src/qagent/paper.py#_locked:raise TimeoutError("Paper session is busy") from None' 'error:src/qagent/paper.py#_locked:raise ValueError("Invalid paper storage path")' 'error:src/qagent/paper.py#_path:raise ValueError("Invalid paper storage path")' 'error:src/qagent/paper.py#step_session:raise ValueError("Invalid trusted paper audit context")' 'error:src/qagent/paper.py#step_session:raise ValueError("Invalid trusted paper audit context")~2' 'error:src/qagent/paper.py#step_session:raise ValueError("Invalid trusted paper observation date")' 'error:src/qagent/paper.py#step_session:raise ValueError("Invalid trusted paper prompt version")' --reason '内部不变量/中断/锁竞态/受信上下文/损坏存储防御性错误，无正常 CLI 输入路径可触发；经用户逐条复核后确认不可由 CLI 负向 case 触发则 waive（若可触发须改为补 case 或绑定）。' --repo '<repo>'
```

---

**不可 waive、改用 case/绑定的 in-scope 部分（不在本文件展开）**：99 个直接端口可调用/方法（可绑/补 case 约 65–80，其余逐项判定）、320 个 error-path 中约 90–110 个 CLI 可达、7 个 command（5 可绑定 + 2 需补 case）、50 个 flag（37 有现有 case 可绑、13 需补 case）；详见 `OBLIGATIONS-PLAN.md` §2、§B 的 25–35 条新增 app case 清单。

## 5. 6 个 family 的 attest 草案（精确 family 名）

`attest` 不能 waive family；family 的 `state` 不是 `complete`（或 attestation 指纹不匹配）就阻塞 `app lift`。**只能在所有补 case/绑定/waive 完成、ledger 不再变化后执行**（attestation 保存 ledger 指纹，family 条目/listed-unlisted 一变即失效）。family 精确名来自 `--check --json`：`export`、`command`、`flag`、`route`、`env`、`error-path`。

### 5.1 `attest export`（当前 partial，listed 266，unlisted 2）

- 现状依据：2 sites could not be enumerated (first at bin/bootstrap.cjs:1)

理由草案：

```text
export family 仍为 partial：4 个 Node/JS 启动器文件（bin/bootstrap.cjs、bin/qagent.cjs、tests/npm-bootstrap.test.cjs 及另 1 个）未被 Python 扫描读取（unlisted 1 site）；ADR-001 已确认 Node/npm 启动器不移植，TUI/Feishu/scripts 导出按 waiver 处理；已有 101 个 app case 覆盖 qagent CLI 行为。
```

```powershell
rust-anything obligations attest export --reason 'export family 仍为 partial：4 个 Node/JS 启动器文件（bin/bootstrap.cjs、bin/qagent.cjs、tests/npm-bootstrap.test.cjs 及另 1 个）未被 Python 扫描读取（unlisted 1 site）；ADR-001 已确认 Node/npm 启动器不移植，TUI/Feishu/scripts 导出按 waiver 处理；已有 101 个 app case 覆盖 qagent CLI 行为。' --repo '<repo>'
```

### 5.2 `attest command`（当前 partial，listed 23，unlisted 14）

- 现状依据：14 sites could not be enumerated (first at bin/bootstrap.cjs:1)

理由草案：

```text
command family 仍为 partial：13 个 unlisted site 来自 4 个未读取的 JS/Node 启动器文件与 Python 未知包（pandas/openai/vectorbt/akshare/lark_oapi/textual）、argparse parser 存入集合（ask/chat）、sys.argv 直读等 unresolved 扫描盲区；qagent 纯 Rust CLI 的命令集合以 cli.py argparse 声明与 app cases 为准，Node 启动器不移植。
```

```powershell
rust-anything obligations attest command --reason 'command family 仍为 partial：13 个 unlisted site 来自 4 个未读取的 JS/Node 启动器文件与 Python 未知包（pandas/openai/vectorbt/akshare/lark_oapi/textual）、argparse parser 存入集合（ask/chat）、sys.argv 直读等 unresolved 扫描盲区；qagent 纯 Rust CLI 的命令集合以 cli.py argparse 声明与 app cases 为准，Node 启动器不移植。' --repo '<repo>'
```

### 5.3 `attest flag`（当前 partial，listed 66，unlisted 14）

- 现状依据：14 sites could not be enumerated (first at bin/bootstrap.cjs:1)

理由草案：

```text
flag family 仍为 partial：13 个 unlisted site 与 66 条 listed flag 的声明未读均来自同一组 JS/未知包/argparse 集合扫描盲区；qagent cli.py 的 50 个 flag/位置参数已逐条以现有 case 绑定和/或补 case 处理（见 proposed bindings 与 PLAN §B），scripts 与 Node 启动器不移植。
```

```powershell
rust-anything obligations attest flag --reason 'flag family 仍为 partial：13 个 unlisted site 与 66 条 listed flag 的声明未读均来自同一组 JS/未知包/argparse 集合扫描盲区；qagent cli.py 的 50 个 flag/位置参数已逐条以现有 case 绑定和/或补 case 处理（见 proposed bindings 与 PLAN §B），scripts 与 Node 启动器不移植。' --repo '<repo>'
```

### 5.4 `attest route`（当前 unknown，listed 0，unlisted 8）

- 现状依据：8 sites could not be enumerated (first at bin/bootstrap.cjs:1)

理由草案：

```text
qagent 是本地 CLI，无 HTTP route；route family 0 listed、7 unlisted，unlisted 均来自未读取的 JS/Node 启动器文件，按 ADR-001 不移植。
```

```powershell
rust-anything obligations attest route --reason 'qagent 是本地 CLI，无 HTTP route；route family 0 listed、7 unlisted，unlisted 均来自未读取的 JS/Node 启动器文件，按 ADR-001 不移植。' --repo '<repo>'
```

### 5.5 `attest env`（当前 partial，listed 14，unlisted 21）

- 现状依据：21 sites could not be enumerated (first at bin/bootstrap.cjs:1)

理由草案：

```text
env family 仍为 partial：20 个 unlisted site 来自 4 个 JS 文件、未知 Python 包、expanduser 路径与非字面量变量名；14 条 listed env 中 LLM_*/QAGENT_* 已由 case 覆盖，FEISHU_*/平台 scripts env 按 waiver 处理，纯 Rust 侧以 QAGENT_HOME/标准库平台路径与 ADR 为准。
```

```powershell
rust-anything obligations attest env --reason 'env family 仍为 partial：20 个 unlisted site 来自 4 个 JS 文件、未知 Python 包、expanduser 路径与非字面量变量名；14 条 listed env 中 LLM_*/QAGENT_* 已由 case 覆盖，FEISHU_*/平台 scripts env 按 waiver 处理，纯 Rust 侧以 QAGENT_HOME/标准库平台路径与 ADR 为准。' --repo '<repo>'
```

### 5.6 `attest error-path`（当前 partial，listed 374，unlisted 2）

- 现状依据：2 sites could not be scanned, so error paths may be missing (first at bin/bootstrap.cjs:1)

理由草案：

```text
error-path family 仍为 partial：1 个 unlisted site 来自未读取的 JS/Node 启动器文件；src/qagent 的 374 条 listed error-path 已按 CLI 可达性分别以 case 绑定、补 case 或逐项 waive 处理（未自动 waive 可达项），Node 启动器不移植。
```

```powershell
rust-anything obligations attest error-path --reason 'error-path family 仍为 partial：1 个 unlisted site 来自未读取的 JS/Node 启动器文件；src/qagent 的 374 条 listed error-path 已按 CLI 可达性分别以 case 绑定、补 case 或逐项 waive 处理（未自动 waive 可达项），Node 启动器不移植。' --repo '<repo>'
```

## 6. 15 条已核实的 `[[bind]]` 示例（proposed，未激活）

文件：`rust/obligations-bindings.proposed.toml`（带 `proposed` 后缀，**不是** active `rust/obligations-bindings.toml`；未生效）。15 条 obligation 在当前 680 uncovered 集合内且互不重复；每个 `cli:` case 存在并已核对录制输出/argv/退出码，每个 `unit:rust/<crate>:<line>` 已核对该行 `cases.jsonl` 的 error 文本确实包含 obligation 的消息。绑定 schema 已按 `OBLIGATIONS-PLAN.md` §1 在 scratch 验证（合法绑定使 uncovered 680→679；显式绑定允许 exit≠0 的 failed case，前提是确实到达该 raise）。

预期效果（若 ledger 不变且用户批准后复制为 active）：在 101-case 初稿快照为 uncovered **680 → 665**；在 109-case 复核快照实测为 **677 → 662**（15/15 消去，无新增 uncovered，见 §8）。flag 全部 66 条因“声明未读”必须显式绑定，本草案只示范 8 条最确定 flag。其余可绑定候选（37 flags、5 commands、~21 CLI error、6 unit error、export 映射）见 PLAN §2，待下一批扩展。
| # | obligation id | case ref | 核实依据 |
|---|---|---|---|
| 1 | `flag:src/qagent/cli.py#backtest/--symbols` | `cli:backtest-default-fixture` | 该 case argv 为 `backtest --symbols 510300 513100 512480 --start … --end …`，exit 0；实参包含 --symbols。 |
| 2 | `flag:src/qagent/cli.py#backtest/--start` | `cli:backtest-default-fixture` | 同上 argv 实参包含 `--start 2026-07-01`，exit 0。 |
| 3 | `flag:src/qagent/cli.py#backtest/--end` | `cli:backtest-default-fixture` | 同上 argv 实参包含 `--end 2026-09-30`，exit 0。 |
| 4 | `flag:src/qagent/cli.py#plan/--cash` | `cli:plan-rebalance-fixture` | argv 为 `plan --cash 10000 --position …`，exit 0；实参包含 --cash。 |
| 5 | `flag:src/qagent/cli.py#paper run/--steps` | `cli:paper-run-fixture` | argv 为 `paper run <id> --steps 1`，exit 0；实参包含 --steps。 |
| 6 | `flag:src/qagent/cli.py#paper run/<id>` | `cli:paper-run-fixture` | 同上 argv 的位置参数 `<id>` 被 `paper run` 使用，exit 0。 |
| 7 | `flag:src/qagent/cli.py#episode run/--stream` | `cli:episode-run-stream-fixture` | argv 为 `episode run … --stream`，exit 0；实参包含 --stream。 |
| 8 | `flag:src/qagent/cli.py#runs show/<id>` | `cli:runs-show-seeded-fixture` | argv 为 `runs show run-mem-valid`，exit 0；位置参数 `<id>` 被 `runs show` 使用。 |
| 9 | `command:src/qagent/cli.py#runs` | `cli:runs-list-empty` | 执行 `runs list`（runs 命令的子命令，exit 0）；parent 条目未被自动读，因 ledger 未把 list/show 视为 parent 自动匹配证据。 |
| 10 | `command:src/qagent/cli.py#paper` | `cli:paper-list-empty` | 执行 `paper list`（paper 命令的子命令，exit 0）；parent 条目只因仅有 exit 2 help case 未被自动读。 |
| 11 | `error:src/qagent/agent.py#run_research:raise ValueError("问题须为 1–12000 字符")` | `cli:ask-empty-question` | ask-empty-question argv 为 `ask ''`；stderr 为 `错误: 问题须为 1–12000 字符`，exit 1，确证到达 run_research 的该 raise。 |
| 12 | `error:src/qagent/episode.py#_path:raise ValueError("Invalid episode ID")` | `cli:episode-status-missing` | episode-status-missing stderr 为 `错误: Invalid episode ID`，exit 1，确证到达 episode._path 该 raise。 |
| 13 | `error:src/qagent/paper.py#_path:raise ValueError("Invalid paper session ID")` | `cli:paper-status-missing` | paper-status-missing stderr 为 `错误: Invalid paper session ID`，exit 1，确证到达 paper._path 该 raise。 |
| 14 | `error:src/qagent/store.py#Store.get_run:raise ValueError("运行不存在")` | `cli:runs-show-missing` | runs-show-missing stderr 为 `错误: 运行不存在`，exit 1，确证到达 Store.get_run 该 raise。 |
| 15 | `error:src/qagent/planning.py#validate_portfolio:raise ValueError("as_of 须为带时区的 ISO 时间") from None` | `unit:rust/planning:254` | planning/cases.jsonl 第 254 行的 error 为 `ValueError: as_of 须为带时区的 ISO 时间`，对应本条 error 记录。 |

应用步骤（需用户批准）：

1) `obligations --evidence --write` 刷新（app-agent 仍在加 case；若 id/case 行号变化则重核，尤其 `unit:rust/planning:254` 行号）；2) 审阅 15 条 reason 与 case 后，将 `rust/obligations-bindings.proposed.toml` 复制为 `rust/obligations-bindings.toml`；3) 运行 `obligations --check --json` 确认 uncovered 减 15（680→665）且无 validation error；4) 再按 §1–§4 的 waive、§5 的 attest 顺序收尾。

## 7. 未做/下一步/风险

- **未做**：未执行 `waive`/`attest`；未创建 active `obligations-bindings.toml`；未改源码/tests/旧录制；未 commit/push。本轮按要求不做大规模 scratch 验证；schema 结论引用 `OBLIGATIONS-PLAN.md` §1（已实测）与 `obligations --help`/内置文档。`rust/OBLIGATIONS.json`、`rust/OBLIGATIONS.evidence.json` 为诊断快照（untracked）。
- **live drift**：分析期间 app cases 97→101；本快照 101。执行前必须刷新 evidence；`attest` 的 fingerprint 随 ledger 变化失效，放最后；`unit:rust/<crate>:<line>` 行号随 `cases.jsonl` 变化，复制前重核。
- **剩余未展开项**：in-scope 99 可调用/方法、320 error-path 中的 CLI 可达约 90–110、13 个缺 case flag、2 个缺 case command（memory add/edit）需按 PLAN §2.B 补 25–35 条 app case（P 8 + N 约 17–25）+ 后续 bindings。工作量：本提案执行（waive/attest/15 bindings）+ 补 case/绑定收尾估计 3–5 人日 + 用户评审；不含 `LIFT-BLOCKERS.md` 的 paper F1–F4/打包等。
- **风险**：不得用 `*` 掩未经审阅的 id；不得把 failed/未到达 case 绑到未真实触发的 error-path；`waive` 的 in-scope/internal 36 条须逐条确认；`attest` 是对扫描盲区的正式声明而非“已穷尽”证明（unresolved 55 条含未知包/argparse 集合/sys.argv/expanduser）。

## 8. 绑定验证结果（2026-12-23，临时副本实测）

**只读/不污染仓库**：真实仓库未创建 `rust/obligations-bindings.toml`、未写 `obligations-decisions.toml`、未执行 waive/attest；真实 `obligations --check` 仍为 683 block（677 uncovered + 6 family）。验证副本：`%TEMP%\oblig-bind-verify\repo`（从最新仓库复制 `src/scripts/bin/tests/rust`，排除 target/.git 等；不含旧提案的临时 bindings）；bash/PowerShell 命令：

```powershell
# 1) 刷新正式 evidence 快照（仅写 rust/OBLIGATIONS*.json 诊断文件）
rust-anything obligations "<repo>" --evidence --write
# 2) 复制最新仓库到临时副本（排除 target），得到 baseline
rust-anything obligations "%TEMP%\oblig-bind-verify\repo" --check --json > vfy_before.json
# 3) 仅在副本中把 proposed 复制为 active 再 check
Copy-Item rust\obligations-bindings.proposed.toml "%TEMP%\oblig-bind-verify\repo\rust\obligations-bindings.toml"
rust-anything obligations "%TEMP%\oblig-bind-verify\repo" --check --json > vfy_after.json   # exit 1（仍有其它 blocker）
# 4) 变量 diff：before/after uncovered 差集 + 每条 [[bind]] 逐项核对；随后删除副本中的 active bindings 文件
```

**快照与总变化**（exe 直接调用、PATH 前置 `F:\环境\rust\cargo\bin`、清代理）：
| 项目 | baseline（副本，未加 bindings） | 应用 proposed bindings 后（副本） | 真实仓库（未加 bindings） |
|---|---:|---:|---:|
| CLI app cases | 109 | 109 | 109 |
| matched obligations | 66 | 81（+15） | 66 |
| **uncovered** | **677** | **662** | 677 |
| family blockers | 6 | 6 | 6 |
| **block `app lift`** | **683** | **668** | 683 |
| `obligations --check` exit | 1 | 1（其余 blocker 仍在） | 1 |
| validation errors | 0 | **0**（15 条全部被接受） | — |

- 差集核对：`before_uncovered - after_uncovered` = **15 条，恰好等于 15 个 `[[bind]]` 的 obligation id**；`after_uncovered - before_uncovered` = **0**；15 条在 baseline 均为 uncovered（不存在对已 matched 的无效绑定）；副本 `rust/obligations-bindings.toml` 运行后已删除，真实仓库无 active bindings（`Get-ChildItem rust -Filter 'obligations*'` 仅有 PLAN/PROPOSAL/OBLIGATIONS*.json/proposed TOML）。
- 快照变化：复核时 app-agent 已把 cases 从 101 增到 109；command 自动匹配增加（ask、memory add、memory edit 等现为 matched），复核前 command uncovered 为 `episode`、`memory`、`paper`、`runs` 4 条；本节两条 command 绑定（`paper`、`runs`）仍在 baseline 中为 uncovered，绑定后消去，剩余 command uncovered 为 `episode`、`memory`（需后续绑定现有 episode/memory case 或补 case）。初稿 101 快照的 680/686 与复核 677/683 的差异来自 app-agent 新 case，非本 plan 修改。

**逐条核对（15/15 有效；args/退出码/stderr 来自 109-case 快照录制，unit 行来自 planning/cases.jsonl 当前 447 行）**：
| # | obligation id | case ref | 核实证据（实际录制） | 绑定后 |
|---|---|---|---|---|
| 1 | `flag:src/qagent/cli.py#backtest/--symbols` | `cli:backtest-default-fixture` | args=`backtest --symbols 510300 513100 512480 --start 2026-07-01 --end 2026-09-30`，exit 0 | removed |
| 2 | `flag:src/qagent/cli.py#backtest/--start` | `cli:backtest-default-fixture` | 同上 argv 含 `--start 2026-07-01`，exit 0 | removed |
| 3 | `flag:src/qagent/cli.py#backtest/--end` | `cli:backtest-default-fixture` | 同上 argv 含 `--end 2026-09-30`，exit 0 | removed |
| 4 | `flag:src/qagent/cli.py#plan/--cash` | `cli:plan-rebalance-fixture` | args=`plan --cash 10000 --position 513100:5000:5000 --position 510300:200:200`，exit 0 | removed |
| 5 | `flag:src/qagent/cli.py#paper run/--steps` | `cli:paper-run-fixture` | args=`paper run 0a000000000000000000000000000001 --steps 1`，exit 0 | removed |
| 6 | `flag:src/qagent/cli.py#paper run/<id>` | `cli:paper-run-fixture` | 同上 argv 位置参数 `<id>` 被 `paper run` 使用，exit 0 | removed |
| 7 | `flag:src/qagent/cli.py#episode run/--stream` | `cli:episode-run-stream-fixture` | args=`episode run e2000000000000000000000000000002 --steps 1 --stream`，exit 0 | removed |
| 8 | `flag:src/qagent/cli.py#runs show/<id>` | `cli:runs-show-seeded-fixture` | args=`runs show run-mem-valid`，exit 0 | removed |
| 9 | `command:src/qagent/cli.py#runs` | `cli:runs-list-empty` | args=`runs list`，exit 0；parent `runs` 命令入口被调用（子命令 list 已声明） | removed |
| 10 | `command:src/qagent/cli.py#paper` | `cli:paper-list-empty` | args=`paper list`，exit 0；parent `paper` 命令入口被调用（子命令 list 已声明） | removed |
| 11 | `error:src/qagent/agent.py#run_research:raise ValueError("问题须为 1–12000 字符")` | `cli:ask-empty-question` | args=`ask ''`，exit 1，stderr=`错误: 问题须为 1–12000 字符`；`cli.py:324` ask 调 `run_research`，`agent.py:662` 为该 raise | removed |
| 12 | `error:src/qagent/episode.py#_path:raise ValueError("Invalid episode ID")` | `cli:episode-status-missing` | args=`episode status nonexistent`，exit 1，stderr=`错误: Invalid episode ID`；`episode.py#_path` 对该 ID 抛此消息 | removed |
| 13 | `error:src/qagent/paper.py#_path:raise ValueError("Invalid paper session ID")` | `cli:paper-status-missing` | args=`paper status nonexistent`，exit 1，stderr=`错误: Invalid paper session ID`；`paper.py#_path` 对该 ID 抛此消息 | removed |
| 14 | `error:src/qagent/store.py#Store.get_run:raise ValueError("运行不存在")` | `cli:runs-show-missing` | args=`runs show nonexistent`，exit 1，stderr=`错误: 运行不存在`；`cli.py:424` runs show 调 `store.get_run`，`store.py` `get_run` 在缺失行时抛此消息（`finish_run` 也有同文案但未调用） | removed |
| 15 | `error:src/qagent/planning.py#validate_portfolio:raise ValueError("as_of 须为带时区的 ISO 时间") from None` | `unit:rust/planning:254` | `rust/planning/cases.jsonl` 共 447 行；第 254 行 `fn=validate_portfolio`，`error=ValueError: as_of 须为带时区的 ISO 时间`；与 obligation 消息一致 | removed |

**未验证/风险（需用户/后续注意）**：

- **语义判断项**：#9/#10 用子命令 case 绑定 parent command（`runs list`/`paper list`）——CLI 入口确实调用 `runs`/`paper` 并成功 exit 0，且扫描器未把 parent 与子命令关联为自动匹配；若审阅者认为 parent 命令需要“裸命令或同层处理”的更直接 case，则不应使用这两条绑定（可改为补 `runs`/`paper` 相关 case 或单独 waive）。#14 的 `Store.finish_run` 也有相同错误文本但本绑定只指向 `get_run`（`runs show` 不调用 `finish_run`），故未绑 `finish_run`（将来例如 `memory export`/episode run 再绑定）。
- **`flag` 绑定性质**：66 条 flag 因为扫描器未读 `bin/bootstrap.cjs` 等 4 个 JS 文件的声明而**全部**无法自动 matched；本节 8 条 flag 都是“该 case argv 实际传入该 flag 且命令成功（exit 0）”，属显式绑定，不会自动发生。剩余 42 条 qagent flag 仍需按 `OBLIGATIONS-PLAN.md` §2 的 37+13 映射逐条批准（其中 13 条无现有 case 需新增 case）。
- **`unit:` 行号脆弱**：`unit:rust/planning:254` 依赖 `rust/planning/cases.jsonl` 行号与内容不变；若后续往该文件插行/重排/重录，须重核行号；app-agent 继续新增 app case、或重录/重命名 case 也会使 `cli:` 绑定/行号失效。执行前必须重跑 `obligations --evidence --write` 并复核本表 15 条（尤其 command/parent 与 unit 行）。
- **obligation id 依赖 ledger**：15 条 id 来自 2026-12-23 的 evidence 快照；若 app-agent 新增 case 使其中某条变成 matched（例如新增 `ask` exit-0 case 覆盖 `ask/<question>` 或 question 长度错误、新增 runs/paper 裸命令 case 使 parent command 自动 matched），该绑定仍合法但**不再减少** uncovered（本副本实测 15/15 当前均未自动 matched）。
- **未在副本中验证的部分**：本验证只覆盖 `rust/obligations-bindings.proposed.toml` 的 15 条；其余 waive/attest 草案（§1–§5）**未执行、未在副本中验证**（本轮按要求不做大规模 scratch、不执行 waive/attest）。`attest` 的 fingerprint 会随 ledger 改变，必须等所有 case/binding/waive 完成后最后执行。`OBLIGATIONS*.json` 是 untracked 诊断快照；`obligations-bindings.proposed.toml` 为 proposed 文件，不是 active binding。

## 9. 扩展绑定结果（2026-12-23，102 条，临时副本实测）

**状态**：`rust/obligations-bindings.proposed.toml` 已由 15 条扩展为 **102 条**（proposed，未激活）；真实仓库仍无 `rust/obligations-bindings.toml`/`obligations-decisions.toml`，未执行 waive/attest，未改源码/tests/旧 case。

**快照漂移**：case-recorder 在本任务期间继续加 case：101 → 109 → 125 → **134**（本轮开始时 125；写入 TOML 时仓库 134；验证副本已重建为 134）。最终 evidence 仍为 **677 uncovered / 683 block / 66 matched / 134 CLI cases**（新增负向 case 多为 exit≠0，不自动 matched）。§8 的 15 条结果对应旧 109 快照；本节 §9 取代之。

### 9.1 构成
| 类别 | 条数 | 说明 |
|---|---:|---|
| flag | 50 | qagent cli.py 全部 50 条 listed flag/位置参数；45 条 exit-0 case 正向行使，5 条由失败 case 行使（见下） |
| command | 4 | 剩余全部 4 条 parent command（episode/memory/paper/runs），均绑定其子命令 exit-0 case |
| error-path (CLI) | 27 | 2026-12-23 新增负向 N case + 旧错误 case；每条 stderr 精确匹配 raise 文本 |
| error-path (unit) | 6 | `unit:rust/planning|strategy|trajectory:<line>`；逐条核对 cases.jsonl 行号、fn、error 文本 |
| export | 15 | 仅绑定有 cli.py/调用链证据的函数；常量、Feishu-only、内部 helper 一律不绑 |
| **合计** | **102** | 覆盖 67 个不同 case；其中 32 条使用 exit≠0 case（27 error + 5 flag） |

**验证方式**：从最新仓库（134 cases）复制 `src/scripts/bin/tests/rust` 到 `%TEMP%\oblig-bind-verify\repo` → baseline `obligations --check --json`（677 uncovered/683 block）→ 仅在副本复制 proposed 为 `rust/obligations-bindings.toml` → 再 `--check --json` → 差集核对 → 删除副本 active bindings。中间第一次用 125-case 旧副本 check 时报 3 个 `case does not exist`（`backtest-short-evaluation`、`episode-run-steps-too-many`、`memory-export-legacy-no-state`，均为 recorder 在 125 快照后新增），同步副本到 134 后即全部通过；这 3 条绑定依赖新 case 存在。
| 项目 | baseline（副本，未加 bindings） | 应用 102 条后（副本） | 真实仓库（未加 bindings） |
|---|---:|---:|---:|
| CLI app cases | 134 | 134 | 134 |
| matched | 66 | 168（+102） | 66 |
| **uncovered** | **677** | **575** | 677 |
| family blockers | 6 | 6 | 6 |
| **block `app lift`** | **683** | **581** | 683 |
| validation errors | 0 | **0** | — |
| `--check` exit | 1 | 1（剩余 blocker） | 1 |

- 差集：`before−after` = **102 条 = 绑定 id 全集**；`after−before` = **0**；102/102 在 baseline 均为 uncovered 并被消去（无对已 matched 的无效绑定，无 id 重复）。family 状态仍 6 个 partial/unknown（binding 不改变 family）。

### 9.2 各类别逐条证据（摘要；完整 reason 见 TOML 每条 `[[bind]]`）

#### 9.2.1 flag（50/50；全部 qagent 可见 flag）

TOML 中每条 reason 都写明 case argv、exit code、以及 flag 是否在实参中。45 条为 exit-0 正向行使；5 条失败 case 行使：

- `flag:src/qagent/cli.py#--portfolio` → `cli:ask-invalid-portfolio-cash`：exit 1，argv=`['ask', 'hello', '--portfolio', '{"cash": -1, "positions": []}']`，stderr 末行 `错误: cash 必须是有限的非负数，且不超过 1e+10`。
- `flag:src/qagent/cli.py#ask/--file` → `cli:argparse-missing-option-value`：exit 2，argv=`['ask', '--file']`，stderr 末行 `qagent ask: error: argument --file: expected one argument`。
- `flag:src/qagent/cli.py#backtest/--lookback` → `cli:argparse-invalid-choice`：exit 2，argv=`['backtest', '--symbols', '510300', '--start', '2026-01-01', '--end', '2026-02-01', '--lookback', '30']`，stderr 末行 `qagent backtest: error: argument --lookback: invalid choice: '30' (choose from 20, 60, 120)`。
- `flag:src/qagent/cli.py#episode create/--initial-cash` → `cli:episode-create-invalid-cash`：exit 1，argv=`['episode', 'create', '--start', '2026-04-13', '--end', '2026-04-17', '--source', 'akshare', '--initial-cash', '0', '--event', '合成事件线索', '--hypothesis', '合成待验证假设']`，stderr 末行 `错误: initial_cash must be positive and at most 1000000000`。
- `flag:src/qagent/cli.py#episode run/--continue-after-partial` → `cli:episode-run-continue-after-partial`：exit 1，argv=`['episode', 'run', 'e2000000000000000000000000000002', '--steps', '2', '--continue-after-partial']`。

其余 45 条（exit 0）映射摘要：`--no-thinking`→`cli:chat-file-fixture`；`ask/<question>`→`cli:ask-fixture`；`backtest/--end`→`cli:backtest-default-fixture`；`backtest/--initial-cash`→`cli:backtest-options-fixture`；`backtest/--rebalance`→`cli:backtest-options-fixture`；`backtest/--start`→`cli:backtest-default-fixture`；`backtest/--symbols`→`cli:backtest-default-fixture`；`backtest/--top-k`→`cli:backtest-options-fixture`；`chat/--file`→`cli:chat-file-fixture`；`chat/--plain`→`cli:chat-file-fixture`；`doctor/--online`→`cli:doctor-online-fixture`；`episode create/--end`→`cli:episode-create-fixture`；`episode create/--event`→`cli:episode-create-fixture`；`episode create/--hypothesis`→`cli:episode-create-fixture`；`episode create/--source`→`cli:episode-create-fixture`；`episode create/--source-packet`→`cli:episode-create-options-fixture`；`episode create/--start`→`cli:episode-create-fixture`；`episode create/--symbols`→`cli:episode-create-options-fixture`；`episode run/--steps`→`cli:episode-run-fixture`；`episode run/--stream`→`cli:episode-run-stream-fixture`；`episode run/<id>`→`cli:episode-run-fixture`；`episode/<id>`→`cli:episode-assess-active`；`memory add/--category`→`cli:memory-add-fixture`；`memory add/<text>`→`cli:memory-add-fixture`；`memory edit/<id>`→`cli:memory-edit-fixture`；`memory edit/<text>`→`cli:memory-edit-fixture`；`memory/<id>`→`cli:memory-delete-seeded-fixture`；`paper create/--end`→`cli:paper-create-default-fixture`；`paper create/--initial-cash`→`cli:paper-create-options-fixture`；`paper create/--source`→`cli:paper-create-options-fixture`；`paper create/--start`→`cli:paper-create-default-fixture`；`paper export/--limit`→`cli:paper-export-progress-limit-one`；`paper export/<id>`→`cli:paper-export-active`；`paper run/--steps`→`cli:paper-run-fixture`；`paper run/<id>`→`cli:paper-run-fixture`；`paper status/<id>`→`cli:paper-status-active`；`paper step/--action`→`cli:paper-step-completed`；`paper step/--summary`→`cli:paper-step-completed`；`paper step/<id>`→`cli:paper-step-completed`；`plan/--cash`→`cli:plan-fees-fixture`；`plan/--fee-bps`→`cli:plan-fees-fixture`；`plan/--min-fee`→`cli:plan-fees-fixture`；`plan/--position`→`cli:plan-fees-fixture`；`review/<id>`→`cli:review-success-fixture`；`runs show/<id>`→`cli:runs-show-seeded-fixture`。

#### 9.2.2 command（4/4）
| obligation | case | 验证 |
|---|---|---|
| `command:src/qagent/cli.py#episode` | `cli:episode-status-active` | args=`['episode', 'status', 'a1000000000000000000000000000001']`，exit 0；argv=['episode','status','a1000000000000000000000000000001']，exit 0；执行 episode 命令（status 是 cli.py:68 循环声明子命令，ledger 未把 loop 子命令作为 parent 自动匹配证据）。 |
| `command:src/qagent/cli.py#memory` | `cli:memory-list-empty` | args=`['memory', 'list']`，exit 0；argv=['memory','list']，exit 0；执行 memory 命令（list 是 cli.py:81 循环声明子命令，未进 ledger 自动匹配）。 |
| `command:src/qagent/cli.py#paper` | `cli:paper-list-empty` | args=`['paper', 'list']`，exit 0；argv=['paper','list']，exit 0；执行 paper 命令（list 子命令已声明；parent 只因仅有 exit 2 help case 未被自动读）。 |
| `command:src/qagent/cli.py#runs` | `cli:runs-list-empty` | args=`['runs', 'list']`，exit 0；argv=['runs','list']，exit 0；执行 runs 命令（list 子命令已声明；parent 未被自动读）。 |

语义判断：4 条都用“子命令 exit-0 case 行使 parent 命令入口”的方式绑定；扫描器未把 loop 声明的子命令（episode status、memory list 等）当作 parent 自动匹配证据。若审阅者不接受 parent 级绑定，可改为逐条 waive 或补裸命令 case（本副本验证无法替代该判断）。

#### 9.2.3 error-path（CLI，27 条）
| obligation id | case | exit | 证据（stderr 最后一行 / 到达路径） |
|---|---|---:|---|
| `error:src/qagent/agent.py#run_research:raise ValueError("问题须为 1–12000 字符")` | `cli:ask-empty-question` | 1 | `错误: 问题须为 1–12000 字符`；cli.py:324 ask 调 run_research，agent.py:662 raise。 |
| `error:src/qagent/agent.py#client_from_env:raise ValueError("LLM_BASE_URL 须为无内嵌凭据的 HTTPS 或字面回环 IP HTTP ` | `cli:doctor-online-bad-url` | 1 | `错误: LLM_BASE_URL 须为无内嵌凭据的 HTTPS 或字面回环 IP HTTP 地址`；cli.py:121 doctor online 调 client_from_env；agent.py:86 起校验。 |
| `error:src/qagent/agent.py#probe_tools:raise ValueError("模型未通过工具调用能力检查")` | `cli:doctor-online-probe-fail-fixture` | 1 | `错误: 模型未通过工具调用能力检查`；cli.py:124 doctor online 调 probe_tools。 |
| `error:src/qagent/backtest.py#run_backtest:raise ValueError("Invalid rebalance or initial cash")` | `cli:backtest-invalid-cash-zero` | 1 | `错误: Invalid rebalance or initial cash`；cli.py:426-430 backtest 调 run_backtest。 |
| `error:src/qagent/backtest.py#run_backtest:raise ValueError("Need at least four completed evaluation se` | `cli:backtest-short-evaluation` | 1 | `错误: Need at least four completed evaluation sessions`；cli.py:430。 |
| `error:src/qagent/backtest.py#run_backtest:raise ValueError("Specify 2..20 distinct six-digit ETF codes` | `cli:backtest-invalid-symbols-duplicate` | 1 | `错误: Specify 2..20 distinct six-digit ETF codes`；cli.py:430。 |
| `error:src/qagent/backtest.py#run_backtest:raise ValueError("Trading calendar has insufficient warmup")` | `cli:backtest-insufficient-warmup` | 1 | `错误: Trading calendar has insufficient warmup`；cli.py:430。 |
| `error:src/qagent/backtest.py#run_backtest:raise ValueError("start must not exceed end")` | `cli:backtest-start-after-end` | 1 | `错误: start must not exceed end`；cli.py:430（同文案 data.get_disclosures 未被该 case 调用，未绑）。 |
| `error:src/qagent/episode.py#_source_snapshot:raise ValueError("Evidence must be a bounded source list")` | `cli:episode-create-bad-source-packet` | 1 | `错误: Evidence must be a bounded source list`；episode.create_episode 读取 --source-packet → _source_snapshot。 |
| `error:src/qagent/episode.py#create_episode:raise ValueError("Dates must use YYYY-MM-DD") from None` | `cli:episode-create-bad-dates` | 1 | `错误: Dates must use YYYY-MM-DD`；cli.py:242 episode create 调 create_episode。 |
| `error:src/qagent/episode.py#create_episode:raise ValueError("Require 1..5 unique explicit ETF symbols")` | `cli:episode-create-bad-symbols` | 1 | `错误: Require 1..5 unique explicit ETF symbols`；cli.py:242。 |
| `error:src/qagent/episode.py#create_episode:raise ValueError("initial_cash must be positive and at most ` | `cli:episode-create-invalid-cash` | 1 | `错误: initial_cash must be positive and at most 1000000000`；cli.py:242。 |
| `error:src/qagent/episode.py#_load:raise ValueError("Episode unavailable or invalid") from None` | `cli:episode-assess-valid-missing` | 1 | `错误: Episode unavailable or invalid`；cli.py:258 assess 调 episode_trajectory→_load。 |
| `error:src/qagent/episode.py#_path:raise ValueError("Invalid episode ID")` | `cli:episode-status-missing` | 1 | `错误: Invalid episode ID`；argv=['episode', 'status', 'nonexistent']，exit 1，stderr=`错误: Invalid episode ID`；episode._path 对非法 ID 抛此消息。 |
| `error:src/qagent/episode_runner.py#run_episode:raise ValueError("steps must be an integer in 1..150")` | `cli:episode-run-steps-too-many` | 1 | `错误: steps must be an integer in 1..150`；cli.py:260 episode run 调 run_episode。 |
| `error:src/qagent/memory.py#export_memory:raise ValueError("无效的运行 ID")` | `cli:memory-export-empty-id` | 1 | `错误: 无效的运行 ID`；cli.py:418-419 memory export 调 export_memory（同文案 cli.write_report 未被该失败 case 调用，未绑）。 |
| `error:src/qagent/memory.py#export_memory:raise ValueError("这条旧记录没有会话状态")` | `cli:memory-export-legacy-no-state` | 1 | `错误: 这条旧记录没有会话状态`；cli.py:419。 |
| `error:src/qagent/memory.py#_snapshot:raise ValueError("会话状态格式无效，已从运行原文恢复")` | `cli:memory-export-bad-snapshot` | 1 | `错误: 会话状态格式无效，已从运行原文恢复`；export_memory 解析 working_memory 调 _snapshot。 |
| `error:src/qagent/paper.py#_path:raise ValueError("Invalid paper session ID")` | `cli:paper-status-missing` | 1 | `错误: Invalid paper session ID`；cli.py:280 paper status 调 status_session→_path。 |
| `error:src/qagent/paper.py#_load:raise ValueError("Paper session unavailable or invalid") fro` | `cli:paper-status-valid-missing` | 1 | `错误: Paper session unavailable or invalid`；cli.py:280 status_session→_load。 |
| `error:src/qagent/paper.py#get_trajectory:raise ValueError("trajectory limit must be 1..2000")` | `cli:paper-export-limit-zero` | 1 | `错误: trajectory limit must be 1..2000`；cli.py:284 paper export 调 get_trajectory。 |
| `error:src/qagent/paper.py#create_session:raise ValueError(f"{symbol}: paper history unavailable, inco` | `cli:paper-create-tencent-error` | 1 | `错误: 159915: paper history unavailable, incomplete, or invalid; no session created`；paper.py:212-213 create_session 选 --source tencent → get_tencent_history 失败。 |
| `error:src/qagent/planning.py#_number:raise ValueError(f"{label} 必须是有限的非负数，且不超过 {maximum:g}")` | `cli:ask-invalid-portfolio-cash` | 1 | `错误: cash 必须是有限的非负数，且不超过 1e+10`；cli.py:300 ask --portfolio → parse_portfolio 校验 cash。 |
| `error:src/qagent/planning.py#parse_portfolio:raise ValueError('请输入 JSON，例如 {"cash":10000,"positions":[]}'` | `cli:ask-invalid-portfolio-json` | 1 | `错误: 请输入 JSON，例如 {"cash":10000,"positions":[]}`；cli.py:300 parse_portfolio。 |
| `error:src/qagent/store.py#Store._memory:raise ValueError("记忆不存在")` | `cli:memory-approve-missing` | 1 | `错误: 记忆不存在`；argv=['memory', 'approve', 'missing']，exit 1，stderr=`错误: 记忆不存在`；cli memory approve 分支调 store.memory_approve→_memory 抛此消息。 |
| `error:src/qagent/store.py#Store.memory_edit:raise ValueError("记忆不存在")` | `cli:memory-edit-missing` | 1 | `错误: 记忆不存在`；cli.py:413 memory edit 调 memory_edit。 |
| `error:src/qagent/store.py#Store.get_run:raise ValueError("运行不存在")` | `cli:runs-show-missing` | 1 | `错误: 运行不存在`；cli.py:424 runs show 调 store.get_run；同文案 finish_run 未被该 case 调用，未绑。 |

排除的假匹配（未绑定）：`agent.validate` 的 `: expected`/`: invalid choice`（匹配到 argparse 输出，非 validate）；`paper.create_session` 的 Dates 错误（匹配到 episode create case，未调用 paper）；`paper_runner.run_session` steps（匹配到 episode run case）；`cli.write_report` 无效运行 ID（由 memory export 抛，write_report 未被调用）；`data.get_disclosures` start>end（同文案来自 backtest）；`ask-invalid-portfolio-extra` 的“持仓字段仅支持…”（无对应 ledger obligation，`positions` 只是子串碰撞）；`Store.finish_run` 运行不存在（runs show 调 get_run，不调 finish_run）；`Store.memory_edit` 记忆不存在（memory approve 调的是 memory_approve/_memory，不是 memory_edit）；`episode._path`/`paper._path` 的重复匹配（同 obligation 已各绑一次）。

#### 9.2.4 error-path（unit，6 条）
| obligation id | unit ref | cases.jsonl 核实 |
|---|---|---|
| `error:src/qagent/planning.py#validate_portfolio:raise ValueError("as_of 须为带时区的 ISO 时间") from None` | `unit:rust/planning:254` | `rust/planning/cases.jsonl` 共 447 行；第 254 行 fn=validate_portfolio，error=`ValueError: as_of 须为带时区的 ISO 时间`；消息匹配 obligations 的 raise 文本（validate_portfolio:raise ValueError("as_of），行号/内容均为当前录制。 |
| `error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: invalid daily history")` | `unit:rust/strategy:172` | `rust/strategy/cases.jsonl` 共 354 行；第 172 行 fn=validate_frame，error=`ValueError: x: invalid daily history`；消息匹配 obligations 的 raise 文本（validate_frame:raise ValueError(f"{symbol}: invalid daily history），行号/内容均为当前录制。 |
| `error:src/qagent/trajectory.py#_number:raise ValueError(f"{label}: expected finite number in {low}.` | `unit:rust/trajectory:150` | `rust/trajectory/cases.jsonl` 共 338 行；第 150 行 fn=validate_decision，error=`ValueError: risk_plan.max_loss_pct: expected finite number in 0..100`；消息匹配 obligations 的 raise 文本（_number:raise ValueError(f"{label}: expected finite number），行号/内容均为当前录制。 |
| `error:src/qagent/trajectory.py#_object:raise ValueError(f"{label}: unknown or missing fields")` | `unit:rust/trajectory:1` | `rust/trajectory/cases.jsonl` 共 338 行；第 1 行 fn=validate_decision，error=`ValueError: decision: unknown or missing fields`；消息匹配 obligations 的 raise 文本（_object:raise ValueError(f"{label}: unknown or missing fields），行号/内容均为当前录制。 |
| `error:src/qagent/trajectory.py#_refs:raise ValueError(f"{label}: duplicated or unobserved referen` | `unit:rust/trajectory:171` | `rust/trajectory/cases.jsonl` 共 338 行；第 171 行 fn=validate_decision，error=`ValueError: evidence_ids: duplicated or unobserved reference`；消息匹配 obligations 的 raise 文本（_refs:raise ValueError(f"{label}: duplicated），行号/内容均为当前录制。 |
| `error:src/qagent/trajectory.py#_texts:raise ValueError(f"{label}: invalid list length")` | `unit:rust/trajectory:143` | `rust/trajectory/cases.jsonl` 共 338 行；第 143 行 fn=validate_decision，error=`ValueError: evidence_ids: invalid list length`；消息匹配 obligations 的 raise 文本（_texts:raise ValueError(f"{label}: invalid list length），行号/内容均为当前录制。 |

说明：planning `_number`（3-?）与 `parse_portfolio`（请输入 JSON）已分别由 CLI 失败 case `ask-invalid-portfolio-cash`/`ask-invalid-portfolio-json` 绑定（更强：CLI 直达），故 `unit:rust/planning:7`/`:17` 不再重复绑定；expert 未绑（按指示只用 planning/strategy/trajectory）；unit 行号均按当前 `cases.jsonl` 复核（planning 447 行、strategy 354 行、trajectory 338 行）。

#### 9.2.5 export（15 条；仅 CLI 调用链明确行使的函数）
| obligation id | case | 调用链证据（静态源码行） |
|---|---|---|
| `export:src/qagent/backtest.py#run_backtest` | `cli:backtest-default-fixture` | cli.py:426-430 backtest 分支 import 并调用 run_backtest；case argv=['backtest','--symbols',...]，exit 0。 |
| `export:src/qagent/backtest.py#simulate` | `cli:backtest-default-fixture` | backtest.py:129 run_backtest 内调用 simulate(prices, opens, allocation, initial_cash, bps/10000)；由 backtest-default-fixture 的 backtest 调用链行使。 |
| `export:src/qagent/paper.py#create_session` | `cli:paper-create-default-fixture` | cli.py:269 paper create 调 paper.create_session(...)；exit 0。 |
| `export:src/qagent/paper.py#list_sessions` | `cli:paper-list-seeded` | cli.py:278 paper list 调 paper.list_sessions(home)；exit 0。 |
| `export:src/qagent/paper.py#status_session` | `cli:paper-status-active` | cli.py:280 paper status 调 paper.status_session(home, args.id)；exit 0。 |
| `export:src/qagent/paper.py#step_session` | `cli:paper-step-execute` | cli.py:282 paper step 调 paper.step_session(home, args.id, action, summary)；exit 0。 |
| `export:src/qagent/paper.py#get_trajectory` | `cli:paper-export-active` | cli.py:284 paper 调 paper.get_trajectory(home, args.id, limit=args.limit)；exit 0。 |
| `export:src/qagent/episode.py#create_episode` | `cli:episode-create-fixture` | cli.py:242 episode create 调 episode.create_episode(...)；exit 0。 |
| `export:src/qagent/episode.py#episode_trajectory` | `cli:episode-assess-active` | cli.py:258 episode assess 调 episode.episode_trajectory(home, args.id)；exit 0。 |
| `export:src/qagent/episode_runner.py#run_episode` | `cli:episode-run-fixture` | cli.py:260 episode run import 并调用 episode_runner.run_episode(store, args.id, steps=...）；exit 0。 |
| `export:src/qagent/episode_runner.py#export_episode` | `cli:episode-export-active` | cli.py:256 episode 调 episode_runner.export_episode(home, args.id)；exit 0。 |
| `export:src/qagent/store.py#Store.memory_add` | `cli:memory-add-fixture` | cli.py:411 store.memory_add(clean(args.text), category=args.category)；exit 0。 |
| `export:src/qagent/store.py#Store.memory_edit` | `cli:memory-edit-fixture` | cli.py:413 store.memory_edit(args.id, clean(args.text))；exit 0。 |
| `export:src/qagent/agent.py#model_config` | `cli:doctor-env-complete` | cli.py:114 doctor() 调 model_config()；doctor-env-complete exit 0。 |
| `export:src/qagent/agent.py#run_research` | `cli:ask-fixture` | cli.py:324 ask 分支调 run_research(args.question, store, ...)；ask-fixture exit 0。 |

未绑 export：73 常量（建议 waive）、Feishu-only Store 8 方法、内部 helper/未被当前 case 行使的函数（如 materials.read_material 的 chat-file-fixture 模型响应未发起工具调用，故未绑；episode_runtime/episode.py 部分函数未在本批逐一验证调用链）；export 证明是静态调用链（cli.py/handler/下一层函数），不是运行时调用 trace。

### 9.3 未绑定原因与剩余 575 uncovered

- 剩余构成：flag 16（全部 `scripts/check_expert_paper.py`/`run_episode_pilot.py`，out-of-scope → §1 waive）；command 0（23/23 已 closed）；error-path 317（in-scope 287 + out 30）；export 234（in-scope 157 = 73 常量 + 84 可调用/方法；out 77）；env 8（out-of-scope）。

- 未绑 error-path：① 需要新的负向 case 才能触发（本轮只录到 16 个 N；如 backtest `Invalid momentum parameters`、paper `Dates must use`/`initial_cash`、paper step/export 的 stale/busy/audit、episode review/decide/observe 不变量、agent dispatch/stream/compress、data/materials 网络/文件、store 其它状态）；② 消息含变量/无字面量只能人工读 case 输出匹配（unit 尤其多）；③ 内部不可达/信号/锁/受信上下文候选（§4 的 36 条）→ 逐条 waive；④ 同文案多 raise 需按真实调用链取舍（如 finish_run vs get_run）。

- 未绑 export：常量/Feishu/内部不绑；可调用项需先逐条确认 CLI/调用链或补 case；本批只收 15 个最确定项（完整 99 可调用的调用链映射可在下一轮按 PLAN §2 扩展）。

- 未绑 flag：仅剩 16 个 scripts flag（out-of-scope）；50 个 qagent flag 已全部绑定（其中 13 个是上一轮缺 case 的 `--no-thinking`/`--file`/backtest options/`--symbols`/`--source-packet`/memory add/paper create/plan fees，本快照已由 recorder 新增 case 覆盖）。

### 9.4 风险/应用前提

- **recorder 仍在运行**：本任务内 125→134；最终 `--evidence --write` 时 134。应用前必须再次刷新，并重核 102 条（尤其 3 条依赖新 case：`backtest-short-evaluation`、`episode-run-steps-too-many`、`memory-export-legacy-no-state`；它们当前在真实仓库存在）。若某 obligation 已被新 case 自动 matched，该绑定仍合法但不再产生下降，应移出或替换。
- **失败 case 绑定（32 条）依赖 stderr+源码路径证明**：27 条 error 在 reason 中记录 stderr 末行与源码 raise/call 链；5 条 flag 的失败 case 中 `ask-invalid-portfolio-cash`/`argparse-invalid-choice`/`episode-create-invalid-cash`/`argparse-missing-option-value` 有明确错误文本，`episode-run-continue-after-partial` 仅以 argv 含 `--continue-after-partial` 为据（exit 1，无 stderr），审阅时请决定接受或改绑正向 case。
- **unit 行号**：`unit:rust/planning:254`、`:7`（未用）、trajectory 1/143/150/171、strategy 172 依赖 `cases.jsonl` 当前行号；若重录/插行需重核。
- **parent command 语义**：4 条 command 绑定见 §9.2.2；若审阅者不接受子命令 case 覆盖 parent，则这 4 条需替换/waive（不影响其余 98 条）。
- **export 证明为静态调用链**，非运行时 trace；且 15 条只覆盖最确定函数。
- **未执行** waive/attest（§1–§5 仍为草案）；`attest` 指纹随 ledger 变化，须最后做；真实仓库无 active bindings，`--check` 仍为 683/677。

## 10. 第二批绑定扩展（2026-12-23；137-case 快照；新增 62 条并实测）

**状态**：`rust/obligations-bindings.proposed.toml` 由 102 → **164 条**（+62，proposed，仍未激活）；真实仓库无 active bindings/decisions，未 waive/attest，未改源码/case。本节取代 §9 的 102 条数字；§9 仍为第一批 102 条的 134-case 验证记录。

### 10.1 快照与验证结果

- 快照：真实仓库 **137 CLI cases**；evidence 仍 **677 uncovered / 683 block / 66 matched**；旧 102 条 bindings 应用后为 **575 uncovered + 6 family = 581 block**（本轮副本 baseline）。
- 验证副本：`%TEMP%\oblig-bind-verify2\repo`（按 137 cases 复制，排除 target）；把最新 proposed 复制为 active `rust/obligations-bindings.toml` 后运行：
  ```powershell
  & $ra obligations "%TEMP%\oblig-bind-verify2\repo" --check --json
  ```
- 结果：`--check` exit **1**（仍有未清项）；**无 validation error**；uncovered **575 → 513**、block **581 → 519**；`before−after` 差集 = **62 个新增绑定 id**（恰好等于新增集合），`after−before` = **0**；family 仍为 6 个 partial/unknown（binding 不改变 family）。
- 新增 62 条均为“当前 327（模拟批准后剩余）中的未关闭项”：`new ids ⊆ simulation remaining 327` = True（unit 1 + export 61）。**没有**绑定 out-of-scope、常量、Feishu-only、internal/已 waive 项。
- 真实仓库未应用，仍为 **683 block / 677 uncovered**；`rust/` 下仅有 `obligations-bindings.proposed.toml`（164 条，parsed OK）。
| 项目 | 旧 102 bindings 后（副本） | +第二批 62 后（副本） | 真实仓库 |
|---|---:|---:|---:|
| CLI app cases | 137 | 137 | 137 |
| matched | 168 | 230（+62） | 66 |
| **uncovered** | **575** | **513** | 677 |
| family blockers | 6 | 6 | 6 |
| **block `app lift`** | **581** | **519** | 683 |
| validation error | 0 | **0** | — |
| `--check` exit | 1 | 1（剩余项） | 1 |

### 10.2 新增构成
| 类别 | 新增 | 明细 |
|---|---:|---|
| unit error-path | 1 | `trajectory.py#_text`，cases array 引用 4 条 unit 行（173/174/178/338） |
| export | 61 | cli 5 + agent 17 + store 11 + data 5 + episode 7 + episode_runtime 8 + memory 6 + paper_runner 1 + paper_data 1 |
| **合计** | **62** | 覆盖多个现有 CLI case 与 4 个 unit refs（见 10.3–10.4） |

### 10.3 unit-case error 匹配结果（逐条 fn/行号/错误类/文案）

方法与核对：对剩余 bridged-unit error obligation，用 evidence `candidate` 取得**完整 raise 表达式**（不依赖被截断的 id），构造 `^错误类: 消息正则$`（f-string 占位符→`.*?`，保留字面量）；再逐行匹配 `rust/<crate>/cases.jsonl` 的 `error` 字段，要求**整条错误类+消息完全匹配**（不是子串），并要求 obligation 函数属于该行 `fn` 的同模块调用闭包（Python AST call graph）。模糊/空消息/字面量过短一律排除。
| crate | 剩余 error obligation | cases.jsonl 中 error 行/不同文案 | 精确匹配并绑定 | 未绑定原因 |
|---|---:|---:|---:|---|
| expert | 26 | 104 行 / 仅 **3** 种文案（`案例查询须为至多 200 字符，limit 为 1..3` 98；`案例截止时间无效` 5；`训练案例截止时间无效` 1） | 0 | 26 个剩余 obligation 文案（`_evidence`/`_sources`/`_read_json`/`get_historical_cases`/`_url`/`_time` 等）均未出现在任何 expert error 行；不是匹配失败而是录制输入未触发这些 raise |
| strategy | 7 | 331 行 / 58 种 | 0 | 剩余文案 `invalid daily dates`/`illegal OHLC`/`missing OHLCV columns`/`missing or unexpected trading dates`/`nonfinite, nonpositive price...`/`Invalid momentum schedule`/`Price dates must follow...` 均不在 331 error 行中；唯一命中的 `invalid daily history` 已在第一批绑定（`unit:rust/strategy:172`） |
| planning | 5 | 301 行 / 51 种 | 0 | 剩余为 `_prices:raise ValueError()`（裸，无消息）、`validate_portfolio:raise ValueError()`、`build_plan ArithmeticError("计划违反现金或只做多约束")`、`review_plan ValueError("该运行没有已留档的行动方案")`；cases 无对应错误类/文案（仅有 `非法目标权重` 等） |
| trajectory | 1 | 161 行 / 34 种 | **1**（4 行） | 无（该 crate 剩余 1 条已关闭）；`_text` 文案 `{label}: expected nonempty text up to {limit} characters` 精确匹配 L173/174/178/338 |

- **已绑定**：`error:src/qagent/trajectory.py#_text:raise ValueError(f"{label}: expected nonempty text up to {limit} characters")` → cases `["unit:rust/trajectory:173", "unit:rust/trajectory:174", "unit:rust/trajectory:178", "unit:rust/trajectory:338"]`。4 行均 `fn=validate_decision`（AST：validate_decision 调 `_text`），error 分别为 `hypothesis: …1000`、`management.what_changed: …1500`、`risk_plan.invalidation: …1000`、`metric_refs: …160`，错误类均 ValueError、消息与 raise 模板逐字匹配。
- **模糊碰撞排除示例**：expert `_time:raise ValueError(label + "无效")` 与 `label + "须含时区"` 字面量过短（无固定前缀，易与任意 `…无效` 碰撞）→ 排除；`planning.py#_prices:raise ValueError()`/`validate_portfolio:raise ValueError()` 无消息、无法与具体错误行区分 → 排除；`validate_frame` 的 `missing or unexpected trading dates` 无完整 candidate raise → 排除；未使用子串/`: expected`/`: invalid choice` 类会与 argparse 碰撞的规则（§9.2.3 已记录）。

### 10.4 新增 export 绑定（61 条；仅静态调用链可证明）

原则：只绑“现有 137 case 的 CLI 调用链会执行该函数”的项；每条 reason 写明 `cli.py`/runner/agent/planning 等源码行与 case 名；未证明的一律不绑（列表见 10.5）。`definition`/`text_schema`（模块 import 时 `TOOLS` 调用的两项）虽可静态证明 import 期调用，但为保持“case 运行期行使”口径，本批**不绑**。
| # | obligation | case ref | 调用链证据 |
|---:|---|---|---|
| 1 | `export:src/qagent/cli.py#doctor` | `cli:doctor-env-complete` | cli.py:212 `if args.command == 'doctor': return doctor(args.online)`；doctor-env-complete exit 0。 |
| 2 | `export:src/qagent/cli.py#main` | `cli:doctor-env-complete` | cli.py:199 `def main(argv=None)` 为 CLI 入口（__main__.py 调 main()）；doctor-env-complete 正常执行 main→doctor，exit 0。 |
| 3 | `export:src/qagent/cli.py#parser` | `cli:doctor-env-complete` | cli.py:221 `args = parser().parse_args(argv)`；doctor-env-complete 经 parser() 解析 `doctor`，exit 0。 |
| 4 | `export:src/qagent/cli.py#output` | `cli:doctor-env-complete` | cli.py:116/126 doctor() 调 output(...) 打印配置与在线探测结果；doctor-env-complete exit 0。 |
| 5 | `export:src/qagent/cli.py#write_report` | `cli:plan-rebalance-fixture` | cli.py:193 `_direct_plan` 调 write_report(home, result)；plan-rebalance-fixture 走 allocation/plan/review 分支，exit 0。 |
| 6 | `export:src/qagent/agent.py#clean` | `cli:plan-rebalance-fixture` | cli.py:192 `store.finish_run(run_id, clean(result), status=status)`；plan-rebalance-fixture 经 _direct_plan，exit 0。 |
| 7 | `export:src/qagent/agent.py#backtest_report` | `cli:backtest-default-fixture` | cli.py:432 `write_report(home, {... 'report': backtest_report(result)})`；backtest-default-fixture exit 0。 |
| 8 | `export:src/qagent/agent.py#client_from_env` | `cli:doctor-online-fixture` | cli.py:121 doctor(online=True) 调 `client_from_env()`；doctor-online-fixture 为 `doctor --online`，exit 0。 |
| 9 | `export:src/qagent/agent.py#probe_tools` | `cli:doctor-online-fixture` | cli.py:124 doctor(online=True) 调 `probe_tools(client, config['model'])`；doctor-online-fixture exit 0。 |
| 10 | `export:src/qagent/agent.py#dispatch` | `cli:paper-run-fixture` | agent.py:908 run_research 在 paper_mode 工具调用时 `payload = dispatch(name, arguments, store, run_id, ..., paper_context=paper_context)`；paper-run-fixture 模型调 paper_observe/paper_step，exit 0。 |
| 11 | `export:src/qagent/agent.py#validate` | `cli:episode-run-fixture` | agent.py:902 episode 工具分支对每组参数 `validate(arguments, schema)`；episode-run-fixture 模型调 episode_observe/search/analyze/decide，exit 0。 |
| 12 | `export:src/qagent/agent.py#add_sources` | `cli:episode-run-fixture` | agent.py:913-915 `if name in (..., 'episode_search'): payload = add_sources(...)`；episode-run-fixture 模型调 episode_search，exit 0。 |
| 13 | `export:src/qagent/agent.py#model_tool_payload` | `cli:episode-run-fixture` | agent.py:946 每个工具结果 `summary = encoded(model_tool_payload(name, payload))`；episode-run-fixture 有工具结果，exit 0。 |
| 14 | `export:src/qagent/agent.py#render_paper_report` | `cli:paper-run-fixture` | agent.py:981-982 `elif paper_mode: report = render_paper_report(answer, paper_steps, sources, failures)`；paper-run-fixture paper_mode 且有 paper_observe/paper_step 步骤，exit 0。 |
| 15 | `export:src/qagent/agent.py#streamed_message` | `cli:ask-fixture` | agent.py:848 每轮 `message = streamed_message(client, model, messages, emit, cancelled, tools=available_tools)`；ask-fixture 输出 `[请求 1]`/模型推理，exit 0。 |
| 16 | `export:src/qagent/agent.py#stream_preview` | `cli:ask-fixture` | agent.py:416/426 streamed_message 对内容/推理调 `stream_preview(...)`（含末尾无条件 emit）；ask-fixture 显示模型推理片段，exit 0。 |
| 17 | `export:src/qagent/agent.py#render_report` | `cli:ask-fixture` | agent.py:985 `... if action_mode else render_report(question, answer, sources, failures, experiments, pending_memories)`；ask-fixture 问题为能力询问，route_intent 返回 general（agent.py:379-380），action_mode=False → render_report；exit 0。 |
| 18 | `export:src/qagent/agent.py#parse_sections` | `cli:ask-fixture` | render_report 内 agent.py:485 `answer = json.dumps(parse_sections(answer, failures) or {}, ...)`；ask-fixture 走 render_report，exit 0。 |
| 19 | `export:src/qagent/agent.py#framework_core` | `cli:ask-fixture` | agent.py:771 `business_core = '' if simulation_mode else framework_core()`；ask-fixture 非 simulation_mode，输出 `商业方法 1068 字符`，exit 0。 |
| 20 | `export:src/qagent/agent.py#encoded` | `cli:ask-fixture` | agent.py:761 `emit('request', {... len(encoded(compact_input(working, overflow))) ...})`；ask-fixture 输出 `[请求 1]`，exit 0。 |
| 21 | `export:src/qagent/agent.py#route_intent` | `cli:ask-fixture` | agent.py:677 `intent = route_intent(question)`（run_research 入口无条件调用）；ask-fixture exit 0。 |
| 22 | `export:src/qagent/store.py#Store.close` | `cli:runs-list-empty` | cli.py:445-446 `finally: if store is not None: store.close()`；runs-list-empty 创建 store 并正常退出，exit 0。 |
| 23 | `export:src/qagent/store.py#Store.create_run` | `cli:backtest-default-fixture` | cli.py:427 `run_id = store.create_run('momentum_rotation', kind='backtest')`；backtest-default-fixture exit 0。 |
| 24 | `export:src/qagent/store.py#Store.finish_run` | `cli:backtest-default-fixture` | cli.py:431 `store.finish_run(run_id, clean(result), status='completed')`；backtest-default-fixture exit 0。 |
| 25 | `export:src/qagent/store.py#Store.get_run` | `cli:runs-show-seeded-fixture` | cli.py:424 `output(... else store.get_run(args.id))`；runs-show-seeded-fixture 为 `runs show run-mem-valid`，exit 0。 |
| 26 | `export:src/qagent/store.py#Store.list_runs` | `cli:runs-list-seeded-fixture` | cli.py:424 `store.list_runs()` for runs list；runs-list-seeded-fixture exit 0。 |
| 27 | `export:src/qagent/store.py#Store.event` | `cli:episode-run-fixture` | agent.py:944 每个模型工具调用后 `store.event(run_id, 'tool', clean({...}))`；episode-run-fixture 有工具调用，exit 0。 |
| 28 | `export:src/qagent/store.py#Store.memory_approve` | `cli:memory-approve-missing` | cli.py:422 `result = getattr(store, f'memory_{action}')(args.id)`（approve）；memory-approve-missing exit 1 且 stderr=`错误: 记忆不存在`，证明到达 memory_approve。 |
| 29 | `export:src/qagent/store.py#Store.memory_delete` | `cli:memory-delete-seeded-fixture` | cli.py:422 `getattr(store, 'memory_delete')(args.id)`；memory-delete-seeded-fixture 为 `memory delete mem-02`，exit 0。 |
| 30 | `export:src/qagent/store.py#Store.memory_list` | `cli:memory-list-seeded-fixture` | cli.py:407 `result = store.memory_list(status=...)`；memory-list-seeded-fixture exit 0。 |
| 31 | `export:src/qagent/store.py#Store.save_snapshot` | `cli:backtest-default-fixture` | backtest.py:111 `snapshot_id = store.save_snapshot(payload)`；backtest-default-fixture 跑 run_backtest 成功，exit 0。 |
| 32 | `export:src/qagent/store.py#Store.record_experiment` | `cli:backtest-default-fixture` | backtest.py:144/148 `store.record_experiment(run_id, params, snapshot_id, result)`；backtest-default-fixture exit 0。 |
| 33 | `export:src/qagent/data.py#get_calendar` | `cli:episode-create-fixture` | episode.py:220 `days = validate_calendar(get_calendar() if calendar is None else calendar)`；cli.py:242 episode create 调 create_episode，episode-create-fixture exit 0。 |
| 34 | `export:src/qagent/data.py#get_history` | `cli:episode-create-fixture` | episode.py:232 `provider = get_history` 且后续按 source=fetch 取行情；episode-create-fixture（--source akshare）exit 0。 |
| 35 | `export:src/qagent/data.py#get_etf_allocation` | `cli:plan-rebalance-fixture` | planning.py:214 `allocation = data.get_etf_allocation(now=now)`（plan_rebalance）；cli.py:296/189 allocation/plan 调 plan_rebalance，plan-rebalance-fixture exit 0。 |
| 36 | `export:src/qagent/data.py#get_quotes` | `cli:plan-rebalance-fixture` | planning.py:224 `quotes = data.get_quotes(symbols)`（plan_rebalance 内，portfolio 有持仓时）；plan-rebalance-fixture 带 --position 且 exit 0。 |
| 37 | `export:src/qagent/data.py#format_quotes_for_llm` | `cli:plan-rebalance-fixture` | data.py:239 get_quotes 成功返回 `format_quotes_for_llm(...)`；plan-rebalance-fixture 读取持仓报价并 exit 0（若取价失败状态会 partial/exit1）。 |
| 38 | `export:src/qagent/episode.py#observe_episode` | `cli:episode-run-fixture` | episode_runner.py:32/52 `observe_episode(store.home, episode_id)`；episode-run-fixture exit 0。 |
| 39 | `export:src/qagent/episode.py#search_episode_evidence` | `cli:episode-run-fixture` | episode_runtime.py:143 dispatch_episode 处理 episode_search 调 `episode.search_episode_evidence`；episode-run-fixture 模型调用 episode_search，exit 0。 |
| 40 | `export:src/qagent/episode.py#analyze_episode` | `cli:episode-run-fixture` | episode_runtime.py:149 dispatch_episode 处理 episode_analyze 调 `episode.analyze_episode`；episode-run-fixture 模型调用 episode_analyze，exit 0。 |
| 41 | `export:src/qagent/episode.py#decide_episode` | `cli:episode-run-fixture` | episode_runtime.py:178 dispatch_episode 处理 episode_decide 调 `episode.decide_episode`；episode-run-fixture 模型调用 episode_decide，exit 0。 |
| 42 | `export:src/qagent/episode.py#review_episode` | `cli:episode-run-review-success` | episode_runtime.py:187 处理 episode_submit_review 调 `episode.review_episode(home, episode_id)`；episode-run-review-success 模型调用 episode_submit_review，exit 0。 |
| 43 | `export:src/qagent/episode.py#save_episode_review` | `cli:episode-run-review-success` | episode_runtime.py:195 `episode.save_episode_review(...)`；episode-run-review-success 有 episode_submit_review，exit 0。 |
| 44 | `export:src/qagent/episode.py#attach_episode_audit` | `cli:episode-run-fixture` | episode_runtime.py:244-248 finalize_context 对每步 `attach_episode_audit(...)`；agent.py:970-971 episode_context 收尾调 finalize_context；episode-run-fixture exit 0。 |
| 45 | `export:src/qagent/episode_runtime.py#make_context` | `cli:episode-run-fixture` | agent.py:700-701 `from .episode_runtime import make_context; episode_context = make_context(store, episode_session_id)`；episode-run-fixture 传 episode_session_id，exit 0。 |
| 46 | `export:src/qagent/episode_runtime.py#episode_tools` | `cli:episode-run-fixture` | agent.py:689-690 `available_tools = episode_tools(definition)`（episode_mode）；episode-run-fixture exit 0。 |
| 47 | `export:src/qagent/episode_runtime.py#initial_messages` | `cli:episode-run-fixture` | agent.py:814-815 `messages = initial_messages(episode_context, question, encoded)`；episode-run-fixture exit 0。 |
| 48 | `export:src/qagent/episode_runtime.py#dispatch_episode` | `cli:episode-run-fixture` | agent.py:905-906 episode 工具分支 `payload = dispatch_episode(episode_context, name, arguments)`；episode-run-fixture 有工具调用，exit 0。 |
| 49 | `export:src/qagent/episode_runtime.py#record_tool` | `cli:episode-run-fixture` | agent.py:940-941 `record_tool(episode_context, tool.id, name, ...)` 每个工具调用；episode-run-fixture 有工具调用，exit 0。 |
| 50 | `export:src/qagent/episode_runtime.py#finalize_context` | `cli:episode-run-fixture` | agent.py:970-971 `if episode_context is not None: finalize_context(episode_context)`；episode-run-fixture exit 0。 |
| 51 | `export:src/qagent/episode_runtime.py#render_run` | `cli:episode-run-fixture` | agent.py:979-980 `if episode_mode: report = render_run(episode_context, answer, failures)`；episode-run-fixture exit 0。 |
| 52 | `export:src/qagent/episode_runtime.py#review_projection` | `cli:episode-run-review-success` | episode_runtime.py:188 `projected = review_projection(episode.episode_trajectory(...), payload)`；episode-run-review-success 调 episode_submit_review，exit 0。 |
| 53 | `export:src/qagent/memory.py#export_memory` | `cli:memory-export-seeded-fixture` | cli.py:418-419 `from .memory import export_memory; result = export_memory(store, args.id)`；memory-export-seeded-fixture exit 0。 |
| 54 | `export:src/qagent/memory.py#render_memory` | `cli:memory-export-seeded-fixture` | memory.py:259 export_memory 内 `_atomic_write(paths['text'], render_memory(working))`；memory-export-seeded-fixture exit 0。 |
| 55 | `export:src/qagent/memory.py#empty_memory` | `cli:ask-fixture` | agent.py:683 run_research 入口 `working = empty_memory(run_id, parent_run_id)`；ask-fixture exit 0。 |
| 56 | `export:src/qagent/memory.py#prepare_memory` | `cli:ask-fixture` | agent.py:736 `working, overflow = prepare_memory(...)`；ask-fixture exit 0。 |
| 57 | `export:src/qagent/memory.py#compact_input` | `cli:ask-fixture` | agent.py:761 emit request 时 `compact_input(working, overflow)`；ask-fixture 输出 `[请求 1]`，exit 0。 |
| 58 | `export:src/qagent/memory.py#finalize_memory` | `cli:ask-fixture` | agent.py:988 `working = finalize_memory(working, run_id, question, report, status)`；ask-fixture exit 0。 |
| 59 | `export:src/qagent/paper_runner.py#run_session` | `cli:paper-run-fixture` | cli.py:292-293 `from .paper_runner import run_session; result = run_session(store, args.id, steps=args.steps)`；paper-run-fixture exit 0。 |
| 60 | `export:src/qagent/paper_data.py#get_tencent_history` | `cli:paper-create-options-fixture` | paper.py:212-213 `from .paper_data import get_tencent_history; provider = get_tencent_history`（--source tencent）；paper-create-options-fixture 为 `paper create ... --source tencent`，exit 0。 |
| 61 | `export:src/qagent/agent.py#experiment_summary` | `cli:backtest-default-fixture` | agent.py:361-364 backtest_report() 内 xperiment_summary(result)；cli.py:432 backtest-default-fixture 调 backtest_report(result)，exit 0。 |

共 61 条 export；另有 1 条 unit（见 10.3），合计 62。

### 10.5 第二批后仍未绑定的 export（15 条）与原因

剩余 export 15 = 原 76 − 新增 61。未绑清单与原因：
| 文件 | 未绑函数/方法 | 原因（不能静态证明由现有 case 行使） |
|---|---|---|
| `agent.py` | `compress_memory` | 仅在 `overflow` 时调用（agent.py:757-764）；ask-fixture 记忆 2 字符、无 overflow，未行使 |
| `agent.py` | `apply_summary`、`fallback_summary`（memory 归属，见下） | 同上，`overflow` 分支；ask-fixture 未触发 |
| `agent.py` | `definition`、`text_schema` | 两者在 agent.py:127-155 模块级 `TOOLS` 构造时执行（import 期）；本批按“运行期 case 行使”口径不绑（若接受 import 链可另绑） |
| `agent.py` | `experiment_summary` | **已在第二批补绑**（backtest_report→experiment_summary，backtest-default-fixture） |
| `agent.py` | `framework_section` | 仅 `get_opportunity_framework` 工具调用（agent.py:254）；episode-run-fixture/paper-run-fixture/ask-fixture 的模型响应均未调用该工具 |
| `agent.py` | `render_action_report` | 仅 `action_mode=True`（agent.py:984-985）；ask-fixture 走 general→render_report；plan/review 走 planning.plan_render，不经该分支 |
| `store.py` | `Store.get_snapshot` | `src/qagent` 内无调用者（grep），无 case 可证明 |
| `store.py` | `Store.memory_reject` | `memory reject` 无对应 app case（只有 approve/delete/edit/add/list/state/export；也无 memory-reject-missing） |
| `data.py` | `get_news`、`get_research_reports`、`get_disclosures`、`screen_etfs` | 只能经 agent 数据工具调用（agent.py:255-256）；现有 fixtures 的模型响应只调 episode_*/paper_* 工具，无这些 tool_calls |
| `episode.py` | `set_episode_opportunity` | `src/qagent` 内无调用者（grep），无 case 可证明 |
| `memory.py` | `apply_summary`、`fallback_summary` | 只在 overflow/compression 分支（agent.py:651/655/757/975）；ask-fixture 无 overflow（见上） |
| `materials.py` | `read_material` | 仅 `read_material` 工具调用（agent.py:270-272）；chat-file-fixture 的模型响应 `tool_calls:null`，未调用该工具（`--file` 只提供授权列表）；故不绑 |

### 10.6 剩余与若批准后的推算

- 真实仓库未应用时仍 **677 uncovered + 6 family = 683 block**；仅 bindings 应用到 137-case 副本后 **513 uncovered + 6 = 519 block**。
- 若沿用 §9 的全部 waive（248：out-of-scope 131 + 常量 73 + Feishu 8 + internal 36）并完成 6 family attest，且 ledger 不变：`513 − 248 = 265 uncovered`（error-path **250** + export **15**）、waived 248、attested 6、family 0；账目 `743 = matched 66 + bound 164 + waived 248 + uncovered 265`。**这是按 §9 waive 集合的算术推算（62 条新增均属 §9 模拟剩余 327，且与 248 waive 不交）；本轮未重跑 waive/attest 全流程。**
- 剩余 265 的分布：
  - error-path `src/qagent/episode.py`：64 条
  - error-path `src/qagent/agent.py`：36 条
  - error-path `src/qagent/expert.py`：26 条
  - error-path `src/qagent/data.py`：24 条
  - error-path `src/qagent/paper.py`：22 条
  - error-path `src/qagent/materials.py`：21 条
  - error-path `src/qagent/store.py`：15 条
  - error-path `src/qagent/episode_runtime.py`：12 条
  - error-path `src/qagent/strategy.py`：7 条
  - error-path `src/qagent/paper_data.py`：7 条
  - error-path `src/qagent/planning.py`：5 条
  - error-path `src/qagent/cli.py`：5 条
  - error-path `src/qagent/memory.py`：3 条
  - error-path `src/qagent/backtest.py`：2 条
  - error-path `src/qagent/paper_runner.py`：1 条
  - export `src/qagent/agent.py`：5 条
  - export `src/qagent/data.py`：4 条
  - export `src/qagent/memory.py`：2 条
  - export `src/qagent/store.py`：2 条
  - export `src/qagent/episode.py`：1 条
  - export `src/qagent/materials.py`：1 条
- 结论：第二批后已绑 export 76 条（第一批 15 + 第二批 61，剩余 15），error-path（CLI+unit）已绑 34 条（第一批 33 + 第二批 1）。剩余 error 250 主要是 expert 26（需要在 expert knowledge fixtures 中新增触发输入或 waive）、strategy/planning/trajectory 的未触发消息、其他模块的负向 case 缺口与 internal 候选；剩余 export 15 如上，均需新 case/fixture（如 overflow 记忆、数据工具调用、memory reject、action_mode 问题）或人工判断后 waive。
### 10.7 风险与执行前复核

- **快照漂移**：本任务期间 recorder 把 cases 从 134 增到 **137**（本轮所有验证基于 137-case 副本；`--evidence --write` 时 137、677 uncovered/66 matched）。执行前必须重新 `--evidence --write` + `--check`；新增 case 可能让某些绑定变 matched（不再产生下降，需从 proposed 移出/替换）。
- **unit 行号**：`unit:rust/trajectory:173/174/178/338` 依赖 `rust/trajectory/cases.jsonl`（当前 338 行）内容与行号；重录/插行需复核；`unit:rust/planning:254`、`strategy:172` 等第一批行号同理。
- **static export 证明**：61 条 export 是源码调用链证明（cli.py/runner/agent 分支 + case argv/exit 0），不是运行时 trace；其中 `ask-fixture` 的 `route_intent` 判别（general→render_report）、`paper-data tencent` provider、`get_quotes`/`format_quotes_for_llm` 依赖 plan-rebalance-fixture 成功取价（stdout 参考价可证）；已逐条在 reason 写出来源行。若审阅者要求运行时 trace/覆盖率，可再抽样验证。
- **审批语义**：`definition`/`text_schema` 的 import 期调用、parent command 绑定（§9）、以及 `memory-approve-missing`（exit 1 失败 case 绑定 export memory_approve）属于边界项；若审阅者不接受，可剔除/改补 case，不影响其余绑定。
- **attest 失效**：若后续再新增 case/绑定/waive 改变 ledger listed/unlisted 或 state，§9 的 6 个 attestation 可能失效，必须最后重新 attest；真实仓库当前无 active bindings/decisions，未执行任何 waive/attest。
- **验证**：`rust/obligations-bindings.proposed.toml` 164 条 TOML 解析 OK；副本 `--check` 513 uncovered/519 block、62/62 removed、0 new、0 validation error。
## 11. 第三批绑定扩展（2026-12-23；146-case 快照；新增 7 条并实测）

**状态**：`rust/obligations-bindings.proposed.toml` 由 164 → **171 条**（+7 error bindings，proposed，仍未激活）；真实仓库无 active bindings/decisions，未在真实仓库 waive/attest，未改源码/case。第三批只做“新 9 个负向 case 实际触达且当前仍 uncovered 的 error-path”；未证明/已绑的不重复绑。

### 11.1 快照与验证结果

- 快照：真实仓库 **146 CLI cases**（137 + 9 个 episode/paper 负向 case）；evidence 仍 **677 uncovered / 683 block / 66 matched**。`obligations --evidence --write` 刷新后，146-case 副本应用旧 164 条 → **513 uncovered + 6 family = 519 block**（旧 164 条仍全部有效、无 validation error；677−513=164，说明新增 9 case 未使旧绑定自动 matched 失效或产生未读变化）。
- 验证副本：`%TEMP%\oblig-bind-verify3\repo`（146 cases）；复制最新 proposed 为 active 后 `rust-anything obligations "%TEMP%\oblig-bind-verify3\repo" --check --json` → exit 1（仍有剩余）；**无 validation error**；**uncovered 513 → 506**、**block 519 → 512**；`before−after` 差集 = **7 个新增 id（恰好）**，`after−before` = 0；family 仍 6 个 partial/unknown。
- 新增 7 条都属于 `%TEMP%\oblig-full-sim` 的 327 剩余集合（且不在 248 waive 集合），因此“171 bindings + 248 waive + 6 attest”推算剩余 **258**；已在 `%TEMP%\oblig-full-sim2\repo` 实际跑完整模拟验证（见 `OBLIGATIONS-APPROVAL-SIMULATION.md` 第二次结果）：最终 **258 uncovered（error 243 + export 15）/ block 258 / waived 248 / attested 6 / family 0**。
| 项目 | 旧 164 bindings 后（146 副本） | +第三批 7 后（146 副本） | 真实仓库 |
|---|---:|---:|---:|
| CLI app cases | 146 | 146 | 146 |
| matched | 230 | 237（+7） | 66 |
| **uncovered** | **513** | **506** | 677 |
| family blockers | 6 | 6 | 6 |
| **block `app lift`** | **519** | **512** | 683 |
| validation error | 0 | **0** | — |
| `--check` exit | 1 | 1（剩余项） | 1 |

### 11.2 第三批 7 条新增绑定（error-path；全部来自新负向 case）

方法：读取 9 个新 case 的 `.stderr`/`.stdout`/`.effects`；`episode-run-*` 的 tool error 不在 stderr（stderr 为空、exit 1、stdout 为 `status=partial`），而在 `.effects` 的 DB `events` 表 `tool` 行（JSON payload 里 `name`=episode_*、`call_id`、`result.error`）；把 `result.error` 文案与 evidence 中 `raise` 文案对齐，并核对源码 raise 位置（error class ValueError 被 agent 工具循环捕获为 `result.error`，已逐条对齐）。另外 3 个直出 stderr 的 case 直接匹配。
| # | obligation | case ref | 输出/DB 证据与源码 raise 对齐 |
|---:|---|---|---|
| 1 | `error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("首次买入须交叉核查至少两个已实际读取的来源")` | `cli:episode-run-first-buy-single-source` | cli:episode-run-first-buy-single-source（exit 1）effects/DB events 含 `首次买入须交叉核查至少两个已实际读取的来源`；episode_runtime.py:175 `raise ValueError("首次买入须交叉核查至少两个已实际读取的来源")`（dispatch_episode 的 episode_decide 分支；该 case 的 `.effects` DB events `tool` 行 name=episode_decide/call_id=decide-0，result.error 正是该文案，stdout 显示 status=partial/generated_steps=0）；工具 error 由 agent.py 工具循环捕获 ValueError 后写入事件（与 Python raise 路径对齐），故用 effects 而非空 stderr。 |
| 2 | `error:src/qagent/agent.py#validate:raise ValueError(f"{path}: number out of range")` | `cli:episode-run-bad-decision-shape` | cli:episode-run-bad-decision-shape（exit 1）effects/DB events 含 `arguments.decision.target_weight: number out of range`；agent.py:201 `raise ValueError(f"{path}: number out of range")`；agent.py:902 episode 工具分支先 `validate(arguments, schema)`，path=`arguments.decision.target_weight`（effects/DB events name=episode_decide/call_id=decide-bad-shape-0，result.error 为该文案）；验证发生在 dispatch_episode 之前，工具 error 由工具循环捕获。 |
| 3 | `error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("本轮决策已执行，新的研究在下一轮进行")` | `cli:episode-run-research-after-decision` | cli:episode-run-research-after-decision（exit 1）effects/DB events 含 `本轮决策已执行，新的研究在下一轮进行`；episode_runtime.py:141 在该轮已决策后拒绝新研究；该 case 在 episode_search（call_id=search-after-0）收到同一 result.error；stdout errors=`决策已执行并保存…`、generated_steps=1；工具 error 在 effects/DB events，非 stderr。 |
| 4 | `error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("先在回放结束后读取程序结果，再提交复盘")` | `cli:episode-run-review-before-result` | cli:episode-run-review-before-result（exit 1）effects/DB events 含 `先在回放结束后读取程序结果，再提交复盘`；episode_runtime.py:193；episode_submit_review（call_id=submit-review-0）在未先调用 episode_outcome 时收到该 result.error；stdout errors=`结果与反事实复盘尚未完整保存。`；工具 error 在 effects/DB events。 |
| 5 | `error:src/qagent/episode.py#save_episode_review:raise ValueError("Saved public review is immutable")` | `cli:episode-run-review-immutable` | cli:episode-run-review-immutable（exit 1）effects/DB events 含 `Saved public review is immutable`；episode.py:704；episode_runtime.py:195 调 save_episode_review，对已存在 review 再次提交触发；该 case episode_submit_review（call_id=submit-review-0）result.error 为同一文案；工具 error 在 effects/DB events。 |
| 6 | `error:src/qagent/episode.py#create_episode:raise ValueError("Insufficient 66-session warmup")` | `cli:episode-create-insufficient-warmup` | cli:episode-create-insufficient-warmup（exit 1）stderr 含 `Insufficient 66-session warmup`；episode.py:228；cli.py:242 episode create 调 episode.create_episode；该 case argv=`episode create --start 2025-09-01 --end 2025-09-05 --source akshare --symbols 510300 …`，stderr=`错误: Insufficient 66-session warmup`；CLI 错误路径直接到 raise，exit 1。 |
| 7 | `error:src/qagent/data.py#_call:raise ValueError(f"AKShare {name} failed ({detail}); no data` | `cli:paper-create-calendar-error` | cli:paper-create-calendar-error（exit 1）stderr 含 `AKShare tool_trade_date_hist_sina failed (ConnectionError); no data available`；data.py:55 `_call` 在提供方抛 ConnectionError 时 `raise ValueError(f"AKShare {name} failed ({detail}); no data available")`；调用链 paper.py:191 `validate_calendar(get_calendar())` → data.py:416 get_calendar → data.py:31 `_call('tool_trade_date_hist_sina')`；该 case stderr 完全匹配；exit 1，CLI 直接呈现。 |

**新 case 触达但已在早批绑定（不重复绑、不计入新增 7 条）**：
- `episode-run-unobserved-metric`：`.effects` 事件 `episode_decide` result.error=`metric_refs: duplicated or unobserved reference`，对应 `error:src/qagent/trajectory.py#_refs:raise ValueError(f"{label}: duplicated or unobserved referen`；该 obligation 已在第一批绑定（`unit:rust/trajectory:171`，trajectory.py:118 `validate_decision` 调 `_refs`），本次不新增。
- `paper-create-history-error`：stderr `错误: 510300: paper history unavailable, incomplete, or invalid; no session created`，对应 `error:src/qagent/paper.py#create_session:raise ValueError(f"{symbol}: paper history unavailable, inco`；已在第一批绑定（`cli:paper-create-tencent-error`，paper.py:235 raise），本次不新增。
- 其余 7 个新 case (`first-buy-single-source`、`bad-decision-shape`、`research-after-decision`、`review-before-result`、`review-immutable`、`episode-create-insufficient-warmup`、`paper-create-calendar-error`) 各自对应 1 条此前 uncovered 的 error obligation，已全部在本批绑定。**9 个新 case 全部有归属；无新增 flag/command，且没有新 case 使剩余 15 个 export 中的任何一条获得可静态证明的调用链**（见 §10.5 同一清单）。
- 排除/不重复：未使用“case stdout 顶层 `errors` 文案”（如 `本轮未执行新决策…`、`决策已执行并保存，但运行含缺口…`、`结果与反事实复盘尚未完整保存。`）去绑定——它们是 `episode_runner.run_episode` 的流程汇总/缺口说明（不在当前未关闭 error-path 的 raise 文案中），对应的是已 matched 的 command/case 逻辑；未用工具错误中的泛化字段（如 `arguments.decision.target_weight` 只用于定位 `path`）误配到 `trajectory.validate_decision` 的 target_weight 文案（`arguments.` 前缀证明来自 agent.validate，§9.2.3 已排除同类碰撞）。`paper-create-history-error`/`unobserved-metric` 已绑，不重复。

### 11.3 若批准后的剩余

- 现实仓库未应用仍 **677/683**；仅 bindings 应用到 146 副本后 **506 uncovered / 512 block**。
- 按 §9 waive（248：out 131 + 常量 73 + Feishu 8 + internal 36）与 6 family attest 全部执行（已在本轮 `%TEMP%\oblig-full-sim2\repo` 实跑）：
  - 阶段：baseline（171 bindings 后）**506 uncovered + 6 = 512 block** → waive 39 组/248 ids **全部 exit 0、跳过 0** → **258 uncovered + 6 = 264 block，waived 248** → attest 6/6 exit 0 → **最终 258 uncovered（error-path 243 + export 15）、family 0、waived 248、attested 6、block 258**；`--check` exit 1；账目 **743 = matched 66 + bound 171 + waived 248 + uncovered 258**。
  - 相比第一次 327 剩余，减少 **69 = 第二批 62 + 第三批 7**；全部为新增绑定所致（waive/attest 集合未变）。
- 最终 258 分组：error-path 243（episode 62、agent 35、expert 26、data 23、paper 22、materials 21、store 15、episode_runtime 9、paper_data 7、strategy 7、cli 5、planning 5、memory 3、backtest 2、paper_runner 1）；export 15（agent 5：compress_memory/definition/framework_section/render_action_report/text_schema；data 4：get_news/get_research_reports/get_disclosures/screen_etfs；store 2：Store.get_snapshot/Store.memory_reject；memory 2：apply_summary/fallback_summary；materials 1：read_material；episode 1：set_episode_opportunity）。
- 剩余原因与建议（更新）：① error 243：expert 26 仍无匹配 unit error 文案（需向 knowledge fixtures 增输入或 waive）；新 9 case 已关闭 7 条后，其余仍是“负向 case 未录/unit 文案未触发/internal 未纳入 36”的组合；下一轮优先补 expert fixtures、episode review/decide/data/materials/store 的剩余负向输入，以及对 §4 之外内部 raise 逐条复核。② export 15：`definition`/`text_schema` 可考虑接受 import 期证明；`compress_memory`/`apply_summary`/`fallback_summary` 需 overflow 记忆 case；`get_news` 等需模型调用对应工具；`read_material` 需 chat-file 模型 tool_call；`render_action_report` 需 action_mode 问题；`Store.memory_reject` 需 reject case；`get_snapshot`/`set_episode_opportunity` 无调用者（可 waive）。
- 风险：recorder 可能继续加 case（本轮 137→146；执行前以最新 evidence 复核；本次 `--evidence --write` 时 146）；工具 error 依赖 `.effects` DB 记录与 agent 捕获行为，若重录导致 `.effects` 格式/事件变更需重核；unit 行号（trajectory 171/173/174/178/338 等）与 CLI case 名/args 变化需复核；attestation 指纹随 ledger 变化，须最后执行；`definition`/`text_schema` import 期、parent command 等仍为审阅边界项。
## 12. 第四批绑定扩展（2026-12-23；158-case 快照；新增 5 条 + 强化 2 条）

**状态**：`rust/obligations-bindings.proposed.toml` 由 171 → **176 条**（+5 error bindings；另 2 条既有 binding 增加新 case 引用），proposed，仍未激活；真实仓库无 active bindings/decisions，未 waive/attest，未改源码/case。**真实仓库只更新 proposed + 本文件 + `OBLIGATIONS-APPROVAL-SIMULATION.md`**（诊断 OBLIGATIONS*.json 的刷新已还原，见 12.4）。

### 12.1 12 个新 error case 的逐条归属（含“已绑/已 matched”不重复）

前三批后基线：158-case 快照（未出现后述 env 漂移时）171 bindings = **506 uncovered + 6 family = 512 block**。12 个新 case 全部为 exit 1、error-path；其中 **5 条对应此前 uncovered 的 error obligation（新增绑定）**，**2 条强化既有绑定**，**4 条对应已 matched 的 obligation（无需/不能新增）**，另 1 条（portfolio duplicate 等）细分见下：
| 组 | 新 case | stderr / effects 证据 | 对应 obligation 与源码 raise | 处理 |
|---|---|---|---|---|
| portfolio | `ask-invalid-portfolio-asof-naive` | stderr=`错误: as_of 须为带时区的 ISO 时间` | `planning.validate_portfolio` as_of（planning.py:48；cli.py:300 parse_portfolio） | 已绑（第一批 `unit:rust/planning:254`）→ **强化**：cases 加 `cli:ask-invalid-portfolio-asof-naive` |
| portfolio | `ask-invalid-portfolio-duplicate-symbol` | stderr=`错误: 持仓代码须为不重复的六位代码` | `planning.validate_portfolio` 重复代码（planning.py:37） | 已 **matched**（不新增；无绑定必要） |
| portfolio | `ask-invalid-portfolio-fee-bps` | stderr=`错误: fee_bps 必须是有限的非负数，且不超过 1000` | `planning._number`（planning.py:17 模板 `{label} 必须是有限的非负数，且不超过 {maximum:g}`；label=fee_bps, maximum=1000；validate_portfolio 调用） | 已绑（第一批 `cli:ask-invalid-portfolio-cash`）→ **强化**：cases 加 `cli:ask-invalid-portfolio-fee-bps` |
| portfolio | `ask-invalid-portfolio-too-many-positions` | stderr=`错误: positions 须为最多 20 项的列表；空仓使用 []` | `planning.validate_portfolio` positions 数量（planning.py:30） | 已 **matched**（不新增） |
| backtest | `backtest-history-illegal-ohlc` | stderr=`错误: Invalid OHLC range`；effects 同文案 | `data.get_history`（data.py:408；backtest.py:102 get_history→校验） | **新增绑定**（未误绑 strategy.validate_frame——该 case 未到 validate_frame） |
| backtest | `backtest-history-missing` | stderr=`错误: 510300: missing or unexpected trading dates / insufficient warmup` | `strategy.validate_frame`（strategy.py:77；backtest.py:104 `_validate_frame`，import 自 strategy） | **新增绑定**（obligation id 被截断为 `...trading d`，按源码/全文匹配） |
| backtest | `backtest-history-out-of-range` | stderr=`错误: Provider returned dates outside requested range` | `data.get_history`（data.py:410；backtest.py:102） | **新增绑定** |
| backtest | `backtest-history-zero-volume` | stderr=`错误: Nonpositive, zero-volume, or nonfinite history` | `data.get_history`（data.py:405；backtest.py:102） | **新增绑定** |
| episode | `episode-run-missing-decision-fields` | stderr 空；exit 1；`.effects` DB events `episode_decide` result.error=`arguments.decision: unknown or missing properties` | `agent.validate` `{path}: unknown or missing properties`（agent.py:181；agent.py:902 episode 分支先 validate(arguments,schema)） | **新增绑定**（同一 obligation 含 `episode-run-review-missing-fields` 两个 case refs） |
| episode | `episode-run-review-missing-fields` | `.effects` DB events `episode_submit_review` result.error=`arguments.review: unknown or missing properties` | 同上 `agent.validate`（path=arguments.review） | 同上（并入同一绑定） |
| episode | `episode-run-reduce-too-much` | `.effects` `episode_decide` error=`target_weight: reduce must be below current weight` | `trajectory.validate_decision` target_weight: reduce（trajectory.py） | 已 **matched**（不新增） |
| episode | `episode-run-sell-without-position` | `.effects` `episode_decide` error=`action: no position to manage` | `trajectory.validate_decision` action: no position（trajectory.py） | 已 **matched**（不新增） |

**结论：新增 5 条**（不是 12 条）：backtest 4 条（data.get_history×3 + strategy.validate_frame×1）+ episode 1 条（agent.validate unknown properties，2 个 case refs）。portfolio 4 条全部已被旧绑定/已 matched 覆盖；episode reduce/sell 2 条已 matched；故“预计 180+”实际为 176（5 条新增 + 2 条强化）。**未新增 flag/command/export**（新 case 使用的 flag 与 command 已全部绑定；新触达的 export 如 agent.validate、data.get_history、strategy.validate_frame、planning.validate_portfolio 等均已在早批绑定或已 matched，且 `strategy.validate_frame`/`planning.validate_portfolio` 的 error 文案对应 obligation 已 matched 的分支不受影响）。

### 12.2 第四批验证（`%TEMP%\oblig-bind-verify4\repo`，158 cases）

命令：复制 proposed 为 active 后 `rust-anything obligations "%TEMP%\oblig-bind-verify4\repo" --check --json`（副本为 158-case、677-uncovered 快照，未含 12.4 的 env 漂移）。
| 项目 | 旧 171 bindings | +第四批 5 后 |
|---|---:|---:|
| uncovered | **506** | **501** |
| family blockers | 6 | 6 |
| block `app lift` | **512** | **507** |
| validation error | 0 | **0** |
| removed | — | **5（恰为新 id 集合）** |
| new uncovered | — | **0** |

- `before−after` 差集 = 5 个新增 obligation id，`after−before` = 0；既有 171 条 + 新增 5 条共 176 条全部被接受；`after` 中无新增 id；`--check` exit 1（仍有剩余）。
- 强化 2 条既有 binding（`planning.validate_portfolio as_of` cases 加 asof-naive；`planning._number` cases 加 fee-bps）均被接受，不改变差集；这两条旧 obligation 在强化前已绑定/关闭，新增的只是更直接的 CLI 证据。

### 12.3 158-case 全批准模拟（第三次）

在全新副本 `%TEMP%\oblig-full-sim3\repo`（158 cases，171→176 bindings）按顺序执行：176 bindings → 248 waive（39 组，§1–§4）→ 6 family attest：
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，含 env 漂移） | 678 | 6 | 684 | 0 | 0 | 未动真实仓库；678/684；744 ledger |
| 副本 baseline（未加 waive，176 bindings） | **502** | 6 | **508** | 0 | 0 | 含漂移 env:QAGENT_KNOWLEDGE_DIR（原 158 快照为 501/507） |
| ① 248 条 waive 后 | **254** | 6 | **260** | **248** | 0 | 39 组 exit 0、跳过 0、被拒 0；ADRs 009–047；剩余 error 238 + export 15 + env 1 |
| ② 6 family attest 后（最终） | **254** | **0** | **254** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 模拟最终 **254 uncovered（error-path 238 + export 15 + env 1）**、family 0、waived 248、attested 6、block 254；`--check` exit 1。**若把漂移新增的 `env:QAGENT_KNOWLEDGE_DIR` 按 out-of-scope 加入 waive（需用户批准；site `scripts/record_original.py:192`）则为 253**；预计的“约 245”未达到，原因是第四批实际只新增 5 条可绑 id（不是 9–12 条），且账本新增 1 条 env（258 − 5 + 1 = 254）。
- 账目：**744 = matched 66 + bound 176 + waived 248 + uncovered 254**（env 漂移使 ledger 由 743→744）。
- 39 组 waive 在 176 bindings 后仍全部 blocking（skipped 0）；探针 `command:runs`/`#ask` 仍 exit 2 `nothing to waive: … has a recorded case`；attest 6/6 exit 0；副本生成 active bindings/decisions + ADR-009…053，**仅副本**。
- 剩余 error 238 分布（模拟最终）：episode 62、agent 35、expert 26、data 23、paper 22、materials 21、store 15、episode_runtime 9、paper_data 7、strategy 7、cli 5、planning 5、memory 3、backtest 2、paper_runner 1；export 15 不变（§10.5）；env 1=`env:QAGENT_KNOWLEDGE_DIR`。
- 相对于第二次模拟（146 快照 171 bindings，最终 258）：**258 → 254（−4）**：第四批 −5 bindings，加 env 漂移 +1；同口径（不计新 env）为 253。
### 12.4 账本漂移与风险（重要）

- **新 env 漂移**：在 158-case 验证之后，仓库 `scripts/record_original.py` 增加读取 `QAGENT_KNOWLEDGE_DIR`（录制 harness 支持；第 192 行注释/读取），`--check` 新增 **`env:QAGENT_KNOWLEDGE_DIR`**（1 条，uncovered），真实账本 743→**744**、真实 uncovered 677→**678**、block 683→**684**；176 bindings 下真实为 **502/508**。按早前范围（scripts/ 不移植），建议用户批准将其加入 §1 out-of-scope waive（`env:QAGENT_KNOWLEDGE_DIR`，reason：录制脚本支持项，纯 Rust CLI/安装态不读取）；**本次未 waive**。
- **验证与漂移时点**：verify4 的 501/507 是 158-case/677-uncovered（含 171 bindings 序列）时的结果；模拟 sim3 的 502/508 与最终 254 含上述 env 漂移。两者差值仅这 1 条 env；错误/导出新增 5 条在两种时点均成立（可在漂移后的 `--check` 再复核）。
- **诊断文件**：本轮刷新过 `rust/OBLIGATIONS*.json` 以确认 744/678 与 env site，但为遵守“真实仓库只更新 3 个文件”，已把 `OBLIGATIONS.json`/`OBLIGATIONS.evidence.json` 还原到 HEAD；报告中的 744/678 为依据最新源码/`--check` 的漂移后数字，执行前请重跑 `--evidence --write`。
- 其它风险：recorder 可能继续增 case；`episode-run-*` tool error 在 `.effects` DB events（非 stderr）依赖录制格式；`unit:` 行号（trajectory 171/173/174/178/338、planning:254 等）与 CLI case 名变化需复核；export 61 条为静态调用链证明；attest 指纹随 ledger 变化须最后执行；`definition`/`text_schema` import 期、parent command 等审阅边界项仍开放。
## 13. 第五批绑定扩展（2026-12-23；170-case 快照；新增 12 条 expert error 绑定）

**状态**：`rust/obligations-bindings.proposed.toml` 由 176 → **188 条**（+12 expert error bindings；proposed，仍未激活）。真实仓库无 active bindings/decisions，未 waive/attest，未改源码/case；只更新 proposed + 本文件 + `OBLIGATIONS-APPROVAL-SIMULATION.md`。

### 13.1 12 个 `ask-knowledge-*` case 的触发点逐条核对

新 case 机制：case argv 均为 `ask 看看历史案例`，exit 1、stderr 空；scripted model 在 `app-fixture.json` 中调用 `get_historical_cases` 工具；`QAGENT_KNOWLEDGE_DIR=knowledge`（`env.add.QAGENT_KNOWLEDGE_DIR = "knowledge"`）触发 `scripts/record_original.py:191-192` 的 seam（仅当进程 env 存在时 patch `qagent.expert.KNOWLEDGE/PROTOCOL_PATH/CASES_PATH`），`expert.get_historical_cases` 读取 `.in/knowledge/historical_cases.json`；错误由 agent 工具循环捕获并写入 `.effects` tool event（`name=get_historical_cases`、`result.error`），并在 stdout 的 `未完成事项：- get_historical_cases: <msg>` 与 `历史案例读取失败，错误已记录。` 中呈现。全部 12 条只按 stdout/effects 中**实际出现的那一条**文案与 expert.py raise 行对齐；未按“可能触发”过绑。
| # | obligation | case | 触发输入（`.in/knowledge/historical_cases.json`） | raise 路径 / 证据 |
|---:|---|---|---|---|
| 1 | `error:src/qagent/expert.py#_read_json:raise ValueError("研究资料不是有效 UTF-8 JSON") from exc` | `cli:ask-knowledge-bad-json` | 41 字节截断 JSON（`{"schema_version": 1, "source_records": [`），解析失败 | cli:ask-knowledge-bad-json（argv=['ask', '看看历史案例']，exit 1，stderr 空；stdout `未完成事项：- get_historical_cases: 研究资料不是有效 UTF-8 JSON`；.effects tool event 含 `研究资料不是有效 UTF-8 JSON`）；触发输入：historical_cases.json 仅 41 字节、是截断 JSON（`{"schema_version": 1, "source_records": [`），JSON/UTF-8 解析失败；expert.py:25 `raise ValueError("研究资料不是有效 UTF-8 JSON") from exc`（`_read_json` 读取 CASES_PATH；QAGENT_KNOWLEDGE_DIR seam 将 CASES_PATH 指向 .in/knowledge/historical_cases.json） |
| 2 | `error:src/qagent/expert.py#_read_json:raise ValueError("研究资料版本无效")` | `cli:ask-knowledge-bad-version` | `schema_version=2`（期望 1） | cli:ask-knowledge-bad-version（argv=['ask', '看看历史案例']，exit 1，stderr 空；stdout `未完成事项：- get_historical_cases: 研究资料版本无效`；.effects tool event 含 `研究资料版本无效`）；触发输入：historical_cases.json 的 `schema_version=2`（期望 1）；expert.py:27 `raise ValueError("研究资料版本无效")`（schema_version 校验，`_read_json`） |
| 3 | `error:src/qagent/expert.py#_read_json:raise ValueError("研究资料超过大小上限")` | `cli:ask-knowledge-too-large` | 文件 2,000,001 字节（全 `a`）；大小检查先于 JSON 解析，仅触发本 raise | cli:ask-knowledge-too-large（argv=['ask', '看看历史案例']，exit 1，stderr 空；stdout `未完成事项：- get_historical_cases: 研究资料超过大小上限`；.effects tool event 含 `研究资料超过大小上限`）；触发输入：historical_cases.json 为 2,000,001 字节（全 `a`，> MAX_FILE_BYTES）；因大小检查先于 JSON 解析，仅触发本 raise，不绑 bad-json；expert.py:21 `raise ValueError("研究资料超过大小上限")`（`_read_json` 在解码/解析前先查文件大小） |
| 4 | `error:src/qagent/expert.py#_sources:raise ValueError("来源 ID 重复")` | `cli:ask-knowledge-duplicate-source-id` | `source_records=[S1, S1]`（重复 id） | cli:ask-knowledge-duplicate-source-id（argv=['ask', '看看历史案例']，exit 1，stderr 空；stdout `未完成事项：- get_historical_cases: 来源 ID 重复`；.effects tool event 含 `来源 ID 重复`）；触发输入：source_records=[S1,S1]（重复 id）；expert.py:96 `raise ValueError("来源 ID 重复")`（`_sources` 遍历 source_records，重复 id 即抛） |
| 5 | `error:src/qagent/expert.py#_url:raise ValueError("研究资料 URL 无效")~2` | `cli:ask-knowledge-source-url-invalid` | `source_records[0].url=ftp://example.test/s1`；字符串且 ≤2000，scheme 非 http/https → 命中 `_url` **第二个** raise（后缀 `~2`，expert.py:68），未绑第 65 行第一个同名 raise | cli:ask-knowledge-source-url-invalid（argv=['ask', '看看历史案例']，exit 1，stderr 空；stdout `未完成事项：- get_historical_cases: 研究资料 URL 无效`；.effects tool event 含 `研究资料 URL 无效`）；触发输入：source_records[0].url=`ftp://example.test/s1`（字符串且 ≤2000，但 scheme=ftp 非 http/https，命中第二分支）；expert.py:68 的第二个 `raise ValueError("研究资料 URL 无效")`（obligation 后缀 `~2`）：`_sources` 第 97 行 `_url(row.get("url"))`；`_url` 第 64 行先过 `isinstance/len<=2000`，随后第 66-68 行校验 scheme/hostname/凭据；未绑第 65 行第一个同名 raise |
| 6 | `error:src/qagent/expert.py#get_historical_cases:raise ValueError("案例 ID 重复")` | `cli:ask-knowledge-duplicate-case-id` | `cases=[CASE-1, CASE-1]`（重复 id） | cli:ask-knowledge-duplicate-case-id（argv=['ask', '看看历史案例']，exit 1，stderr 空；stdout `未完成事项：- get_historical_cases: 案例 ID 重复`；.effects tool event 含 `案例 ID 重复`）；触发输入：cases=[CASE-1, CASE-1]（重复 id）；expert.py:176 `raise ValueError("案例 ID 重复")`（get_historical_cases 遍历 cases 去重） |
| 7 | `error:src/qagent/expert.py#get_historical_cases:raise ValueError("案例 provenance 无效")` | `cli:ask-knowledge-provenance-invalid` | `cases[0].provenance=bad`（字符串而非对象） | cli:ask-knowledge-provenance-invalid（argv=['ask', '看看历史案例']，exit 1，stderr 空；stdout `未完成事项：- get_historical_cases: 案例 provenance 无效`；.effects tool event 含 `案例 provenance 无效`）；触发输入：cases[0].provenance=`bad`（字符串而非对象）；expert.py:181 `raise ValueError("案例 provenance 无效")`（get_historical_cases 校验 provenance 须为对象） |
| 8 | `error:src/qagent/expert.py#get_historical_cases:raise ValueError("案例证据数量无效")` | `cli:ask-knowledge-evidence-count-invalid` | `cases[0].evidence=[]`（长度 0，不在 1..20） | cli:ask-knowledge-evidence-count-invalid（argv=['ask', '看看历史案例']，exit 1，stderr 空；stdout `未完成事项：- get_historical_cases: 案例证据数量无效`；.effects tool event 含 `案例证据数量无效`）；触发输入：cases[0].evidence=[]（长度 0，不在 1..20）；expert.py:190-191 `if not isinstance(raw_evidence, list) or not 1 <= len(raw_evidence) <= 20: raise ValueError("案例证据数量无效")` |
| 9 | `error:src/qagent/expert.py#_evidence:raise ValueError("案例引用了未登记来源")` | `cli:ask-knowledge-unregistered-source` | `evidence[0].source_id=S2`，但 source_records 只有 S1 | cli:ask-knowledge-unregistered-source（argv=['ask', '看看历史案例']，exit 1，stderr 空；stdout `未完成事项：- get_historical_cases: 案例引用了未登记来源`；.effects tool event 含 `案例引用了未登记来源`）；触发输入：evidence[0].source_id=`S2`，但 source_records 只有 `S1`；expert.py:107 `raise ValueError("案例引用了未登记来源")`（`_evidence` 校验 source_id 必须在 source_records） |
| 10 | `error:src/qagent/expert.py#_evidence:raise ValueError("证据时间精度无效")` | `cli:ask-knowledge-evidence-precision-invalid` | `evidence[0].published_at_precision=hour`（不在允许精度） | cli:ask-knowledge-evidence-precision-invalid（argv=['ask', '看看历史案例']，exit 1，stderr 空；stdout `未完成事项：- get_historical_cases: 证据时间精度无效`；.effects tool event 含 `证据时间精度无效`）；触发输入：evidence[0].published_at_precision=`hour`（不在允许精度集合）；expert.py:115 `raise ValueError("证据时间精度无效")`（`_evidence` 校验 published_at_precision） |
| 11 | `error:src/qagent/expert.py#_time:raise ValueError(label + "须含时区")` | `cli:ask-knowledge-decision-time-naive` | `cases[0].decision_at=2026-04-24T00:00:00`（无时区）→ `_time(...,"案例决策时间")` → `label + "须含时区"`；未绑 `_time:...无效` | cli:ask-knowledge-decision-time-naive（argv=['ask', '看看历史案例']，exit 1，stderr 空；stdout `未完成事项：- get_historical_cases: 案例决策时间须含时区`；.effects tool event 含 `案例决策时间须含时区`）；触发输入：cases[0].decision_at=`2026-04-24T00:00:00`（无时区偏移）；不绑两条 `_time:...无效`（未触发）；expert.py:178 `decision_at = _time(row.get("decision_at"), "案例决策时间")`，`_time` 第 41 行对 naive 时间 `raise ValueError(label + "须含时区")` |
| 12 | `error:src/qagent/expert.py#get_historical_cases:raise ValueError("案例标的无效")` | `cli:ask-knowledge-symbols-invalid` | `cases[0].symbols=510300`（字符串而非列表） | cli:ask-knowledge-symbols-invalid（argv=['ask', '看看历史案例']，exit 1，stderr 空；stdout `未完成事项：- get_historical_cases: 案例标的无效`；.effects tool event 含 `案例标的无效`）；触发输入：cases[0].symbols=`510300`（字符串而非列表）；expert.py:198 `raise ValueError("案例标的无效")`（get_historical_cases 校验 symbols 须为非空列表/合法代码） |

- 触发证据格式（所有 12 条一致）：stdout 含 `未完成事项：` → `- get_historical_cases: <文案>` 与 `历史案例读取失败，错误已记录。`；`.effects` 的 DB `events` `tool` 行（`cases-0`/`get_historical_cases`）`result.error=<文案>`；exit 1。由于 exit≠0，这些 CLI case **不会自动 matched**（env note 也显示 `cli:ask-knowledge-… is not read: it records exit code 1`），必须显式 `[[bind]]`；这正是为什么 170-case 下 `--check` 仍 678 uncovered。

### 13.2 未纳入/不绑的 expert error（残余 14 条）与原因

26 条 expert uncovered 中，本轮绑 12 条；余 14 条及不绑原因：

```text
error:src/qagent/expert.py#_evidence:raise ValueError("证据与来源 URL 不一致")
error:src/qagent/expert.py#_evidence:raise ValueError("证据与来源发布时间不一致")
error:src/qagent/expert.py#_evidence:raise ValueError("证据记录无效")
error:src/qagent/expert.py#_identifier:raise ValueError("案例或来源 ID 无效")
error:src/qagent/expert.py#_sources:raise ValueError("来源记录数量无效")
error:src/qagent/expert.py#_sources:raise ValueError("来源记录无效")
error:src/qagent/expert.py#_sources:raise ValueError("来源记录无效")~2
error:src/qagent/expert.py#_text:raise ValueError("研究资料文本无效")
error:src/qagent/expert.py#_texts:raise ValueError("研究资料列表无效")
error:src/qagent/expert.py#_time:raise ValueError(label + "无效")
error:src/qagent/expert.py#_time:raise ValueError(label + "无效") from exc
error:src/qagent/expert.py#_url:raise ValueError("研究资料 URL 无效")
error:src/qagent/expert.py#get_historical_cases:raise ValueError("案例数量无效")
error:src/qagent/expert.py#get_historical_cases:raise ValueError("案例记录无效")
```

- `_url` 剩余 1 条（expert.py:65 第一个 `研究资料 URL 无效`）：`source-url-invalid` 输入 `ftp://` 走的是第二个（scheme 分支，~2），第一个分支（非字符串/超 2000 长度）无 case 触发；**不绑**。
- `_time:raise ValueError(label + "无效")` 两条（expert.py:33 与 :37 `from exc`）：12 个 case 中无触发“无效”文案的时间（`decision-time-naive` 只触发“须含时区”）；**不绑**。
- `_sources` 的 `来源记录无效` 两条（expert.py:86 与 :93）：duplicate-source-id 触发的是 `来源 ID 重复`（:96）；source-url-invalid 触发的是 `_url`（:68），均未走来源记录无效分支；**不绑**。
- 其余 9 条（`_evidence` 证据与来源 URL 不一致/发布时间不一致/证据记录无效、`_identifier` 案例或来源 ID 无效、`_sources` 来源记录数量无效、`_text` 研究资料文本无效、`_texts` 研究资料列表无效、`get_historical_cases` 案例数量无效/案例记录无效）没有对应新 case 的 stdout/effects 文案；**不绑**（需再补 knowledge fixture 输入或按用户审批 waive）。
- **未过绑**：`bad-json` 只报 `研究资料不是有效 UTF-8 JSON`（未同时绑版本/大小）；`too-large` 只报 `研究资料超过大小上限`（大小检查先于解析，未绑 bad-json）；`source-url-invalid` 只绑 `_url` 第二个 raise；`decision-time-naive` 只绑 `须含时区`；其余 case 各只对应其实际输出的单条 raise。

### 13.3 第五批验证（`%TEMP%\oblig-bind-verify5\repo`，170 cases）
| 项目 | 旧 176 bindings（副本 baseline） | +第五批 12 后 |
|---|---:|---:|
| uncovered | **502** | **490** |
| family blockers | 6 | 6 |
| block `app lift` | **508** | **496** |
| validation error | 0 | **0** |
| removed | — | **12（恰为新 id 集合）** |
| new uncovered | — | **0** |

- 命令：把 proposed 复制为副本 active `rust/obligations-bindings.toml` 后 `rust-anything obligations "%TEMP%\oblig-bind-verify5\repo" --check --json` → exit 1、无 validation error、uncovered 502→490、block 508→496、差集恰为 12 个新增 obligation id、new 0；188 条全部被接受。

### 13.4 170-case 全批准模拟（第四次）

在全新副本 `%TEMP%\oblig-full-sim4\repo`（170 cases，188 bindings）按顺序执行 188 bindings → 248 waive（39 组，同 §1–§4）→ 6 family attest：
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（188 bindings，未 waive） | **490** | 6 | **496** | 0 | 0 | 含 env 漂移（env 9：expert 错误的 QAGENT_KNOWLEDGE_DIR 仍 1 条） |
| ① 248 条 waive 后 | **242** | 6 | **248** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **242** | **0** | **242** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `--check --json`：**uncovered 242（error-path 226 + export 15 + env 1）**、families []、waived 248、attested 6、wildcards 0、fallbacks 0、notes []；exit 1，文本 `Standing …: 242 block app lift`。
- 账目：**744 = matched 66 + bound 188 + waived 248 + uncovered 242**。
- 相对第三次模拟 254（error 238 + export 15 + env 1）：**254 → 242（−12 = 第五批 12 条 expert bindings）**；env:QAGENT_KNOWLEDGE_DIR 仍留 1（见 13.5）；若用户批准该 env 的 out-of-scope waiver，则最终 **241**。
- error 226 分布：episode 62、agent 34、paper 22、materials 21、data 20、store 15、expert 14、episode_runtime 9、paper_data 7、strategy 6、cli 5、planning 5、memory 3、backtest 2、paper_runner 1；export 15 同 §10.5；env 1=`env:QAGENT_KNOWLEDGE_DIR`。
### 13.5 env:QAGENT_KNOWLEDGE_DIR（1 条）的处理建议

- 新 12 个 ask-knowledge 用例通过 `env.add.QAGENT_KNOWLEDGE_DIR` 设置该变量，但读取它的只有 `scripts/record_original.py:192`（录制 harness 的 expert 路径 seam；用于生成历史案例知识 fixture），qagent CLI 运行期并不读取它；且这些 case exit 1，env 不会被 CLI 自动读取。故 **不建议**用 ask-knowledge case 绑定 env obligation（会把录制 harness 的变量误当 qagent 行为）。
- 按既有 ADR-001/MAP 范围（scripts/ 不移植），建议用户批准把 `env:QAGENT_KNOWLEDGE_DIR` 加入 out-of-scope waive（reason：录制 harness 的 knowledge fixture 目录 seam，非 qagent CLI/安装态读取项）；批准后模拟最终 242→241。

### 13.6 风险与复核

- **快照/账本**：170 cases、744 ledger、真实 678/684；执行前必须重跑 `--evidence --write` + `--check`；若 recorder 再增 case 或 `QAGENT_KNOWLEDGE_DIR` seam 改动，需复核 12 条绑定与 14 条残余 expert error。
- **绑定依赖**：12 条都依赖 `ask-knowledge-*` 的 exit 1、stdout `未完成事项`/effects tool event 与 `.in/knowledge/historical_cases.json` 特定坏输入；若重录/改输入或 seam 行为变化，文案/路径可能改变，需重新核对。
- **残余 expert 14**：多为未触发分支/重复 raise；下一轮可补 `bad-url-type`（非字符串/超长 URL → `_url` 第一个）、`bad-time`（`label + 无效` 两分支难以区分，可只选一个或按源码可达性）、`source-invalid`（来源记录无效的两种结构）、`identifier-invalid`、`case-count`/`case-record`/`evidence-url-mismatch`/`published-mismatch`/`text-invalid`/`texts-invalid` 等 knowledge fixture；或对真正不可达/重复项经用户批准 waive。
- **其它**：export 15 与 env 1 的未关闭原因不变（§10.5/13.5）；attest 指纹随 ledger 变化须最后执行；历史批次的审阅边界项（parent command、definition/text_schema import 期、memory-approve-missing exit1 等）仍开放；真实仓库无 active bindings/decisions。
## 14. 第六批绑定扩展（2026-12-23；184-case 快照；新增 18 error + 1 export = 19）

**状态**：`rust/obligations-bindings.proposed.toml` 由 188 → **207 条**（+19，proposed，仍未激活）；真实仓库无 active bindings/decisions，未 waive/attest、未改源码/case、未 `--evidence --write`（使用 lead 已刷新的 184-case 证据）。本批全部使用**现有 184 cases**（0 新录）：14 个新 `ask-knowledge-*` + 4 个既有漏绑 error + 1 个既有 export。

### 14.1 验证（`%TEMP%\oblig-bind-verify6\repo`，184 cases，188→207 bindings）
| 项目 | 旧 188 bindings（副本 baseline） | +第六批 19 后 |
|---|---:|---:|
| uncovered | **490** | **471** |
| family blockers | 6 | 6 |
| block `app lift` | **496** | **477** |
| validation error | 0 | **0** |
| removed | — | **19（恰为新 id 集合）** |
| new uncovered | — | **0** |

- 命令：把 proposed 复制为副本 active `rust/obligations-bindings.toml` 后 `rust-anything obligations "%TEMP%\oblig-bind-verify6\repo" --check --json` → exit 1、无 validation error；`before−after` 差集 = 19 个新 id（14 expert + 4 error + 1 export），`after−before` = 0；207 条全部被接受。
- 未发现这些 case 还诚实触达了其它 uncovered obligation（逐 case 检查 stderr/stdout/effects 与 fixture 输入；每个 case 只命中表中一条；未过绑：`_source` dict/list、`_time` nonstring/unparseable、`_url` 第一个 vs `~2` 均按输入/源码行区分；`paper-create-bad-date` 仅 `Invalid isoformat string` 不绑 `Dates must use`；`episode-run-*` 的 `工具不在本轮白名单中` 两 case 属同一 obligation）。

### 14.2 19 条绑定清单（逐条 reason/证据；完整 reason 见 TOML §14）

**A. 14 条 expert 残余（新 `ask-knowledge-*` cases；184 快照）**
| # | obligation | case | 输入/证据 | 源码行 |
|---:|---|---|---|---|
| 1 | `error:src/qagent/expert.py#_evidence:raise ValueError("证据与来源 URL 不一致")` | `cli:ask-knowledge-evidence-url-mismatch` | cli:ask-knowledge-evidence-url-mismatch（argv=['ask', '看看历史案例']，exit 1；stderr 空；stdout `未完成事项：- get_historical_cases: 证据与来源 URL 不一致`；.effects tool event（get_historical_cases）result.error=`证据与来源 URL 不一致`）；触发输入：source_records[0].url=`https://example.test/s1`，evidence[0].url=`https://example.test/s2`；expert.py:109-111 `_evidence` 校验 url 与登记来源一致，`另一方面 url != record.get("url")` 即抛；ask flow：scripted model 在 app-fixture.json tool_calls 调 get_historical_cases；QAGENT_KNOWLEDGE_DIR=knowledge 经 scripts/record_original.py:191-202 seam patch expert.CASES_PATH 指向 .in/knowledge/historical_cases.json。 | — |
| 2 | `error:src/qagent/expert.py#_evidence:raise ValueError("证据与来源发布时间不一致")` | `cli:ask-knowledge-evidence-time-mismatch` | cli:ask-knowledge-evidence-time-mismatch（argv=['ask', '看看历史案例']，exit 1；stderr 空；stdout `未完成事项：- get_historical_cases: 证据与来源发布时间不一致`；.effects tool event（get_historical_cases）result.error=`证据与来源发布时间不一致`）；触发输入：source_records[0].published_at=`2026-04-20T00:00:00+00:00`，evidence[0].published_at=`2026-04-21T00:00:00+00:00`；expert.py:112-119 `_evidence` 解析 published 后与来源发布时间比对，不等即抛；ask flow：scripted model 在 app-fixture.json tool_calls 调 get_historical_cases；QAGENT_KNOWLEDGE_DIR=knowledge 经 scripts/record_original.py:191-202 seam patch expert.CASES_PATH 指向 .in/knowledge/historical_cases.json。 | — |
| 3 | `error:src/qagent/expert.py#_evidence:raise ValueError("证据记录无效")` | `cli:ask-knowledge-evidence-record-invalid` | cli:ask-knowledge-evidence-record-invalid（argv=['ask', '看看历史案例']，exit 1；stderr 空；stdout `未完成事项：- get_historical_cases: 证据记录无效`；.effects tool event（get_historical_cases）result.error=`证据记录无效`）；触发输入：cases[0].evidence=[`S1`]（字符串而非对象）；expert.py:104 `if not isinstance(row, dict): raise ValueError("证据记录无效")`；ask flow：scripted model 在 app-fixture.json tool_calls 调 get_historical_cases；QAGENT_KNOWLEDGE_DIR=knowledge 经 scripts/record_original.py:191-202 seam patch expert.CASES_PATH 指向 .in/knowledge/historical_cases.json。 | — |
| 4 | `error:src/qagent/expert.py#_identifier:raise ValueError("案例或来源 ID 无效")` | `cli:ask-knowledge-identifier-invalid` | cli:ask-knowledge-identifier-invalid（argv=['ask', '看看历史案例']，exit 1；stderr 空；stdout `未完成事项：- get_historical_cases: 案例或来源 ID 无效`；.effects tool event（get_historical_cases）result.error=`案例或来源 ID 无效`）；触发输入：cases[0].id=`bad id`（不匹配 IDENTIFIER 正则）；expert.py:174 `_identifier(row.get("id"))` → :45-47 抛；ask flow：scripted model 在 app-fixture.json tool_calls 调 get_historical_cases；QAGENT_KNOWLEDGE_DIR=knowledge 经 scripts/record_original.py:191-202 seam patch expert.CASES_PATH 指向 .in/knowledge/historical_cases.json。 | — |
| 5 | `error:src/qagent/expert.py#_sources:raise ValueError("来源记录数量无效")` | `cli:ask-knowledge-source-count-invalid` | cli:ask-knowledge-source-count-invalid（argv=['ask', '看看历史案例']，exit 1；stderr 空；stdout `未完成事项：- get_historical_cases: 来源记录数量无效`；.effects tool event（get_historical_cases）result.error=`来源记录数量无效`）；触发输入：source_records=`S1`（字符串，既非 list 也非 dict，`_sources` 第 89 行 `not isinstance(rows, list)`）；expert.py:82-89 `_sources` 数量校验；ask flow：scripted model 在 app-fixture.json tool_calls 调 get_historical_cases；QAGENT_KNOWLEDGE_DIR=knowledge 经 scripts/record_original.py:191-202 seam patch expert.CASES_PATH 指向 .in/knowledge/historical_cases.json。 | — |
| 6 | `error:src/qagent/expert.py#_sources:raise ValueError("来源记录无效")` | `cli:ask-knowledge-source-record-invalid-dict` | cli:ask-knowledge-source-record-invalid-dict（argv=['ask', '看看历史案例']，exit 1；stderr 空；stdout `未完成事项：- get_historical_cases: 来源记录无效`；.effects tool event（get_historical_cases）result.error=`来源记录无效`）；触发输入：source_records={`S1`: `x`}（dict 且 value 非 dict，命中 :86 的 dict-values 分支）；expert.py:85-86 `if isinstance(rows, dict): if any(not isinstance(row, dict) ...): raise ValueError("来源记录无效")`（**第一个** 来源记录无效 raise）；ask flow：scripted model 在 app-fixture.json tool_calls 调 get_historical_cases；QAGENT_KNOWLEDGE_DIR=knowledge 经 scripts/record_original.py:191-202 seam patch expert.CASES_PATH 指向 .in/knowledge/historical_cases.json。 | — |
| 7 | `error:src/qagent/expert.py#_sources:raise ValueError("来源记录无效")~2` | `cli:ask-knowledge-source-record-invalid-list` | cli:ask-knowledge-source-record-invalid-list（argv=['ask', '看看历史案例']，exit 1；stderr 空；stdout `未完成事项：- get_historical_cases: 来源记录无效`；.effects tool event（get_historical_cases）result.error=`来源记录无效`）；触发输入：source_records=[`S1`]（list 且元素为字符串，命中 :93 的逐行类型分支）；expert.py:92-93 `for row in rows: if not isinstance(row, dict): raise ValueError("来源记录无效")`（**第二个** 来源记录无效 raise，后缀 `~2`）；ask flow：scripted model 在 app-fixture.json tool_calls 调 get_historical_cases；QAGENT_KNOWLEDGE_DIR=knowledge 经 scripts/record_original.py:191-202 seam patch expert.CASES_PATH 指向 .in/knowledge/historical_cases.json。 | — |
| 8 | `error:src/qagent/expert.py#_text:raise ValueError("研究资料文本无效")` | `cli:ask-knowledge-text-invalid` | cli:ask-knowledge-text-invalid（argv=['ask', '看看历史案例']，exit 1；stderr 空；stdout `未完成事项：- get_historical_cases: 研究资料文本无效`；.effects tool event（get_historical_cases）result.error=`研究资料文本无效`）；触发输入：cases[0].evidence[0].summary=123（非字符串；_evidence:138 `_text(row.get("summary"))`）；expert.py:138 → `_text` :51-53 `if not isinstance(value, str) or ...: raise ValueError("研究资料文本无效")`；ask flow：scripted model 在 app-fixture.json tool_calls 调 get_historical_cases；QAGENT_KNOWLEDGE_DIR=knowledge 经 scripts/record_original.py:191-202 seam patch expert.CASES_PATH 指向 .in/knowledge/historical_cases.json。 | — |
| 9 | `error:src/qagent/expert.py#_texts:raise ValueError("研究资料列表无效")` | `cli:ask-knowledge-texts-invalid` | cli:ask-knowledge-texts-invalid（argv=['ask', '看看历史案例']，exit 1；stderr 空；stdout `未完成事项：- get_historical_cases: 研究资料列表无效`；.effects tool event（get_historical_cases）result.error=`研究资料列表无效`）；触发输入：cases[0].alternatives=`x`（非字符串列表；get_historical_cases 后续 view :202 `_texts(row.get("alternatives", []), 3)`）；expert.py:57-59 `_texts` 类型/长度校验；ask flow：scripted model 在 app-fixture.json tool_calls 调 get_historical_cases；QAGENT_KNOWLEDGE_DIR=knowledge 经 scripts/record_original.py:191-202 seam patch expert.CASES_PATH 指向 .in/knowledge/historical_cases.json。 | — |
| 10 | `error:src/qagent/expert.py#_time:raise ValueError(label + "无效")` | `cli:ask-knowledge-time-nonstring` | cli:ask-knowledge-time-nonstring（argv=['ask', '看看历史案例']，exit 1；stderr 空；stdout `未完成事项：- get_historical_cases: 案例决策时间无效`；.effects tool event（get_historical_cases）result.error=`案例决策时间无效`）；触发输入：cases[0].decision_at=20260424（JSON number，非字符串）；expert.py:178 `_time(row.get("decision_at"), "案例决策时间")`；`_time` :32-33 `if not isinstance(value, str) ...: raise ValueError(label + "无效")`（**第一个** label+无效 raise）；ask flow：scripted model 在 app-fixture.json tool_calls 调 get_historical_cases；QAGENT_KNOWLEDGE_DIR=knowledge 经 scripts/record_original.py:191-202 seam patch expert.CASES_PATH 指向 .in/knowledge/historical_cases.json。 | — |
| 11 | `error:src/qagent/expert.py#_time:raise ValueError(label + "无效") from exc` | `cli:ask-knowledge-time-unparseable` | cli:ask-knowledge-time-unparseable（argv=['ask', '看看历史案例']，exit 1；stderr 空；stdout `未完成事项：- get_historical_cases: 案例决策时间无效`；.effects tool event（get_historical_cases）result.error=`案例决策时间无效`）；触发输入：cases[0].decision_at=`not-a-timestamp`（字符串但 datetime.fromisoformat 抛 ValueError）；expert.py:178 → `_time` :34-37 `except ValueError as exc: raise ValueError(label + "无效") from exc`（**第二个** label+无效 raise）；ask flow：scripted model 在 app-fixture.json tool_calls 调 get_historical_cases；QAGENT_KNOWLEDGE_DIR=knowledge 经 scripts/record_original.py:191-202 seam patch expert.CASES_PATH 指向 .in/knowledge/historical_cases.json。 | — |
| 12 | `error:src/qagent/expert.py#_url:raise ValueError("研究资料 URL 无效")` | `cli:ask-knowledge-url-nonstring` | cli:ask-knowledge-url-nonstring（argv=['ask', '看看历史案例']，exit 1；stderr 空；stdout `未完成事项：- get_historical_cases: 研究资料 URL 无效`；.effects tool event（get_historical_cases）result.error=`研究资料 URL 无效`）；触发输入：source_records[0].url=123（非字符串；_sources:97 `_url(row.get("url"))`）；expert.py:63-65 `_url`: `if not isinstance(value, str) or len(value) > 2000: raise ValueError("研究资料 URL 无效")`（**第一个** _url raise；未绑 scheme 分支 `~2`）；ask flow：scripted model 在 app-fixture.json tool_calls 调 get_historical_cases；QAGENT_KNOWLEDGE_DIR=knowledge 经 scripts/record_original.py:191-202 seam patch expert.CASES_PATH 指向 .in/knowledge/historical_cases.json。 | — |
| 13 | `error:src/qagent/expert.py#get_historical_cases:raise ValueError("案例数量无效")` | `cli:ask-knowledge-cases-count-invalid` | cli:ask-knowledge-cases-count-invalid（argv=['ask', '看看历史案例']，exit 1；stderr 空；stdout `未完成事项：- get_historical_cases: 案例数量无效`；.effects tool event（get_historical_cases）result.error=`案例数量无效`）；触发输入：cases=`CASE`（字符串而非 list）；expert.py:165-168 `_sources` 之后 `if not isinstance(rows, list) or ...` 案例数量校验；ask flow：scripted model 在 app-fixture.json tool_calls 调 get_historical_cases；QAGENT_KNOWLEDGE_DIR=knowledge 经 scripts/record_original.py:191-202 seam patch expert.CASES_PATH 指向 .in/knowledge/historical_cases.json。 | — |
| 14 | `error:src/qagent/expert.py#get_historical_cases:raise ValueError("案例记录无效")` | `cli:ask-knowledge-case-record-invalid` | cli:ask-knowledge-case-record-invalid（argv=['ask', '看看历史案例']，exit 1；stderr 空；stdout `未完成事项：- get_historical_cases: 案例记录无效`；.effects tool event（get_historical_cases）result.error=`案例记录无效`）；触发输入：cases=[`CASE-1`]（list 元素为字符串而非对象）；expert.py:172-173 `for row in cases: if not isinstance(row, dict): raise ValueError("案例记录无效")`；ask flow：scripted model 在 app-fixture.json tool_calls 调 get_historical_cases；QAGENT_KNOWLEDGE_DIR=knowledge 经 scripts/record_original.py:191-202 seam patch expert.CASES_PATH 指向 .in/knowledge/historical_cases.json。 | — |

**B. 4 条既有 case 漏绑 error + 1 条 export**

- **15.** `error:src/qagent/materials.py#read_material:raise ValueError("Local file was not explicitly authorized w` ← `cli:ask-file-unauthorized`
  - cli:ask-file-unauthorized（argv=['ask', '看看材料', '--file', 'evidence.md']，exit 1；stderr 空；stdout `未完成事项：- read_material: Local file was not explicitly authorized with --file`；.effects tool event（read_material）result.error=`Local file was not explicitly authorized with --file`）；触发输入：argv=[ask, 看看材料, --file, evidence.md]（仅 evidence.md 授权；.in/secret.md 存在但不在列表）；scripted model tool_call read_material location=`{WORKDIR}/secret.md`（call_id=read-secret-0）；materials.py:174-177 `read_material` 对已存在本地文件校验 `path not in allowed_files` → raise；stdout `未完成事项：- read_material: Local file was not explicitly authorized with --file`；exit 1。
- **16.** `error:src/qagent/materials.py#read_material:raise ValueError("Only authorized TXT, Markdown and PDF file` ← `cli:ask-file-unsupported-type`
  - cli:ask-file-unsupported-type（argv=['ask', '看看材料', '--file', 'data.csv']，exit 1；stderr 空；stdout `未完成事项：- read_material: Only authorized TXT, Markdown and PDF files are supported`；.effects tool event（read_material）result.error=`Only authorized TXT, Markdown and PDF files are supported`）；触发输入：argv=[ask, 看看材料, --file, data.csv]；数据文件 data.csv 已在 --file 列表但后缀 .csv 不在允许集合；scripted model tool_call read_material location=`{WORKDIR}/data.csv`（call_id=read-csv-0）；materials.py:178-180 `if path.suffix.lower() not in (".txt", ".md", ".pdf") or not path.is_file(): raise`；stdout `未完成事项：- read_material: Only authorized TXT, Markdown and PDF files are supported`；exit 1。
- **17.** `error:src/qagent/paper.py#create_session:raise ValueError("initial_cash must be positive and at most ` ← `cli:paper-create-bad-cash`
  - cli:paper-create-bad-cash（argv=['paper', 'create', '--start', '2026-04-20', '--end', '2026-04-24', '--initial-cash', '0']，exit 1；stderr=`错误: initial_cash must be positive and at most 1000000000`；.effects 仅记录 ValueError 类）；触发输入：argv=[paper, create, --start, 2026-04-20, --end, 2026-04-24, --initial-cash, 0]；argparse float 放行 0；cli.py:269 paper.create_session → paper.py:189-190 `cash=_decimal(initial_cash); if not 0 < cash <= 1_000_000_000: raise ValueError("initial_cash must be positive and at most 1000000000")`；stderr=`错误: initial_cash must be positive and at most 1000000000`（effects 仅 ValueError 类），exit 1。
- **18.** `error:src/qagent/agent.py#run_research:raise ValueError("工具不在本轮白名单中")` ← `cli:episode-run-continue-after-partial`、`cli:episode-run-early-outcome`
  - cli:episode-run-continue-after-partial / episode-run-early-outcome（argv=['episode', 'run', 'e2000000000000000000000000000002', '--steps', '2', '--continue-after-partial']，exit 1；stderr 空；stdout 为 partial 结果（errors 汇总）；.effects tool event result.error=`工具不在本轮白名单中`）；触发输入：continue：scripted tool_call `episode_bogus`（call_id=bogus-0）；early-outcome：scripted tool_call `episode_outcome`（call_id=outcome-0，决策阶段不在 available episode tools 集合）；两者 argv=`episode run … --steps …`，exit 1，stderr 空；agent.py:884-889 run_research 解析 tool 后 `if name not in {item["function"]["name"] for item in available_tools}: raise ValueError("工具不在本轮白名单中")`；工具循环捕获写入 .effects tool event result.error；stdout 为 partial 结果（含 errors 汇总），effects 双 case 均有 exact 文案；同一 obligation 绑定两 case refs。
- **19.** `export:src/qagent/materials.py#read_material` ← `cli:ask-file-read-material`
  - export 由 CLI 调用链行使：cli:ask-file-read-material（argv=[ask, 看看材料, --file, evidence.md]，exit 0）；scripted model tool_call read_material location=`{WORKDIR}/evidence.md`（call_id=read-material-0）；stdout `[调用工具] read_material`、`已通过 read_material 读取授权文件 [S1]：合成授权材料，仅用于离线验证。`；.effects 含 read_material tool event；路径 cli.py ask/chat → agent.run_research → agent.py:270-272 `from .materials import read_material; return read_material(**arguments, allowed_files=...)` → materials.read_material（materials.py:158-171）。

### 14.3 第五次全批准模拟（184 cases；207 bindings）

在全新副本 `%TEMP%\oblig-full-sim5\repo`（184 cases，207 bindings）执行 207 bindings → 248 waive（39 组，§1–§4 同 exact ids）→ 6 family attest（ADRs 009–053）：
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（207 bindings，未 waive） | **471** | 6 | **477** | 0 | 0 | error 274 + export 172 + flag 16 + env 9；较 sim4 −19 |
| ① 248 条 waive 后 | **223** | 6 | **229** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **223** | **0** | **223** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `--check --json`：**uncovered 223（error-path 208 + export 14 + env 1）**、families []、waived 248、attested 6、wildcards 0、fallbacks 0、notes []；exit 1，文本 `Standing …: 223 block app lift`。
- 账目：**744 = matched 66 + bound 207 + waived 248 + uncovered 223**；较 sim4（242）**−19**（18 error + 1 export），与新增绑定数一致；env `QAGENT_KNOWLEDGE_DIR` 仍留 1（若用户批准其 out-of-scope waiver，则最终 **222**）。
- 残余 223：error 208 分模块 = episode 62、agent 33、paper 21、data 20、materials 19、store 15、episode_runtime 9、paper_data 7、strategy 6、cli 5、planning 5、memory 3、backtest 2、paper_runner 1；export 14 = agent 5（compress_memory/definition/framework_section/render_action_report/text_schema）+ data 4（get_news/get_research_reports/get_disclosures/screen_etfs）+ memory 2（apply_summary/fallback_summary）+ store 2（Store.get_snapshot/Store.memory_reject）+ episode 1（set_episode_opportunity）；env 1=`env:QAGENT_KNOWLEDGE_DIR`。
- 探针：`command:runs`/`#ask` 已关闭 id waive → 仍 exit 2 `nothing to waive: … has a recorded case`；39 组 waive 全部 exit 0、0 skipped、0 refused；attest 6/6 exit 0。
### 14.4 未绑/残余与风险

- 14 条 expert 全部关闭（expert 残余 0）；未绑项全部为 error 208 / export 14 / env 1。后续第 7/8 批计划见 `OBLIGATIONS-REACHABILITY.md`（materials 本地解析、参数校验、episode 源包/决策、agent validate/stream、data/paper_data fixture、新闻/公告/研报/筛选 seam、export render_action_report/framework_section/memory_reject 等；no-caller 项 `get_snapshot`/`set_episode_opportunity`、overflow 3 条、import 期 2 条建议 waive/决策）。
- 风险：a) 14 个 `ask-knowledge-*` 在 Rust replay 收尾中（lead 称 Python 184/184 已过；应用绑定前确保 Rust replay 也稳定，且 case 文件不被重录改名/改输入）；b) `ask-file-*`/`paper-create-bad-cash`/`episode-run-*` 证据依赖 stdout/effects/stderr 现有录制；c) `QAGENT_KNOWLEDGE_DIR` 为录制 seam，仍建议 waive 而非绑定；d) attest 指纹/ledger 变化需重跑；e) 真实仓库当前 `--check` 684/678、无 active bindings/decisions；本批只改 proposed + 本文件 + `OBLIGATIONS-APPROVAL-SIMULATION.md` + `OBLIGATIONS-REACHABILITY.md` 顶部说明。
## 15. 第七批绑定扩展（2026-12-23；203-case 快照；新增 19 error + 1 export = 20）

**状态**：`rust/obligations-bindings.proposed.toml` 由 207 → **227 条**（+20，proposed，仍未激活）；真实仓库无 active bindings/decisions，未 waive/attest、未改源码/case、未 `--evidence --write`。本批全部使用现有 203 cases（0 新录）：materials 6 + episode 7 + paper 2 + memory/review 3 error + export Store.memory_reject 1，另加 **1 条边界项** `materials.read_material:raise ValueError(result["error"])`（两 URL case refs，见 15.2 边界说明）。

### 15.1 验证（`%TEMP%\oblig-bind-verify7\repo`，203 cases，207→227 bindings）
| 项目 | 旧 207 bindings（副本 baseline） | +第七批 20 后 |
|---|---:|---:|
| uncovered | **471** | **451** |
| family blockers | 6 | 6 |
| block `app lift` | **477** | **457** |
| validation error | 0 | **0** |
| removed | — | **20（恰为新 id 集合）** |
| new uncovered | — | **0** |

- 命令：把 proposed 复制为副本 active `rust/obligations-bindings.toml` 后 `rust-anything obligations "%TEMP%\oblig-bind-verify7\repo" --check --json` → exit 1、无 validation error；`before−after` 差集 = 20 个新 id（19 error + 1 export），`after−before` = 0；227 条全部被接受。若剔除边界项 result["error"] 则为 19 条 → 452/458（详见 15.2）。
- 逐 case 核对未发现其它额外真实触达：`episode-create-reversed-dates` 的 source packet 合法（只命中 ordered dates，未触发 `_source_snapshot`/`_timestamp`）；`paper-create-basic-date` 只命中 paper.py:182 第二条 `Dates must use`（:177 非字符串分支不经 CLI）；`memory-reject-approved` 只走 `_decide_memory`；`memory-add-empty-text` 只走 `_text`；`review-no-plan` 只走 `review_plan`；materials 本地四 case 各一条 `_parse`；URL 两 case 除 `_addresses` 外仅多触达 `read_material:171`（见边界）。

### 15.2 20 条绑定清单（reason/证据见 TOML §15）

**A. materials（7 条 = 6 业务 + 1 worker 边界）**
| obligation | case | 证据/源码 |
|---|---|---|
| `error:src/qagent/materials.py#_parse:raise ValueError("Document contains no readable text")` | `cli:ask-material-empty-md` | cli:ask-material-empty-md（argv=['ask', '看看材料', '--file', 'empty.md']，exit 1；stderr 空；stdout `未完成事项：- read_material: Document contains no readable text`；.effects tool event（read_material）result.error=`Document contains no readable text`）；触发输入：argv=[ask, 看看材料, --file, empty.md]；.in/empty.md 为空/空白内容（授权列表含 empty.md）；scripted model tool_call read_material location=`{WORKDIR}/empty.md`（call_id=read-material-0）；materials.py:145-152 `_parse` 文本分支按 `\n\n` 分段，过滤空白后 items 为空 → `raise ValueError("Document contains no readable text")`（:152） |
| `error:src/qagent/materials.py#_parse:raise ValueError("Extracted document exceeds text limit")` | `cli:ask-material-large-md` | cli:ask-material-large-md（argv=['ask', '看看材料', '--file', 'big.md']，exit 1；stderr 空；stdout `未完成事项：- read_material: Extracted document exceeds text limit`；.effects tool event（read_material）result.error=`Extracted document exceeds text limit`）；触发输入：argv=[ask, 看看材料, --file, big.md]；.in/big.md 内容 > 1,000,000 字符（MAX_TEXT）；scripted tool_call read_material location=`{WORKDIR}/big.md`；materials.py:98-154 `_parse` 文本累加 `sum(len(i["content"])) > MAX_TEXT` → :154；MAX_BYTES 检查通过（<10MB） |
| `error:src/qagent/materials.py#_parse:raise ValueError("Encrypted PDF cannot be read")` | `cli:ask-material-encrypted-pdf` | cli:ask-material-encrypted-pdf（argv=['ask', '看看材料', '--file', 'secret.pdf']，exit 1；stderr 空；stdout `未完成事项：- read_material: Encrypted PDF cannot be read`；.effects tool event（read_material）result.error=`Encrypted PDF cannot be read`）；触发输入：argv=[ask, 看看材料, --file, secret.pdf]；.in/secret.pdf 为 pypdf PdfWriter.encrypt 生成的加密 PDF；scripted tool_call read_material location=`{WORKDIR}/secret.pdf`；materials.py:116-120 `_parse` PDF 分支 `PdfReader(...)`；`reader.is_encrypted` → `raise ValueError("Encrypted PDF cannot be read")`（:120） |
| `error:src/qagent/materials.py#_parse:raise ValueError("PDF has no extractable text; scanned PDFs ` | `cli:ask-material-scanned-pdf` | cli:ask-material-scanned-pdf（argv=['ask', '看看材料', '--file', 'blank.pdf']，exit 1；stderr 空；stdout `未完成事项：- read_material: PDF has no extractable text; scanned PDFs require OCR, which is not supported`；.effects tool event（read_material）result.error=`PDF has no extractable text; scanned PDFs require OCR, which is not supported`）；触发输入：argv=[ask, 看看材料, --file, blank.pdf]；.in/blank.pdf 为空白页 PDF（无可提取文字）；scripted tool_call read_material location=`{WORKDIR}/blank.pdf`；materials.py:116-131 `_parse` PDF 分支逐页 `extract_text()`，全部页空白 → items 为空 → :131 全文（无 OCR） |
| `error:src/qagent/materials.py#_addresses:raise ValueError("Private, reserved, loopback, or mixed-publ` | `cli:ask-material-private-url` | cli:ask-material-private-url（argv=['ask', '看看材料']，exit 1；stderr 空；stdout `未完成事项：- read_material: Private, reserved, loopback, or mixed-public DNS addresses are blocked`；.effects tool event（read_material）result.error=`Private, reserved, loopback, or mixed-public DNS addresses are blocked`）；触发输入：argv=[ask, 看看材料]（无 --file）；scripted tool_call read_material location=`http://127.0.0.1:9/x`（call_id=read-material-0）；远端 URL 走 `python -m qagent.materials <URL>` worker（scripts/record_original.py:191-220 的 materials worker seam 用 .venv Python+PYTHONPATH）；worker `_fetch`→`_addresses` 校验 loopback/私有地址，materials.py:26-29 `raise ValueError("Private, reserved, loopback, or mixed-public DNS addresses are blocked")`（:29）；worker 序列化 `{"error":...}` 返回父进程（见 results 条）。 |
| `error:src/qagent/materials.py#_addresses:raise ValueError("Only public HTTP(S) URLs without credentia` | `cli:ask-material-credentials-url` | cli:ask-material-credentials-url（argv=['ask', '看看材料']，exit 1；stderr 空；stdout `未完成事项：- read_material: Only public HTTP(S) URLs without credentials are allowed`；.effects tool event（read_material）result.error=`Only public HTTP(S) URLs without credentials are allowed`）；触发输入：argv=[ask, 看看材料]；scripted tool_call read_material location=`http://user:pass@example.test/x`；同上 worker 路径；`_addresses` 检测内嵌凭据 → materials.py:24 `raise ValueError("Only public HTTP(S) URLs without credentials are allowed")`（:24）；worker 序列化 error 返回父进程。 |
| `error:src/qagent/materials.py#read_material:raise ValueError(result["error"])` | `cli:ask-material-private-url`、`cli:ask-material-credentials-url` | cli:ask-material-private-url / cli:ask-material-credentials-url（argv=[ask, 看看材料]，exit 1，stderr 空；stdout `未完成事项：- read_material: <文案>`；.effects read_material tool event result.error=<同文案>）；两条 URL case 的 worker 均返回 `{"error": "<_addresses 文案>"}`，父进程 `result=json.loads(proc.stdout)` 后 `if "error" in result: raise ValueError(result["error"])` 确实执行；materials.py:158-171 远端分支 `proc=subprocess.run([sys.executable, "-m", "qagent.materials", location], ...)`（scripts/record_original.py:191-220 materials worker seam 用 .venv Python+PYTHONPATH）→ :171。**边界口径**：这是 Python 子进程 worker 包装层（Rust 进程内实现无该层，只复现最终错误文案）；按“源码 raise 被执行”口径并入；若审阅只认业务语义 raise，可剔除本 1 条（两 case refs），其余 19 条不受影响。 |

- **边界项说明**：`materials.read_material:raise ValueError(result["error"])`（materials.py:164-171）在 Python 原版中：远端 URL 走 `subprocess.run([sys.executable, '-m', 'qagent.materials', location])`（record_original.py:191-220 的 materials worker seam：`.venv` python + `PYTHONPATH=ROOT/src`），worker `_fetch`→`_addresses` 抛错并以 `{"error": ...}` 退出 0，父进程检测 `"error" in result` 后于 :171 `raise ValueError(result["error"])`；两条 URL case 确实执行该 raise，故按“源码 raise 被执行”口径**并入 1 条、两 case refs**。**Rust 进程内实现无此子进程包装层**（只复现最终错误文案）；若审阅只认业务语义 raise，可剔除本 1 条（其余 19 条不受影响，验证将变 452/458、sim6 变 204）。

**B. episode 7 条**
| obligation | case | 证据/源码 |
|---|---|---|
| `error:src/qagent/episode.py#_source_snapshot:raise ValueError("Invalid evidence source")` | `cli:episode-create-source-not-object` | cli:episode-create-source-not-object（argv=['episode', 'create', '--start', '2026-04-13', '--end', '2026-04-17', '--source', 'akshare', '--symbols', '510300', '--event', '合成事件线索', '--hypothesis', '合成待验证假设', '--source-packet', 'episode-source-packet.json']，exit 1；stderr=`错误: Invalid evidence source`；.effects 仅 ValueError 类）；触发输入：argv=[episode create --start 2026-04-13 --end 2026-04-17 --source akshare --symbols 510300 --event … --hypothesis … --source-packet episode-source-packet.json]；.in/episode-source-packet.json = `{"sources": ["x"]}`（sources 元素非对象）；cli.py:242 create_episode 读取 --source-packet；episode.py:136-151 `_source_snapshot` 校验每个 source 必须为 dict → :151 `raise ValueError("Invalid evidence source")` |
| `error:src/qagent/episode.py#_source_snapshot:raise ValueError("Evidence needs unique IDs and titles")` | `cli:episode-create-source-duplicate-id` | cli:episode-create-source-duplicate-id（argv=['episode', 'create', '--start', '2026-04-13', '--end', '2026-04-17', '--source', 'akshare', '--symbols', '510300', '--event', '合成事件线索', '--hypothesis', '合成待验证假设', '--source-packet', 'episode-source-packet.json']，exit 1；stderr=`错误: Evidence needs unique IDs and titles`；.effects 仅 ValueError 类）；触发输入：source-packet 两个 source 同为 id=`policy`、title=`来源A/B`（id 重复）；episode.py:152-156 `_source_snapshot` 对 id/title 去重；重复 → :156 `raise ValueError("Evidence needs unique IDs and titles")` |
| `error:src/qagent/episode.py#_timestamp:raise ValueError("Evidence requires an available_at timestam` | `cli:episode-create-source-time-missing` | cli:episode-create-source-time-missing（argv=['episode', 'create', '--start', '2026-04-13', '--end', '2026-04-17', '--source', 'akshare', '--symbols', '510300', '--event', '合成事件线索', '--hypothesis', '合成待验证假设', '--source-packet', 'episode-source-packet.json']，exit 1；stderr=`错误: Evidence requires an available_at timestamp`；.effects 仅 ValueError 类）；触发输入：source-packet source 为 `{id:policy,title:来源A,content:a}`（无 `available_at`）；episode.py:122-124 `_timestamp(value)`：`if not isinstance(value, str) or not value: raise ValueError("Evidence requires an available_at timestamp")`（:124）；由 `_source_snapshot` 校验 source.available_at 调用 |
| `error:src/qagent/episode.py#_timestamp:raise ValueError("Evidence requires an ISO date or timezone-` | `cli:episode-create-source-time-bad` | cli:episode-create-source-time-bad（argv=['episode', 'create', '--start', '2026-04-13', '--end', '2026-04-17', '--source', 'akshare', '--symbols', '510300', '--event', '合成事件线索', '--hypothesis', '合成待验证假设', '--source-packet', 'episode-source-packet.json']，exit 1；stderr=`错误: Evidence requires an ISO date or timezone-aware timestamp`；.effects 仅 ValueError 类）；触发输入：source-packet `available_at="not-a-date"`；episode.py:125-133 `_timestamp` 解析失败 → :133 `raise ValueError("Evidence requires an ISO date or timezone-aware timestamp") from None` |
| `error:src/qagent/episode.py#_source_snapshot:raise ValueError("Invalid evidence facts")` | `cli:episode-create-source-bad-facts` | cli:episode-create-source-bad-facts（argv=['episode', 'create', '--start', '2026-04-13', '--end', '2026-04-17', '--source', 'akshare', '--symbols', '510300', '--event', '合成事件线索', '--hypothesis', '合成待验证假设', '--source-packet', 'episode-source-packet.json']，exit 1；stderr=`错误: Invalid evidence facts`；.effects 仅 ValueError 类）；触发输入：source-packet source `facts="bad"`（非对象/非列表结构）；episode.py:157-162 `_source_snapshot` 校验 facts → :162 `raise ValueError("Invalid evidence facts")` |
| `error:src/qagent/episode.py#_source_snapshot:raise ValueError("Evidence content exceeds limit")` | `cli:episode-create-source-long-content` | cli:episode-create-source-long-content（argv=['episode', 'create', '--start', '2026-04-13', '--end', '2026-04-17', '--source', 'akshare', '--symbols', '510300', '--event', '合成事件线索', '--hypothesis', '合成待验证假设', '--source-packet', 'episode-source-packet.json']，exit 1；stderr=`错误: Evidence content exceeds limit`；.effects 仅 ValueError 类）；触发输入：source-packet source.content 为约 50,000 字符（> 单条 content 上限）；episode.py:163-165 `_source_snapshot` 校验 content 长度 → :165 `raise ValueError("Evidence content exceeds limit")` |
| `error:src/qagent/episode.py#create_episode:raise ValueError("Require ordered completed historical dates` | `cli:episode-create-reversed-dates` | cli:episode-create-reversed-dates（argv=['episode', 'create', '--start', '2026-04-17', '--end', '2026-04-13', '--source', 'akshare', '--symbols', '510300', '--event', '合成事件线索', '--hypothesis', '合成待验证假设', '--source-packet', 'episode-source-packet.json']，exit 1；stderr=`错误: Require ordered completed historical dates, at most six years; today is excluded`；.effects 仅 ValueError 类）；触发输入：argv=[episode create --start 2026-04-17 --end 2026-04-13 --source akshare --symbols 510300 --event … --hypothesis … --source-packet episode-source-packet.json]（start>end；source packet 本身合法）；episode.py:197-214 create_episode 解析 start/end 后 `if first > last ...: raise ValueError("Require ordered completed historical dates, at most six years; today is excluded")`（:214）；cli.py:242；source packet 合法，未触发 `_source_snapshot`/`_timestamp`（仅命中本条）。 |

**C. paper 2 条**
| obligation | case | 证据/源码 |
|---|---|---|
| `error:src/qagent/paper.py#create_session:raise ValueError("Dates must use YYYY-MM-DD")~2` | `cli:paper-create-basic-date` | cli:paper-create-basic-date（argv=['paper', 'create', '--start', '20261020', '--end', '20261024']，exit 1；stderr=`错误: Dates must use YYYY-MM-DD`；.effects 仅 ValueError 类）；触发输入：argv=[paper create --start 20261020 --end 20261024]（ISO basic 格式 8 位数字，`date.fromisoformat` 可解析，但 `isoformat()` 得 `2026-10-20` ≠ 输入）；paper.py:165-182 create_session：:177 为“非字符串”分支，:182 为 `if first.isoformat() != start or requested_last.isoformat() != end: raise ValueError("Dates must use YYYY-MM-DD")`（**第二个** 同文案 raise，后缀 `~2`）；cli.py:269；未绑 :177 非字符串分支（CLI argv 恒字符串）。 |
| `error:src/qagent/paper_runner.py#run_session:raise ValueError("steps must be an integer in 1..150")` | `cli:paper-run-steps-zero` | cli:paper-run-steps-zero（argv=['paper', 'run', '0a000000000000000000000000000001', '--steps', '0']，exit 1；stderr=`错误: steps must be an integer in 1..150`；.effects 仅 ValueError 类）；触发输入：argv=[paper run, 0a000000000000000000000000000001, --steps, 0]；argparse int 接受 0；cli.py:291-293 paper run 分支 `run_session(store, args.id, steps=args.steps)`；paper_runner.py:7-9 `if type(steps) is not int or not 1 <= steps <= 150: raise ValueError("steps must be an integer in 1..150")` |

**D. memory / review 3 条 error + 1 条 export**
| obligation | case | 证据/源码 |
|---|---|---|
| `error:src/qagent/store.py#Store._decide_memory:raise ValueError("仅待确认记忆可以批准或拒绝")` | `cli:memory-reject-approved` | cli:memory-reject-approved（argv=['memory', 'reject', 'mem-02']，exit 1；stderr=`错误: 仅待确认记忆可以批准或拒绝`；.effects 仅 ValueError 类）；触发输入：argv=[memory, reject, mem-02]；seed mem-02 为已批准（approved）记忆；memory reject 目标 status=rejected；cli.py:421-422 `getattr(store, "memory_reject")(args.id)`；store.py:126-141 `_decide_memory` 读到 status=approved，`if memory["status"] != "pending": raise ValueError("仅待确认记忆可以批准或拒绝")`（:133） |
| `error:src/qagent/store.py#_text:raise ValueError("文本须为 1–12000 字符")` | `cli:memory-add-empty-text` | cli:memory-add-empty-text（argv=['memory', 'add', '']，exit 1；stderr=`错误: 文本须为 1–12000 字符`；.effects 仅 ValueError 类）；触发输入：argv=[memory, add, ""]（空字符串；CLI memory add 位置参数允许空串）；cli.py:411 `store.memory_add(clean(args.text), category=args.category)` → store.py:94 `_text(text)`；store.py:21-24 `if not isinstance(value,str) or not value.strip() or len(value)>12000: raise ValueError("文本须为 1–12000 字符")` |
| `error:src/qagent/planning.py#review_plan:raise ValueError("该运行没有已留档的行动方案")` | `cli:review-no-plan-fixture` | cli:review-no-plan-fixture（argv=['review', 'arch-no-plans']，exit 1；stderr=`错误: 该运行没有已留档的行动方案`；.effects 仅 ValueError 类）；触发输入：argv=[review, arch-no-plans]；fixture seed 的 run `arch-no-plans` 无 action_plans；exit 1；cli.py:174 `reviewed = review_plan(store, args.id)`（review 分支）；planning.py:269-277 `review_plan` 从 run 取 action_plans 为空 → `raise ValueError("该运行没有已留档的行动方案")`（:277） |
| `export:src/qagent/store.py#Store.memory_reject` | `cli:memory-reject-pending` | export 由 CLI 调用链行使：cli:memory-reject-pending（argv=[memory, reject, mem-p1]，exit 0）；stdout=`{"status": "rejected", ...}`；.effects DB dump 的 memories 行显示 `["mem-p1", "待确认：把回撤阈值调到 8%", "agent", "decision", "rejected", …]`（由 pending 变 rejected，updated_at 变更）；路径 cli.py:421-422 `getattr(store, "memory_reject")(args.id)` → store.py:141 `memory_reject` → :126-134 `_decide_memory` → 返回 rejected 行。 |

- 备注：`memory approve mem-02` 对已批准记忆是幂等成功（`if memory["status"] == status: return memory`），故未录该名；实际录的是 `memory-reject-approved`（对 approved 求 rejected → 仅待确认错误）、`memory-reject-pending`（pending→rejected 成功 + export）、`memory-add-empty-text`。

### 15.3 第六次全批准模拟（203 cases；227 bindings）

在全新副本 `%TEMP%\oblig-full-sim6\repo`（203 cases，227 bindings）执行 227 bindings → 248 waive（39 组，§1–§4 exact ids）→ 6 family attest（ADRs 009–053）：
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（227 bindings，未 waive） | **451** | 6 | **457** | 0 | 0 | error 255 + export 171 + flag 16 + env 9；较 sim5 −20 |
| ① 248 条 waive 后 | **203** | 6 | **209** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **203** | **0** | **203** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `--check --json`：**uncovered 203（error-path 189 + export 13 + env 1）**、families []、waived 248、attested 6、wildcards 0、fallbacks 0、notes []；exit 1，文本 `Standing …: 203 block app lift`。
- 账目：**744 = matched 66 + bound 227 + waived 248 + uncovered 203**；较 sim5（223）**−20**（19 error + 1 export）；若批准 `env:QAGENT_KNOWLEDGE_DIR` out-of-scope waiver，则最终 **202**。
- 残余 203：error 189 分模块 = episode 55、agent 33、data 20、paper 20、store 13、materials 12、episode_runtime 9、paper_data 7、strategy 6、cli 5、planning 4、memory 3、backtest 2（expert 0；episode 62→55 为 7 条 source/date；paper 21→20；materials 19→12；store 15→13；planning 5→4；agent 33 不变；memory 3 不变（`_snapshot`/apply_summary×2）；backtest 2 等）；export 13 = agent 5（compress_memory/definition/framework_section/render_action_report/text_schema）+ data 4（get_news/get_research_reports/get_disclosures/screen_etfs）+ memory 2（apply_summary/fallback_summary）+ episode 1（set_episode_opportunity）+ store 1（Store.get_snapshot）；env 1=`env:QAGENT_KNOWLEDGE_DIR`。
- 探针：`command:runs`/`#ask` 已关闭 id waive → 仍 exit 2 `nothing to waive: … has a recorded case`；39 组 waive 全 exit 0、0 skipped、0 refused；attest 6/6 exit 0。
### 15.4 未绑/残余与风险

- 第七批关闭 materials 本地 4 + URL `_addresses` 2（+ 边界 result-error 1）、episode source/日期 7、paper 2、memory/review 3 error、export Store.memory_reject；**expert 仍 0 残余**；bound 227。
- 剩余可达项（第 8 批计划，见 `OBLIGATIONS-REACHABILITY.md` §4）：materials 剩余 12（远端 `_fetch` HTTP/redirect/compressed/HTML/10MB 等需 materials urlopen seam，以及 worker-failed/Invalid location 等边界；`read_material` 导出已绑）；episode 55（`_validate_decision` 多分支、`_opportunity`、create/review/decide 等）；agent 33（validate 7、streamed 4、dispatch/run 等）；data 20 / paper_data 7（calendar/history/quotes fixture + 新闻/公告/研报/筛选新 fake_call seam）；paper 20（日历/范围/`_decimal`/seed 类）；store 13（get_snapshot/finish_run/record_experiment/pairing 等内部/out-of-scope）；export 13（read_action_report/framework_section 可新 case；news×4 需 seam；overflow 3；definition/text_schema import 期；get_snapshot/set_episode_opportunity 无调用者 waive）。
- 风险：a) materials worker seam 依赖 `.venv` python + `PYTHONPATH=ROOT/src`，`result["error"]` 为 Python 子进程包装层（Rust 无该层；已按边界标注，可按审阅口径剔除）；b) 本地 PDF/1M 字符夹具体积与 Rust replay 行为需稳定（lead 称 203/203、fallback 0 已过）；c) `QAGENT_KNOWLEDGE_DIR` 仍建议 waive，批准后 203→202；d) 14+7 等新 case 若重录改名/改输入，绑定/行号需复核；e) attest 指纹随 ledger 变化须最后执行；真实仓库无 active bindings/decisions，`--check` 684/678。
## 16. 第八批绑定扩展（2026-12-23；220-case 快照；新增 11 error + 2 export = 13，另强化 2 条既有 binding）

**状态**：`rust/obligations-bindings.proposed.toml` 由 227 → **240 条**（+13，proposed，仍未激活）；真实仓库无 active bindings/decisions，未 waive/attest、未改源码/case、未在真实仓库 `--evidence --write`。本批 17 个新 case 全部核对，使用 220-case 副本证据（`verify8` 内 `--evidence --write` 得 cli_cases=220/entries 744）；**13 条新 id**，另 2 条既有绑定增加新 case refs（不新增 id），2 条 trajectory 已 matched 不绑，1 条 export 边界不绑。

### 16.1 17 个新 case 的逐条归属
| # | 新 case | 实际触发/输出 | 对应 obligation/export | 处理 |
|---:|---|---|---|---|
| 1 | `ask-tool-array-length` | `run_backtest: arguments.symbols: array length out of range`（symbols 1 个；stdout 未完成事项 + effects） | `agent.validate` array length out of range（agent.py:185） | **新增** |
| 2 | `ask-tool-duplicate-items` | `run_backtest: arguments.symbols: duplicate items`（510300 重复） | `agent.validate` duplicate items（agent.py:188-189） | **新增** |
| 3 | `ask-tool-bad-date` | `run_backtest: arguments.start: expected YYYY-MM-DD`（start=2026/01/01） | `agent.validate` expected YYYY-MM-DD（agent.py:197-198） | **新增** |
| 4 | `ask-tool-bad-kind` | `get_quotes: arguments.symbols: expected array`（symbols="510300" 非数组） | `agent.validate` expected {kind}（agent.py:174-175） | **新增** |
| 5 | `ask-tool-invalid-choice` | `get_disclosures: arguments.kind: invalid choice`（kind=bogus；先于 start>end/dispatch） | `agent.validate` invalid choice（agent.py:177） | **新增** |
| 6 | `ask-tool-invalid-symbol` | `get_quotes: arguments.symbols: invalid symbol`（51030 非六位） | `agent.validate` invalid symbol（agent.py:194-195） | **新增** |
| 7 | `ask-tool-number-range` | `screen_etfs: arguments.limit: number out of range`（limit=99） | `agent.validate` number out of range（agent.py:199-201） | **已绑**（batch3 `episode-run-bad-decision-shape`）→ **强化**：cases 加本 case |
| 8 | `ask-tool-text-length` | `propose_memory: arguments.text: text length out of range`（text=""） | `agent.validate` text length out of range（agent.py:191） | **新增** |
| 9 | `ask-missing-model` | 三 env 显式空；stdout `## 未知项` → `- 缺少模型配置: LLM_API_KEY`；无 stderr/effects | `agent.client_from_env` 缺少模型配置（agent.py:86-91；missing 只含 api_key） | **新增** |
| 10 | `ask-bad-port` | env `LLM_BASE_URL=https://example.test:99999/v1`；stdout `## 未知项` → `- LLM_BASE_URL 端口无效` | `client_from_env` 端口无效（agent.py:100-102，`url.port` 抛 ValueError） | **新增** |
| 11 | `ask-bad-base-url` | env `LLM_BASE_URL=http://example.test/v1`；stdout `## 未知项` → `- LLM_BASE_URL 须为无内嵌凭据的 HTTPS 或字面回环 IP HTTP 地址` | `client_from_env` LLM_BASE_URL 须为…（agent.py:95-98） | **已绑**（`doctor-online-bad-url`）→ **强化**：cases 加本 case |
| 12 | `ask-get-disclosures-range` | tool_call get_disclosures start=2026-04-20 > end=2026-04-10；stdout `未完成事项：- get_disclosures: start must not exceed end`；effects 同文案 | error：`data.get_disclosures start must not exceed end`（data.py:354-359） | **新增 error**；**export `data.get_disclosures` 不绑**（见 16.3） |
| 13 | `ask-action-report` | 无 tool_calls；问题“今天看什么”命中 momentum_selection→action_mode；exit1/partial；stdout 含 `本轮未形成行动方案，请查看未完成事项。` 与 `未完成事项：- 未取得程序计算的方案，模型自行给出的行动未发布。` | export `agent.render_action_report`（agent.py:534-545；:977/:984 调用，:539/:540 内生成/追加） | **新增 export**（函数完整执行并返回；exit1 来自 failures，不是该函数抛错） |
| 14 | `ask-framework-section` | tool_call `get_opportunity_framework {"section":"需求"}`；exit0；stdout `[调用工具] get_opportunity_framework`、`已读取方法库需求章节。` | export `agent.framework_section`（agent.py:46/254；dispatch 返回章节内容） | **新增 export** |
| 15 | `episode-run-duplicate-alternative` | effects `alternatives: invalid or duplicate action`（trajectory.py:126） | `trajectory.validate_decision` 该 obligation | 已 **matched**（unit 证据）→ **不绑** |
| 16 | `episode-run-sell-nonzero-weight` | effects `target_weight: sell requires a complete exit at zero`（trajectory.py:101） | `trajectory.validate_decision` 该 obligation | 已 **matched** → **不绑** |
| 17 | `episode-run-wait-with-zero-weight` | effects `hold/wait must use target_weight=null`（wait + target_weight=0.0） | `episode._validate_decision hold/wait must use target_weight=null`（episode.py:483） | **新增** |

**合计**：13 条新 id = 11 error（7 validate + 2 client_from_env + 1 data.get_disclosures + 1 episode hold/wait）+ 2 export（render_action_report、framework_section）；2 条强化既有绑定（number out of range、LLM_BASE_URL 须为…）；2 条已 matched；1 条 export 边界不绑。17 个 case 全部有明确归属，未发现额外真实触达（`ask-tool-invalid-choice` 在 validate 即抛，未到 data.get_disclosures start>end；`ask-missing-model` 在 client_from_env 即抛，未到 run_research 缺少 LLM_MODEL；其余各单条）。

### 16.2 新增 13 条与强化 2 条（逐条 reason/源码见 TOML §16）

- **1.** `error:src/qagent/agent.py#validate:raise ValueError(f"{path}: array length out of range")` ← `cli:ask-tool-array-length`
  - cli:ask-tool-array-length（argv=['ask', '测试工具参数']，exit 1，stderr 空；stdout `未完成事项` bullet 含 `<tool>: arguments.symbols: array length out of range`；.effects tool event result.error=`arguments.symbols: array length out of range`）；触发输入：tool_call run_backtest arguments `{"symbols":["510300"],"start":"2026-07-01","end":"2026-09-30"}`（symbols 长度 1 < SYMBOLS.minItems=2）；agent.py:170-187 `validate`：array 分支 `if not schema.get('minItems',0) <= len(value) <= schema.get('maxItems',50): raise ValueError(f"{path}: array length out of range")`（:185）；agent.py:901/889 工具调用前 validate；path=arguments.symbols
- **2.** `error:src/qagent/agent.py#validate:raise ValueError(f"{path}: duplicate items")` ← `cli:ask-tool-duplicate-items`
  - cli:ask-tool-duplicate-items（argv=['ask', '测试工具参数']，exit 1，stderr 空；stdout `未完成事项` bullet 含 `<tool>: arguments.symbols: duplicate items`；.effects tool event result.error=`arguments.symbols: duplicate items`）；触发输入：tool_call run_backtest arguments symbols=`["510300","510300"]`（长度合法但重复；SYMBOLS uniqueItems）；agent.py:187-189 array 分支 `if schema.get('uniqueItems') and len(set(value)) != len(value): raise ValueError(f"{path}: duplicate items")`（:188-189）
- **3.** `error:src/qagent/agent.py#validate:raise ValueError(f"{path}: expected YYYY-MM-DD")` ← `cli:ask-tool-bad-date`
  - cli:ask-tool-bad-date（argv=['ask', '测试工具参数']，exit 1，stderr 空；stdout `未完成事项` bullet 含 `<tool>: arguments.start: expected YYYY-MM-DD`；.effects tool event result.error=`arguments.start: expected YYYY-MM-DD`）；触发输入：tool_call run_backtest arguments start=`2026/01/01`（不合 YYYY-MM-DD 正则；DATE schema format=date）；agent.py:196-198 string 分支 `if schema.get('format')=='date': if not re.fullmatch(...): raise ValueError(f"{path}: expected YYYY-MM-DD")`（:197-198）；path=arguments.start
- **4.** `error:src/qagent/agent.py#validate:raise ValueError(f"{path}: expected {kind}")` ← `cli:ask-tool-bad-kind`
  - cli:ask-tool-bad-kind（argv=['ask', '测试工具参数']，exit 1，stderr 空；stdout `未完成事项` bullet 含 `<tool>: arguments.symbols: expected array`；.effects tool event result.error=`arguments.symbols: expected array`）；触发输入：tool_call get_quotes arguments `{"symbols":"510300"}`（symbols 期望 array，传字符串）；agent.py:172-175 `kind=schema['type']`；`valid=...` 判定失败 → `raise ValueError(f"{path}: expected {kind}")`（:174-175）；kind=array、path=arguments.symbols
- **5.** `error:src/qagent/agent.py#validate:raise ValueError(f"{path}: invalid choice")` ← `cli:ask-tool-invalid-choice`
  - cli:ask-tool-invalid-choice（argv=['ask', '测试工具参数']，exit 1，stderr 空；stdout `未完成事项` bullet 含 `<tool>: arguments.kind: invalid choice`；.effects tool event result.error=`arguments.kind: invalid choice`）；触发输入：tool_call get_disclosures arguments `{"symbol":"510300","kind":"bogus","start":"2026-04-20","end":"2026-04-10"}`（kind 不在 schema.enum；先于 start>end 与 dispatch 校验）；agent.py:176-177 `if 'enum' in schema and value not in schema['enum']: raise ValueError(f"{path}: invalid choice")`（:177）；path=arguments.kind；未触发 data.get_disclosures start>end（validate 先抛）
- **6.** `error:src/qagent/agent.py#validate:raise ValueError(f"{path}: invalid symbol")` ← `cli:ask-tool-invalid-symbol`
  - cli:ask-tool-invalid-symbol（argv=['ask', '测试工具参数']，exit 1，stderr 空；stdout `未完成事项` bullet 含 `<tool>: arguments.symbols: invalid symbol`；.effects tool event result.error=`arguments.symbols: invalid symbol`）；触发输入：tool_call get_quotes arguments symbols=`["51030","513100"]`（`51030` 不匹配 SYMBOL.pattern 六位数字）；agent.py:192-195 string 分支 `if 'pattern' in schema and not re.fullmatch(...): raise ValueError(f"{path}: invalid symbol")`（:194-195）；item 校验 path=arguments.symbols
- **7.** `error:src/qagent/agent.py#validate:raise ValueError(f"{path}: text length out of range")` ← `cli:ask-tool-text-length`
  - cli:ask-tool-text-length（argv=['ask', '测试工具参数']，exit 1，stderr 空；stdout `未完成事项` bullet 含 `<tool>: arguments.text: text length out of range`；.effects tool event result.error=`arguments.text: text length out of range`）；触发输入：tool_call propose_memory arguments `{"text":""}`（空串 < text_schema minLength=1）；agent.py:190-192 string 分支 `if not schema.get('minLength',0) <= len(value) <= schema.get('maxLength',2000): raise ValueError(f"{path}: text length out of range")`（:191）；path=arguments.text
- **8.** `error:src/qagent/agent.py#client_from_env:raise ValueError("缺少模型配置: " + ", ".join(labels[key] for key ` ← `cli:ask-missing-model`
  - cli:ask-missing-model（argv=['ask', '你好']，exit 1，stderr 空；stdout `## 未知项` 下 bullet `- 缺少模型配置: LLM_API_KEY`；.effects 空（未进入模型/工具循环））；触发输入：env 显式 `LLM_API_KEY=""`、`LLM_BASE_URL=""`、`LLM_MODEL=""`（均空）；fixture model_responses=[] 不提供 fake client，run_research 调 `client_from_env()`（agent.py:744-746）；agent.py:86-91 `client_from_env`：`missing=[key for key in ('base_url','model','api_key') if not config.get(key)]`；`if missing: labels=...; raise ValueError("缺少模型配置: " + ", ".join(labels[key] for key in missing))`（:89-91）；本 case 只缺 api_key → 文案 `缺少模型配置: LLM_API_KEY`
- **9.** `error:src/qagent/agent.py#client_from_env:raise ValueError("LLM_BASE_URL 端口无效") from exc` ← `cli:ask-bad-port`
  - cli:ask-bad-port（argv=['ask', '你好']，exit 1，stderr 空；stdout `## 未知项` 下 bullet `- LLM_BASE_URL 端口无效`；.effects 空（未进入模型/工具循环））；触发输入：env `LLM_BASE_URL="https://example.test:99999/v1"`（scheme/host 合法，但 urlsplit().port 越界抛 ValueError）；agent.py:95-102：先通过 scheme/credentials 校验，随后 `try: url.port except ValueError as exc: raise ValueError("LLM_BASE_URL 端口无效") from exc`（:100-102）
- **10.** `error:src/qagent/data.py#get_disclosures:raise ValueError("start must not exceed end")` ← `cli:ask-get-disclosures-range`
  - cli:ask-get-disclosures-range（argv=['ask', '测试工具参数']，exit 1，stderr 空；stdout `未完成事项` bullet 含 `<tool>: start must not exceed end`；.effects tool event result.error=`start must not exceed end`）；触发输入：tool_call get_disclosures arguments `{"symbol":"510300","kind":"company","start":"2026-04-20","end":"2026-04-10"}`（start>end，通过 schema 类型/日期/枚举校验后进入 dispatch）；agent.py:901/887 dispatch → data.get_disclosures（data.py:354-359）；`if start > end: raise ValueError("start must not exceed end")`（:358-359）；早于 `_call` 数据取数；**export `data.get_disclosures` 不绑**：该 case 只执行到校验即 raise（未走 `_call`/返回完整 disclosure 数据），且 record_original `fake_call` 尚无公告 API 分支；见 §16.4 边界说明。
- **11.** `error:src/qagent/episode.py#_validate_decision:raise ValueError("hold/wait must use target_weight=null")` ← `cli:episode-run-wait-with-zero-weight`
  - cli:episode-run-wait-with-zero-weight（argv=['episode', 'run', 'e2000000000000000000000000000002', '--steps', '1']，exit 1，stderr 空；stdout 为 partial 结果；.effects tool event result.error=`hold/wait must use target_weight=null`）；触发输入：tool_call episode_decide 的 decision：`action="wait", target_weight=0.0`（wait 必须 null）；fixture 先 observe/search/analyze；episode_runtime.py dispatch episode_decide → episode._validate_decision（episode.py:443）；`raise ValueError("hold/wait must use target_weight=null")`（:483）；agent 工具循环捕获 → .effects tool event result.error
- **12.** `export:src/qagent/agent.py#render_action_report` ← `cli:ask-action-report`
  - export 由 CLI 调用链行使：cli:ask-action-report（argv=[ask, 今天看什么]，exit 1=partial；无 tool_calls）；route_intent 命中 momentum_selection（agent.py:977 action_mode=True）→ agent.py:984 `report = render_action_report(answer, action_plans, [], ...)`；函数在 agent.py:534-545 完整执行并返回报告：因无程序方案，:539 生成 `本轮未形成行动方案，请查看未完成事项。`，:540 追加 failures `未取得程序计算的方案，模型自行给出的行动未发布。`；stdout 两者均出现（report 被写入）。**exit1 来自 run_research partial/failures，不是 render_action_report 抛错**；函数调用/返回路径真实行使（对比 §16.4 的 get_disclosures 仅 raise）。
- **13.** `export:src/qagent/agent.py#framework_section` ← `cli:ask-framework-section`
  - export 由 CLI 调用链行使：cli:ask-framework-section（argv=[ask, 测试工具参数]，exit 0）；scripted model tool_call `get_opportunity_framework {"section":"需求"}`（call_id=call-0）；agent.py:254 dispatch `get_opportunity_framework` 分支 `return framework_section(**arguments)`；agent.py:46 `def framework_section` 读取 FRAMEWORK_PATH 对应章节并返回；stdout `[调用工具] get_opportunity_framework`、`已读取方法库需求章节。`、运行 completed。

- 强化 1：`error:src/qagent/agent.py#validate:raise ValueError(f"{path}: number out of range")` cases += `cli:ask-tool-number-range`（screen_etfs limit=99 → `arguments.limit: number out of range`；agent.py:199-201；同一模板，path 变化）。
- 强化 2：`error:src/qagent/agent.py#client_from_env:raise ValueError("LLM_BASE_URL 须为无内嵌凭据的 HTTPS 或字面回环 IP HTTP …` cases += `cli:ask-bad-base-url`（http://example.test/v1 → stdout `## 未知项` bullet；agent.py:95-98）。

### 16.3 边界判断（disclosures export / action report / trajectory 两条）

- **export `data.get_disclosures`：不绑（建议）**。`ask-get-disclosures-range` 只调用到 `data.get_disclosures` 的入口校验（data.py:359 `start must not exceed end` 即 raise），未走到 `_call`/返回 disclosure 数据；导出义务应有成功/完整调用路径证明，且 record_original 的 `fake_call` 目前只实现 calendar/history 两个 API（公告 API 会 `Unknown data API`）。建议第 9 批在 `fake_call` 增加公告分支 + 成功 case 后再绑。若审阅接受“仅调用到校验即行使 export”的宽口径，可加 1 条（两 case refs？本 case 单 ref），则 N=14、verify 437/443、sim7 189；**本批不纳入**。
- **export `agent.render_action_report`：绑**。`ask-action-report` exit1 是 run_research partial（`failures` 汇总）而非该函数抛错：`route_intent('今天看什么')`→momentum_selection→action_mode=True（agent.py:977）→ :984 调 `render_action_report(...)`；函数在 agent.py:534-545 完整执行并返回报告；:539 的 `本轮未形成行动方案…` 与 :540 追加的 `未取得程序计算的方案…` 均出现在 stdout/report 中，证明函数体执行并返回。与 disclosures 的“校验即 raise、未完成函数”有本质区别。
- **trajectory 两条（duplicate-alternative / sell-nonzero-weight）：不绑**。evidence 状态均为 matched（前期 unit:rust/trajectory 用例已覆盖）；新 episode case 只是再次触达，不能/无需新增绑定；如未来 ledger 重算使它们重新 uncovered，可用这两 case 追加（源码：trajectory.py:126 `alternatives: invalid or duplicate action`；:101 `target_weight: sell requires a complete exit at zero`）。

### 16.4 验证（`%TEMP%\oblig-bind-verify8\repo`，220 cases，227→240 bindings）
| 项目 | 旧 227 bindings（副本 baseline） | +第八批 13 后 |
|---|---:|---:|
| uncovered | **451** | **438** |
| family blockers | 6 | 6 |
| block `app lift` | **457** | **444** |
| validation error | 0 | **0** |
| removed | — | **13（恰为新 id 集合）** |
| new uncovered | — | **0** |

- 命令：`obligations "%TEMP%\oblig-bind-verify8\repo" --evidence --write`（副本内，cli_cases=220/entries 744）→ 复制 227 proposed 为 active → check=451/457 → 加第八批 13 条后 check=438/444；exit 1；无 validation error；差集恰为 13 个新 id；new 0；240 条全部被接受（含 2 条强化 case refs）。
- 若采纳 disclosures export 宽口径：1 条 → 437/443、N=14；若剔除 action-report 之类（不推荐，函数已返回）则相反；以本表 438/444 为准。

### 16.5 第七次全批准模拟（220 cases；240 bindings）

在全新副本 `%TEMP%\oblig-full-sim7\repo`（220 cases，240 bindings）执行 240 bindings → 248 waive（39 组，§1–§4 exact ids）→ 6 family attest（ADRs 009–053）：
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，203 证据未动） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（240 bindings，未 waive） | **438** | 6 | **444** | 0 | 0 | error 244 + export 169 + flag 16 + env 9；较 sim6 −13 |
| ① 248 条 waive 后 | **190** | 6 | **196** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **190** | **0** | **190** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `--check --json`：**uncovered 190（error-path 178 + export 11 + env 1）**、families []、waived 248、attested 6、wildcards 0、fallbacks 0、notes []；exit 1，文本 `Standing …: 190 block app lift`。
- 账目：**744 = matched 66 + bound 240 + waived 248 + uncovered 190**；较 sim6（203）**−13**；若批准 `env:QAGENT_KNOWLEDGE_DIR` out-of-scope waiver 则最终 **189**；若再采纳 disclosures export 宽口径则 **188**（本批不采纳，见 16.3）。
- 残余 190：error 178 分模块 = episode 54、agent 24、paper 20、data 19、store 13、materials 12、episode_runtime 9、paper_data 7、strategy 6、cli 5、planning 4、memory 3、backtest 2（expert 0；agent 33→24 为 7 validate + 2 client，data 20→19，episode 55→54；trajectory 0）；export 11 = agent 3（compress_memory/definition/text_schema）+ data 4（get_disclosures/get_news/get_research_reports/screen_etfs）+ memory 2（apply_summary/fallback_summary）+ episode 1（set_episode_opportunity）+ store 1（Store.get_snapshot）；env 1=`env:QAGENT_KNOWLEDGE_DIR`。
- 探针：`command:runs`/`#ask` 已关闭 id waive → 仍 exit 2 `nothing to waive: … has a recorded case`；39 组 waive 全 exit 0、0 skipped、0 refused；attest 6/6 exit 0。
### 16.6 未绑/残余与风险

- 本批后剩余 190 的可关闭抓手（第 9 批/后续）：materials 剩余 12（远端 `_fetch` HTTP/redirect/compressed/HTML/10MB 需 materials urlopen seam，worker-failed/Invalid location 边界）；episode 54（`_validate_decision` 多分支、`_opportunity`/create/review/decide 等）；agent 24（`streamed_message` 4、dispatch/run 约 11、compress_memory 2、framework_section 错误/内部等）；data 19（calendar/history/quotes fixture 可测 + 新闻/公告/研报/筛选需 fake_call seam；`get_quotes`/`get_news` 校验需按 schema 与数据层区分）；paper 20（日期/日历/`_decimal`/seed 类）；store 13（get_snapshot/finish_run/record_experiment/pairing 内部/out-of-scope）；export 11：`get_news/get_research_reports/get_disclosures/screen_etfs` 需 fake_call+成功 case，overflow 3（apply_summary/fallback_summary/compress_memory），import 期 2（definition/text_schema），无调用者 2（get_snapshot/set_episode_opportunity 建议 waive）。
- 风险：a) 220 cases 的 Rust replay 正在收尾（lead 称逐条 1/1 已过；全量未最终确认；应用绑定前确认稳定）；b) 8 个 `ask-tool-*` 依赖 schema 与 validate 顺序，重新录制/改 schema 会改变触发模板；c) client 三 case 依赖 env 空值/URL 形态与 stdout `## 未知项` 文案；d) action-report 是 partial/exit1 路径，export 绑定基于函数执行+返回证据（可审阅口径）；e) `QAGENT_KNOWLEDGE_DIR` 仍建议 waive（190→189）；f) attest 指纹随 ledger 变化须最后执行；真实仓库无 active bindings/decisions，`--check` 684/678。
## 17. 第九批绑定扩展（2026-12-23；238-case 快照；新增 16 error，另强化 3 条既有 export；无新 export id）

**状态**：`rust/obligations-bindings.proposed.toml` 由 240 → **256 条**（+16 error，proposed，仍未激活）；真实仓库无 active bindings/decisions，未 waive/attest、未改源码/case、未在真实仓库 `--evidence --write`（真实证据由 lead 刷新为 238/744；238 副本基线 438/444）。本批 18 个新 case 全部核对：**16 个 error 新 id**、**3 条既有 export 强化 cases**（render_action_report、run_session、status_session；不新增 id），`paper-run-completed` 为 exit0 no-op（无 error obligation），`ask-action-report-plan` 为 exit0 plan_ready（强化 render_action_report；planning/plan_rebalance 等 export 已 matched，不重复绑）。

### 17.1 18 个新 case 的逐条归属
| # | 新 case | 实际输出/证据 | 对应 obligation/export | 处理 |
|---:|---|---|---|---|
| 1 | `ask-tool-args-too-long` | exit1 partial；stdout `[调用工具] get_news`、`工具参数过长，已记录。`、`未完成事项：- get_news: 工具参数过长`；effects result.error=`工具参数过长` | `run_research:raise ValueError("工具参数过长")`（agent.py:885-886） | **新增 error**（A1；**非流式 ask 可达，streamed :411 的预算不触发**，见 17.3） |
| 2 | `ask-working-state-empty` | exit1；stdout `未完成事项：- update_working_state: 缺少当前会话状态或更新字段`；effects 同文案（tool_call `update_working_state {}`） | `dispatch:raise ValueError("缺少当前会话状态或更新字段")`（agent.py:250） | **新增 error** |
| 3 | `paper-run-step-empty-summary` | exit1 partial；effects result.error=`虚拟盘决策摘要不可为空`（paper_step `decision_summary="   "` 纯空白；空串被 schema minLength=1 拦） | `dispatch:raise ValueError("虚拟盘决策摘要不可为空")`（agent.py:231） | **新增 error** |
| 4 | `paper-run-step-bad-case-ids` | exit1 partial；effects=`只可引用本轮按时间屏障检索到的案例 ID`（paper_step case_ids=`["CASE-1"]` 未检索） | `dispatch:raise ValueError("只可引用本轮按时间屏障检索到的案例 ID")`（agent.py:236） | **新增 error** |
| 5 | `paper-run-historical-future` | exit1 partial；effects=`案例查询不得越过本轮初始观察时间`（get_historical_cases `as_of=2099-01-01`） | `dispatch:raise ValueError("案例查询不得越过本轮初始观察时间")`（agent.py:220） | **新增 error** |
| 6 | `paper-run-completed` | **exit0**；stdout JSON `status=completed, requested_steps=1, generated_steps=0, runs=[]`；无 error/effects | runner 先 `status_session` → completed → `break`（paper_runner.py:12-14），不调用 run_research；`run_session` 被调用并正常返回 | **无 error id**；**强化 export `run_session` 与 `status_session`**（cases 加本 case；paper-run-completed 证实 completed no-op 路径） |
| 7 | `paper-create-reversed-dates` | exit1；stderr `错误: Paper date range must be ordered and at most six years` | paper.py:184 | **新增 error** |
| 8 | `paper-create-today` | exit1；stderr `错误: Paper sessions require completed historical days; today is excluded` | paper.py:187 | **新增 error** |
| 9 | `paper-create-short-calendar` | exit1；stderr `错误: Trading calendar must cover the requested range and its next session` | paper.py:193 | **新增 error** |
| 10 | `paper-create-no-sessions` | exit1；stderr `错误: Paper date range must contain 1..1250 trading sessions` | paper.py:196 | **新增 error** |
| 11 | `paper-create-weekly-warmup` | exit1；stderr `错误: Insufficient weekly signal warmup` | paper.py:200 | **新增 error** |
| 12 | `paper-create-60-warmup` | exit1；stderr `错误: Insufficient 60-session weekly signal warmup` | paper.py:203 | **新增 error** |
| 13 | `backtest-calendar-uncovered` | exit1；stderr `错误: Trading calendar does not cover requested range and next session`；failed backtest run（effects ValueError） | backtest.py:92 | **新增 error** |
| 14 | `episode-create-calendar-short` | exit1；stderr `错误: Calendar must cover range, warmup, and next session` | episode.py:222 | **新增 error** |
| 15 | `episode-create-no-sessions` | exit1；stderr `错误: Require 1..1250 execution sessions` | episode.py:225 | **新增 error** |
| 16 | `episode-create-hfq-history` | exit1；stderr `错误: 510300: episode hfq history unavailable, incomplete, or invalid; no episode created` | episode.py:252 wrapper（内部 get_history/validate_frame 被此 wrapper 吞掉，不另绑） | **新增 error** |
| 17 | `episode-run-analyze-bad-symbol` | exit1 partial；stderr 空；effects result.error=`Symbol is outside the explicit episode universe`（episode_analyze 合法六位码但不在 unit；stdout `本轮未执行新决策…`） | `analyze_episode:raise ValueError("Symbol is outside the explicit episode universe")`（episode.py:415） | **新增 error** |
| 18 | `ask-action-report-plan` | **exit0**；stdout `## 建议：按策略调仓`、`状态：plan_ready · 策略：etf_momentum_60_2_weekly v1 · 未执行`、`- [S1] plan_rebalance …`；effects tool_call `plan_rebalance {}`；无 error | action_mode 下 `plan_rebalance` 由程序计算 → `render_action_report`（agent.py:984）走 plans 分支返回报告，不追加 :540 failure | **强化 export `render_action_report`**（cases 加本 case；planning/plan_rebalance 等 export 已 matched，不重复绑）；验证 `45f531e` fixture now 注入 |

**合计**：16 条新 error（1 run_research + 4 dispatch + 6 paper.create_session + 1 backtest + 3 episode.create_episode + 1 episode.analyze_episode）+ 3 条既有 export 强化（render_action_report、run_session、status_session；0 新 export id）；`paper-run-completed` exit0 no-op 无 error；`ask-action-report-plan` 强化 render_action_report。无其它额外真实触达；18 个 case 全部归属明确。

### 17.2 新增 16 条（reason 详见 TOML §17）与 3 条强化

- **1.** `error:src/qagent/agent.py#run_research:raise ValueError("工具参数过长")` ← `cli:ask-tool-args-too-long`
  - cli:ask-tool-args-too-long（argv=['ask', '测试工具参数']，exit 1，stderr 空；stdout `未完成事项` bullet `- get_news: 工具参数过长`；.effects tool event result.error=`工具参数过长`）；触发输入：非流式 `ask 测试工具参数`；scripted model tool_call `get_news` 的 arguments 字符串长度 >16000（fixture 模型响应）；agent.py:885-886 `if len(tool.function.arguments) > 16000: raise ValueError("工具参数过长")`；agent.py:891-892 捕获后记入 failures；本 case **非流式**（streamed_message 的 :411 `模型工具请求超过预算` 只在 stream 分支，不触发）；**A1 复核更正**：non-stream ask 可达，故不归 B6，已由第 9 批关闭。
- **2.** `error:src/qagent/agent.py#dispatch:raise ValueError("缺少当前会话状态或更新字段")` ← `cli:ask-working-state-empty`
  - cli:ask-working-state-empty（argv=['ask', '更新工作状态']，exit 1，stderr 空；stdout `未完成事项` bullet 含 `缺少当前会话状态或更新字段`；.effects tool event result.error=`缺少当前会话状态或更新字段`）；触发输入：scripted tool_call `update_working_state {}`（空对象；schema 无 required，agent.validate({}) 通过）；agent.py:249-250 dispatch `if working_memory is None or not arguments: raise ValueError("缺少当前会话状态或更新字段")`；working_memory 在本地会话上下文存在，但 arguments 空；stdout `- update_working_state: 缺少当前会话状态或更新字段`。
- **3.** `error:src/qagent/agent.py#dispatch:raise ValueError("虚拟盘决策摘要不可为空")` ← `cli:paper-run-step-empty-summary`
  - cli:paper-run-step-empty-summary（argv=['paper', 'run', '0a000000000000000000000000000001', '--steps', '1']，exit 1，stderr 空；stdout partial JSON；.effects tool event result.error=`虚拟盘决策摘要不可为空`）；触发输入：`paper run 0a…001 --steps 1`；scripted tool_call `paper_step {"action":"execute","decision_summary":"   "}`（纯空白，长度≥1 过 schema minLength=1，strip 后为空）；agent.py:231 dispatch paper_step 分支 `if not str(arguments.get('decision_summary','')).strip(): raise ValueError("虚拟盘决策摘要不可为空")`；schema paper_step decision_summary minLength=1 → 空串被 validate 拦，纯空白可达；run_research 捕获记 failures → runner partial（exit1）；无 stderr。
- **4.** `error:src/qagent/agent.py#dispatch:raise ValueError("只可引用本轮按时间屏障检索到的案例 ID")` ← `cli:paper-run-step-bad-case-ids`
  - cli:paper-run-step-bad-case-ids（argv=['paper', 'run', '0a000000000000000000000000000001', '--steps', '1']，exit 1，stderr 空；stdout partial JSON；.effects tool event result.error=`只可引用本轮按时间屏障检索到的案例 ID`）；触发输入：`paper run --steps 1`；scripted tool_call `paper_step {"action":"execute","decision_summary":"合成调仓。","case_ids":["CASE-1"]}`（未在本轮检索到的 case id）；agent.py:234-236 dispatch paper_step 分支检查 case_ids ⊆ 本轮按时间屏障检索到的集合 → :236 `raise ValueError("只可引用本轮按时间屏障检索到的案例 ID")`；case_ids 数组 schema 合法但 CASE-1 未检索；run_research 捕获 → partial exit1。
- **5.** `error:src/qagent/agent.py#dispatch:raise ValueError("案例查询不得越过本轮初始观察时间")` ← `cli:paper-run-historical-future`
  - cli:paper-run-historical-future（argv=['paper', 'run', '0a000000000000000000000000000001', '--steps', '1']，exit 1，stderr 空；stdout partial JSON；.effects tool event result.error=`案例查询不得越过本轮初始观察时间`）；触发输入：`paper run --steps 1`；scripted tool_call `get_historical_cases {"as_of":"2099-01-01"}`（晚于本轮初始观察时间 2026-09-18）；agent.py:215-220 dispatch get_historical_cases 分支检查 as_of ≤ 本轮初始观察（paper initial as_of）→ :220 `raise ValueError("案例查询不得越过本轮初始观察时间")`；schema as_of 为 date 字符串，合法；run_research 捕获 → partial exit1。
- **6.** `error:src/qagent/paper.py#create_session:raise ValueError("Paper date range must be ordered and at mo` ← `cli:paper-create-reversed-dates`
  - cli:paper-create-reversed-dates（argv=['paper', 'create', '--start', '2026-04-24', '--end', '2026-04-20']，exit 1；stderr=`错误: Paper date range must be ordered and at most six years`；stdout 空；.effects 仅 ValueError）；触发输入：argv=paper create（start>end；正常 YYYY-MM-DD 字符串，通过日期格式/顺序之前检查）；paper.py:182-184：date.fromisoformat 通过后 `if first > requested_last or (requested_last - first).days > 366*6: raise ValueError("Paper date range must be ordered and at most six years")`（:184）；cli.py paper create 分支捕获 ValueError → stderr `错误:`。
- **7.** `error:src/qagent/paper.py#create_session:raise ValueError("Paper sessions require completed historica` ← `cli:paper-create-today`
  - cli:paper-create-today（argv=['paper', 'create', '--start', '2026-04-27', '--end', '2026-04-27']，exit 1；stderr=`错误: Paper sessions require completed historical days; today is excluded`；stdout 空；.effects 仅 ValueError）；触发输入：argv=paper create，end 含今天（today 2026-12-23；`last = min(requested_last, _today()-timedelta(days=1))`）；paper.py:185-187 `last=min(requested_last, _today()-timedelta(days=1)); if last < first: raise ValueError("Paper sessions require completed historical days; today is excluded")`（:187）；要求 start/end 合法、ordered、≤6y，仅剩 today 分支触发。
- **8.** `error:src/qagent/paper.py#create_session:raise ValueError("Trading calendar must cover the requested ` ← `cli:paper-create-short-calendar`
  - cli:paper-create-short-calendar（argv=['paper', 'create', '--start', '2026-04-20', '--end', '2026-04-22']，exit 1；stderr=`错误: Trading calendar must cover the requested range and its next session`；stdout 空；.effects 仅 ValueError）；触发输入：argv=paper create；fixture calendar 只覆盖较短范围（不含请求 end 的下一交易日）；paper.py:191-193 `days=validate_calendar(...)`；`if days[0] > pd.Timestamp(first) or days[-1] <= pd.Timestamp(last): raise ValueError("Trading calendar must cover the requested range and its next session")`（:193）；calendar fixture 缺 next session/范围。
- **9.** `error:src/qagent/paper.py#create_session:raise ValueError("Paper date range must contain 1..1250 trad` ← `cli:paper-create-no-sessions`
  - cli:paper-create-no-sessions（argv=['paper', 'create', '--start', '2026-04-25', '--end', '2026-04-26']，exit 1；stderr=`错误: Paper date range must contain 1..1250 trading sessions`；stdout 空；.effects 仅 ValueError）；触发输入：argv=paper create；fixture calendar 在 [start,end] 无交易日（evaluation.empty）；paper.py:194-196 `evaluation=days[(days>=first)&(days<=last)]; if evaluation.empty or len(evaluation)>MAX_SESSIONS: raise ValueError("Paper date range must contain 1..1250 trading sessions")`（:196）；fixture calendar 与请求区间无交集。
- **10.** `error:src/qagent/paper.py#create_session:raise ValueError("Insufficient weekly signal warmup")` ← `cli:paper-create-weekly-warmup`
  - cli:paper-create-weekly-warmup（argv=['paper', 'create', '--start', '2026-04-20', '--end', '2026-04-22']，exit 1；stderr=`错误: Insufficient weekly signal warmup`；stdout 空；.effects 仅 ValueError）；触发输入：argv=paper create；fixture calendar 使 evaluation[0] 之前无完整周信号（prior_schedule 空或 first_pos<1）；paper.py:197-200 `prior_schedule=[(s,e) for s,e in weekly_schedule(days) if e<=evaluation[0]]; if first_pos<1 or not prior_schedule: raise ValueError("Insufficient weekly signal warmup")`（:200）；calendar 从 evaluation 首日附近开始。
- **11.** `error:src/qagent/paper.py#create_session:raise ValueError("Insufficient 60-session weekly signal warm` ← `cli:paper-create-60-warmup`
  - cli:paper-create-60-warmup（argv=['paper', 'create', '--start', '2026-04-20', '--end', '2026-04-21']，exit 1；stderr=`错误: Insufficient 60-session weekly signal warmup`；stdout 空；.effects 仅 ValueError）；触发输入：argv=paper create；fixture calendar 有 prior_schedule 但 `warmup_pos = get_loc(prior_schedule[-1][0]) - LOOKBACK < 0`（前序不足 60）；paper.py:201-203 `warmup_pos=days.get_loc(prior_schedule[-1][0])-LOOKBACK; if warmup_pos<0: raise ValueError("Insufficient 60-session weekly signal warmup")`（:203；LOOKBACK=60）；calendar 足够 weekly 但不足 60 个前置交易日。
- **12.** `error:src/qagent/backtest.py#run_backtest:raise ValueError("Trading calendar does not cover requested ` ← `cli:backtest-calendar-uncovered`
  - cli:backtest-calendar-uncovered（argv=['backtest', '--symbols', '510300', '513100', '--start', '2026-09-28', '--end', '2026-10-02']，exit 1；stderr=`错误: Trading calendar does not cover requested range and next session`；stdout 空；.effects 仅 ValueError）；触发输入：argv=backtest --symbols 510300 --start … --end …；fixture calendar 不含请求 end 的下一交易日（end=calendar 最后一天）；backtest.py:90-92 `if days[0] > pd.Timestamp(first) or days[-1] <= pd.Timestamp(last): raise ValueError("Trading calendar does not cover requested range and next session")`（:92）；failed run（stderr `错误:`，effects ValueError + f-string）；CLI 直接输出，不走 wrapper。
- **13.** `error:src/qagent/episode.py#create_episode:raise ValueError("Calendar must cover range, warmup, and nex` ← `cli:episode-create-calendar-short`
  - cli:episode-create-calendar-short（argv=['episode', 'create', '--start', '2026-04-13', '--end', '2026-04-17', '--source', 'akshare', '--symbols', '510300', '--event', '合成事件线索', '--hypothesis', '合成待验证假设']，exit 1；stderr=`错误: Calendar must cover range, warmup, and next session`；stdout 空；.effects 仅 ValueError）；触发输入：argv=episode create --start … --end … --source … --symbols 510300 --event … --hypothesis …；fixture calendar 不含 next session（end=calendar 最后一天）；episode.py:219-222 `if days[0] > pd.Timestamp(first) or days[-1] <= pd.Timestamp(last): raise ValueError("Calendar must cover range, warmup, and next session")`（:222）；failed run；source packet 合法，仅命中本条。
- **14.** `error:src/qagent/episode.py#create_episode:raise ValueError("Require 1..1250 execution sessions")` ← `cli:episode-create-no-sessions`
  - cli:episode-create-no-sessions（argv=['episode', 'create', '--start', '2026-04-25', '--end', '2026-04-26', '--source', 'akshare', '--symbols', '510300', '--event', '合成事件线索', '--hypothesis', '合成待验证假设']，exit 1；stderr=`错误: Require 1..1250 execution sessions`；stdout 空；.effects 仅 ValueError）；触发输入：argv=episode create；fixture calendar 与 [start,end] 无交集（evaluation.empty）；episode.py:223-225 `evaluation=days[(days>=first)&(days<=last)]; if evaluation.empty or len(evaluation)>1250: raise ValueError("Require 1..1250 execution sessions")`（:225）；calendar 区间无 session。
- **15.** `error:src/qagent/episode.py#create_episode:raise ValueError(f"{symbol}: episode hfq history unavailable` ← `cli:episode-create-hfq-history`
  - cli:episode-create-hfq-history（argv=['episode', 'create', '--start', '2026-04-13', '--end', '2026-04-17', '--source', 'akshare', '--event', '合成事件线索', '--hypothesis', '合成待验证假设']，exit 1；stderr=`错误: 510300: episode hfq history unavailable, incomplete, or invalid; no episode created`；stdout 空；.effects 仅 ValueError）；触发输入：argv=episode create；fixture history 不完整/非法（或缺失），create_episode 的 history provider try/except 捕获后包装；episode.py:246-252 provider 调用/validate_frame 在 try 内；异常被 `except Exception: raise ValueError(f"{symbol}: episode hfq history unavailable, incomplete, or invalid; no episode created") from None`（:252）；failed run；内部 get_history/validate_frame 具体错误被此 wrapper 吞掉（不另绑）。
- **16.** `error:src/qagent/episode.py#analyze_episode:raise ValueError("Symbol is outside the explicit episode uni` ← `cli:episode-run-analyze-bad-symbol`
  - cli:episode-run-analyze-bad-symbol（argv=['episode', 'run', 'e2000000000000000000000000000002', '--steps', '1']，exit 1，stderr 空；stdout partial JSON；.effects tool event result.error=`Symbol is outside the explicit episode universe`）；触发输入：`episode run e2…002 --steps 1`；scripted tool_call `episode_analyze` 传合法六位码但不在该 episode 显式 universe（如 513100 vs episode symbols 510300）；episode.py:411-415 analyze_episode `if symbol not in state['snapshot']['symbols']: raise ValueError("Symbol is outside the explicit episode universe")`（:415）；schema 只校验六位 pattern，unit 成员检查在此；episode_runtime dispatch 捕获 → .effects tool event result.error；run partial exit1；stderr 空。

- **强化 1**：`export:src/qagent/agent.py#render_action_report` cases += `cli:ask-action-report-plan`（exit0 plan_ready；action_mode + plan_rebalance{} → plans 分支；不追加 failure；验证 `45f531e`）。
- **强化 2**：`export:src/qagent/paper_runner.py#run_session` cases += `cli:paper-run-completed`（exit0 no-op；runner completed break；函数被调用并返回）。
- **强化 3**：`export:src/qagent/paper.py#status_session` cases += `cli:paper-run-completed`（runner 先 status_session 返回 completed；覆盖 completed 分支；与 paper-status-active 互补）。
### 17.3 复核更正与边界判断

- **`run_research 工具参数过长` 可达（A1 更正）**：`ask-tool-args-too-long` 是**非流式** `ask`；`get_news` 的 arguments 字符串 >16000 到达 agent.py:885-886 抛 `工具参数过长`（stdout `- get_news: 工具参数过长`；effects 同文案）。streamed_message 的 `模型工具请求超过预算`（agent.py:411-412）只在 stream 模式；本 case 不触发。故该 obligation **不归 B6**（残余草案已从 B6 移回 A1 并标记第 9 批已关）。
- **`paper-run-completed`**：exit0 no-op；runner 在 `status_session` 返回 completed 时 `break`，**不调用 run_research**；`虚拟盘已经完成，没有可推进的决策时点`（agent.py:715）仍不可达/在 B6；本 case 只强化 run_session/status_session 两个 export（无 error obligation）。
- **`paper-run-step-empty-summary`**：paper_step schema `decision_summary` minLength=1 → 空串在 validate 被拦截；触发值是**纯空白** `"   "`（长度≥1 过 schema，strip 空 → dispatch :231）。
- **`ask-action-report-plan`**：exit0；plan_rebalance 工具调用形成 plan；`render_action_report` 走 plans 分支，无 `未取得程序计算的方案…` failure；与 `ask-action-report`（无 tool_call → partial 路径，batch8 绑定）互补，均 exercised。
- **`episode-create-hfq-history`**：外部只见 wrapper 文案（episode.py:252）；内部 get_history/validate_frame 错误被吞，不另绑（validate_frame 4 条仍 B10）。
- **未关闭的边界**：`export:data.get_disclosures`（仍不绑，仅校验路径；宽口径接受则 −1→173）；`read_material:result["error"]`（已含在 256 bindings 的 worker 包装层；剔除则 +1→175）；`paper.create_session Invalid paper session parameters`（复核可达，A2 第 10 批待 case 验证，本批未关）；residual 草案 `190→174` 对应表见 `OBLIGATIONS-RESIDUAL-DRAFT.md`（第 9 批 A1 14 条 + A2 2 条 = 16 条已关；工具参数过长 B6→A1 更正）。

### 17.4 验证（`%TEMP%\oblig-bind-verify9\repo`，238 cases，240→256 bindings）
| 项目 | 旧 240 bindings（副本 baseline） | +第九批 16 后 |
|---|---:|---:|
| uncovered | **438** | **422** |
| family blockers | 6 | 6 |
| block `app lift` | **444** | **428** |
| validation error | 0 | **0** |
| removed | — | **16（恰为新 id 集合）** |
| new uncovered | — | **0** |

- 命令：副本（238 cases，evidence cli_cases=238/entries 744）→ 复制 240 proposed 为 active → check=438/444 → 加第九批 16 条后 check=422/428；exit 1；无 validation error；差集恰为 16 个新 id；new 0；256 条全部被接受（含 3 条 export 强化 cases）。
### 17.5 第八次全批准模拟（238 cases；256 bindings）

在全新副本 `%TEMP%\oblig-full-sim8\repo`（238 cases，256 bindings）执行 256 bindings → 248 waive（39 组，§1–§4 exact ids）→ 6 family attest（ADRs 009–053）：
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，238 证据） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（256 bindings，未 waive） | **422** | 6 | **428** | 0 | 0 | error 228 + export 169 + flag 16 + env 9；较 sim7 −16 |
| ① 248 条 waive 后 | **174** | 6 | **180** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **174** | **0** | **174** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `--check --json`：**uncovered 174（error-path 162 + export 11 + env 1）**、families []、waived 248、attested 6、wildcards 0、fallbacks 0、notes []；exit 1，文本 `Standing …: 174 block app lift`。
- 账目：**744 = matched 66 + bound 256 + waived 248 + uncovered 174**；较 sim7（190）**−16**；若批准 `env:QAGENT_KNOWLEDGE_DIR` waiver → **173**；若另宽口径接受 disclosures export → **172**；若再剔除 worker 边界 → **173**（组合映射见残余草案）。
- 残余 174：error 162 分模块 = episode 50、agent 19、data 19、paper 14、store 13、materials 12、episode_runtime 9、paper_data 7、strategy 6、cli 5、planning 4、memory 3、backtest 1（expert 0/trajectory 0；较 sim7：episode 54→50、agent 24→19、paper 20→14、backtest 2→1）；export 11 = agent 3（compress_memory/definition/text_schema）+ data 4（get_disclosures/get_news/get_research_reports/screen_etfs）+ memory 2（apply_summary/fallback_summary）+ episode 1（set_episode_opportunity）+ store 1（Store.get_snapshot）；env 1=`env:QAGENT_KNOWLEDGE_DIR`。
- 探针：`command:runs`/`#ask` 已关闭 id waive → exit 2 `nothing to waive: … has a recorded case`；39 组 waive 全 exit 0、0 skipped、0 refused；attest 6/6 exit 0。
### 17.6 残余与风险

- 本批关闭 16 条后剩余 174；与 `OBLIGATIONS-RESIDUAL-DRAFT.md` 基线 190→174 对应：第 9 批关 A1 14（含 `工具参数过长`）+ A2 2（case-ids/historical-future）；余 A2 48 + A3 11 + B 98 + C 17 = 174（B6 工具参数过长移回 A1 已关闭；B 98）。第 10 批/后续重点是 A2（materials 远端/HTML 11 条需 fetch seam、episode `_validate_decision` 8 条、streamed 4、paper `_decimal` 3、paper_data 6、data calendar/history/quotes 7 等）与 C 决策（export 11、env、overflow、import、无调用者、chat）。
- 风险：a) 238 cases 的 Python 全量 replay 进行中、Rust 待跑；本批 `paper-run-*`/`ask-action-report-plan` 依赖 `45f531e` 的 fixture now 注入，应用前确认全量 replay 稳定；b) `ask-tool-args-too-long` 非流式路径 vs stream 预算差异（工具参数过长 A1；streamed 预算 A2）；c) `paper-run-completed` 不产生 error，仅强化 export；d) `episode-create-hfq-history` wrapper 吞内部错误；e) 边界项 disclosures export/worker result-error/import2 影响 174→172/173/175；f) `QAGENT_KNOWLEDGE_DIR` waiver →173；g) attest 指纹随 ledger 变化须最后执行；真实仓库无 active bindings/decisions。
## 18. 第十批绑定扩展（2026-12-23；253-case 快照；新增 4 export + 11 error = 15；0 强化）

**状态**：`rust/obligations-bindings.proposed.toml` 由 256 → **271 条**（+15，proposed，仍未激活）；真实仓库无 active bindings/decisions，未 waive/attest、未改源码/case、未在真实仓库 `--evidence --write`（lead 已把真实证据刷新为 253/744；253 副本基线 422/428）。本批 15 个新 case 全部核对：**4 个 data export**（get_news、get_disclosures、get_research_reports、screen_etfs；exit0 成功路径）+ **11 个 error**（transport quotes、`_position`、2 个 opportunity、2 个 get_history、2 个 get_calendar、2 个 get_etf_allocation warnings 路径、1 个 paper `_decimal` 非有限）。无既有 export 需要强化（`get_quotes`/`get_etf_allocation`/`get_history`/`get_calendar`/`render_report` 已 bound/matched）。

### 18.1 15 个新 case 逐条归属
| # | 新 case | 输出/证据 | obligation/export | 处理 |
|---:|---|---|---|---|
| 1 | `ask-news` | exit0；scripted `get_news {keyword:510300, days:7, limit:5}` 与 `get_news {}`（keyword+global）；fixture news 4 行（含 future warning） | `export:data.get_news`（agent.py:255 → data.py:201-227） | **新增 export** |
| 2 | `ask-disclosures` | exit0；`get_disclosures` company+fund 两次（limit=5） | `export:data.get_disclosures`（data.py:354-376） | **新增 export** |
| 3 | `ask-reports` | exit0；`get_research_reports {symbol:510300, limit:5}` | `export:data.get_research_reports` | **新增 export** |
| 4 | `ask-screen-etfs` | exit0；`screen_etfs {limit:3}` → 固定 10 ETF 池 60 日周轮动（fixture calendar/history/quotes） | `export:data.screen_etfs`（data.py:319-352） | **新增 export** |
| 5 | `ask-get-quotes-transport-error` | exit1 partial；stderr 空；stdout `未完成事项`；effects result.error=`Tencent realtime quotes failed (URLError)`（quotes transport_error） | `_fetch_tencent_quotes:raise ValueError(f"Tencent realtime quotes failed ({type(exc).__name__})")`（data.py:160） | **新增 error** |
| 6 | `plan-position-bad` | exit1；stderr `错误: --position 格式为 CODE:QUANTITY:AVAILABLE，例如 510300:1000:1000`；failed plan run | `cli._position:raise ValueError("--position 格式为 CODE:QUANTITY:AVAILABLE，例如 510300:1000:1000")` | **新增 error** |
| 7 | `episode-create-empty-event` | exit1；stderr `错误: Opportunity requires an event, trigger or observation`（`--event ""`） | `episode._opportunity` event/trigger/observation 校验 | **新增 error** |
| 8 | `episode-create-empty-hypothesis` | exit1；stderr `错误: Opportunity requires a hypothesis or thesis`（`--hypothesis ""`） | `episode._opportunity` hypothesis/thesis 校验 | **新增 error** |
| 9 | `backtest-history-empty` | exit1；stderr `错误: ETF history is empty or missing required columns`；effects ValueError | data.get_history:390（空/缺列） | **新增 error** |
| 10 | `backtest-history-duplicate-dates` | exit1；stderr `错误: Invalid or duplicate daily dates` | data.get_history:394-395（重复/非法日期） | **新增 error** |
| 11 | `backtest-calendar-empty` | exit1；stderr `错误: Trading calendar unavailable` | data.get_calendar:418-420（empty） | **新增 error** |
| 12 | `backtest-calendar-duplicate` | exit1；stderr `错误: Invalid trading calendar` | data.get_calendar:421-425（has_duplicates/hasnans） | **新增 error** |
| 13 | `allocation-calendar-short` | exit1 partial；`## 建议：数据受阻`（data_blocked）；stderr 空；effects 无 error；stdout warnings bullet `- Trading calendar must cover the previous and next weekly execution dates` | `get_etf_allocation:raise ValueError("Trading calendar must cover the previous and next weekly execution dates")`（data.py:265；try 内→捕获进 warnings） | **新增 error（边界口径，见 18.3）** |
| 14 | `allocation-warmup-short` | exit1 partial；warnings bullet `- Trading calendar has insufficient 60-session warmup` | `get_etf_allocation:raise ValueError("Trading calendar has insufficient 60-session warmup")`（data.py:272；try 内→warnings） | **新增 error（边界口径，见 18.3）** |
| 15 | `paper-create-nan-cash` | exit1；stderr `错误: Expected a finite number`（`--initial-cash nan`） | `paper._decimal:raise ValueError("Expected a finite number")` 第三处（paper.py:66，evidence 后缀 `~2`；nan→Decimal NaN→not finite） | **新增 error**；`:60` bool / `:64` from None 另两条 CLI float 不可达 → B/C（残余 B8） |

**合计**：15 个新 id = 4 export + 11 error；0 强化；无其它额外真实触达。

### 18.2 新增 15 条（reason 详见 TOML §18）

- **1.** `error:src/qagent/data.py#_fetch_tencent_quotes:raise ValueError(f"Tencent realtime quotes failed ({type(exc` ← `cli:ask-get-quotes-transport-error`
  - cli:ask-get-quotes-transport-error（argv=['ask', '看看行情']，exit 1，stderr 空；stdout partial JSON；.effects tool event result.error=`Tencent realtime quotes failed (URLError)`）；触发输入：scripted tool_call `get_quotes {"symbols":["510300"]}`；quotes fixture 设为 transport_error（URLError）；data.py:153-160 `_fetch_tencent_quotes` 取腾讯实时报价；`except (OSError, ValueError) as exc` → `raise ValueError(f"Tencent realtime quotes failed ({type(exc).__name__})")`（:160；URLError→`Tencent realtime quotes failed (URLError)`）；agent 工具循环捕获记 failures；exit1 partial、stderr 空；agent 工具循环捕获 → effects tool event result.error 同文案，stdout `未完成事项`。
- **2.** `error:src/qagent/cli.py#_position:raise ValueError("--position 格式为 CODE:QUANTITY:AVAILABLE，例如 ` ← `cli:plan-position-bad`
  - cli:plan-position-bad（argv=['plan', '--cash', '10000', '--position', 'bad']，exit 1；stderr=`错误: --position 格式为 CODE:QUANTITY:AVAILABLE，例如 510300:1000:1000`；stdout 空；.effects 仅 ValueError）；触发输入：argv=`plan --position bad …`（不合 CODE:QUANTITY:AVAILABLE）；cli.py `_position`（plan 参数解析）校验三段格式 → `raise ValueError("--position 格式为 CODE:QUANTITY:AVAILABLE，例如 510300:1000:1000")`；cli main 捕获 → stderr `错误:`；failed plan run。
- **3.** `error:src/qagent/episode.py#_opportunity:raise ValueError("Opportunity requires an event, trigger or ` ← `cli:episode-create-empty-event`
  - cli:episode-create-empty-event（argv=['episode', 'create', '--start', '2026-04-13', '--end', '2026-04-17', '--source', 'akshare', '--event', '', '--hypothesis', '合成假设']，exit 1；stderr=`错误: Opportunity requires an event, trigger or observation`；stdout 空；.effects 仅 ValueError）；触发输入：argv=episode create --event ""（空字符串；--event 为必填但 argparse 允许空串）；episode.py:188-190 `_opportunity`：`if not any(isinstance(value.get(key),str) and value[key].strip() for key in ('event','trigger','observation')): raise ValueError("Opportunity requires an event, trigger or observation")`；create 传入 `{'event': args.event, ...}`；其它字段合法。
- **4.** `error:src/qagent/episode.py#_opportunity:raise ValueError("Opportunity requires a hypothesis or thesi` ← `cli:episode-create-empty-hypothesis`
  - cli:episode-create-empty-hypothesis（argv=['episode', 'create', '--start', '2026-04-13', '--end', '2026-04-17', '--source', 'akshare', '--event', '合成线索', '--hypothesis', '']，exit 1；stderr=`错误: Opportunity requires a hypothesis or thesis`；stdout 空；.effects 仅 ValueError）；触发输入：argv=episode create --hypothesis ""（空字符串；event 合法）；episode.py:191-193 `_opportunity`：`if not (isinstance(value.get('hypothesis'),str) and value['hypothesis'].strip()) and not ...thesis...: raise ValueError("Opportunity requires a hypothesis or thesis")`；其它字段合法。
- **5.** `error:src/qagent/data.py#get_history:raise ValueError("ETF history is empty or missing required c` ← `cli:backtest-history-empty`
  - cli:backtest-history-empty（argv=['backtest', '--symbols', '510300', '513100', '--start', '2026-07-01', '--end', '2026-09-30']，exit 1；stderr=`错误: ETF history is empty or missing required columns`；stdout 空；.effects 仅 ValueError）；触发输入：argv=backtest --symbols 510300 …；fixture history 为空/缺少必需列；data.py:386-390 `get_history`：`if frame.empty or not {'日期', *names}.issubset(frame.columns): raise ValueError("ETF history is empty or missing required columns")`；backtest 调 get_history → CLI stderr；failed run；stderr 外 effects 含 ValueError。
- **6.** `error:src/qagent/data.py#get_history:raise ValueError("Invalid or duplicate daily dates")` ← `cli:backtest-history-duplicate-dates`
  - cli:backtest-history-duplicate-dates（argv=['backtest', '--symbols', '510300', '513100', '512480', '--start', '2026-07-01', '--end', '2026-09-30']，exit 1；stderr=`错误: Invalid or duplicate daily dates`；stdout 空；.effects 仅 ValueError）；触发输入：argv=backtest …；fixture history 含重复日期；data.py:392-395 `result.index = pd.DatetimeIndex(pd.to_datetime(...))`; `if has_duplicates or hasnans or not normalize: raise ValueError("Invalid or duplicate daily dates")`（:394-395）；backtest 调 get_history → stderr；failed run。
- **7.** `error:src/qagent/data.py#get_calendar:raise ValueError("Trading calendar unavailable")` ← `cli:backtest-calendar-empty`
  - cli:backtest-calendar-empty（argv=['backtest', '--symbols', '510300', '513100', '--start', '2026-07-01', '--end', '2026-09-30']，exit 1；stderr=`错误: Trading calendar unavailable`；stdout 空；.effects 仅 ValueError）；触发输入：argv=backtest …；fixture calendar 为空列表（get_calendar 的 provider 返回空）；data.py get_calendar（约 :411-425）：`if frame.empty: raise ValueError("Trading calendar unavailable")`（get_calendar 内，non-empty 校验）；backtest → stderr。
- **8.** `error:src/qagent/data.py#get_calendar:raise ValueError("Invalid trading calendar")` ← `cli:backtest-calendar-duplicate`
  - cli:backtest-calendar-duplicate（argv=['backtest', '--symbols', '510300', '513100', '--start', '2026-07-01', '--end', '2026-09-30']，exit 1；stderr=`错误: Invalid trading calendar`；stdout 空；.effects 仅 ValueError）；触发输入：argv=backtest …；fixture calendar 含重复日期；data.py:415-425 `get_calendar`：`result = pd.DatetimeIndex(pd.to_datetime(frame['trade_date'], errors='raise'))`；`if result.has_duplicates or result.hasnans: raise ValueError("Invalid trading calendar")`（:423-425）；backtest 调 get_calendar → stderr；backtest → stderr。
- **9.** `error:src/qagent/data.py#get_etf_allocation:raise ValueError("Trading calendar must cover the previous a` ← `cli:allocation-calendar-short`
  - cli:allocation-calendar-short（argv=['allocation']，exit 1（partial，`## 建议：数据受阻`；stderr 空，.effects 无 error）；stdout warnings bullet `- Trading calendar must cover the previous and next weekly execution dates`）；触发输入：argv=`ask 我的持仓怎么调仓 --portfolio …`（allocation 路径）；fixture calendar 无 previous/upcoming 周执行日（execution ≤ today 或 > today 缺失）；data.py:259-266 `get_etf_allocation` try 内：`if not previous or not upcoming: raise ValueError("Trading calendar must cover the previous and next weekly execution dates")`（:265）**被 try/except 捕获并写入 warnings**（不是异常上抛；effects 无 error；exit1 partial）；stdout report `## 建议：数据受阻` warnings 含 `- Trading calendar must cover the previous and next weekly execution dates`；**边界口径**：raise 行确实执行且文案在 stdout warnings 可见（exit1 partial）；若审阅只认异常上抛/非 warnings 路径，可剔除本 1 条（N−1，sim9 160）。
- **10.** `error:src/qagent/data.py#get_etf_allocation:raise ValueError("Trading calendar has insufficient 60-sessi` ← `cli:allocation-warmup-short`
  - cli:allocation-warmup-short（argv=['allocation']，exit 1（partial，`## 建议：数据受阻`；stderr 空，.effects 无 error）；stdout warnings bullet `- Trading calendar has insufficient 60-session warmup`）；触发输入：argv=`ask 我的持仓怎么调仓 --portfolio …`；fixture calendar 有周执行日但 `position < LOOKBACK`（60）或 completed 为空；data.py:267-273 `get_etf_allocation` try 内：`if position < LOOKBACK or completed.empty: raise ValueError("Trading calendar has insufficient 60-session warmup")`（:272）**被 try/except 捕获写入 warnings**；stdout `## 建议：数据受阻` warnings 含该 bullet；exit1 partial；effects 无 error；**边界口径**同 allocation-calendar-short（可见 warnings + 行执行；可剔除 1 条）。
- **11.** `error:src/qagent/paper.py#_decimal:raise ValueError("Expected a finite number")~2` ← `cli:paper-create-nan-cash`
  - cli:paper-create-nan-cash（argv=['paper', 'create', '--start', '2026-04-20', '--end', '2026-04-24', '--initial-cash', 'nan']，exit 1；stderr=`错误: Expected a finite number`；stdout 空；.effects 仅 ValueError）；触发输入：argv=paper create … --initial-cash nan（argparse float 接受 nan；`Decimal(str(nan))`=Decimal('NaN')，is_finite False）；paper.py:58-68 `_decimal`：`:60` bool 分支、`:64` Decimal 异常 from None、`:66` `if not result.is_finite(): raise ValueError("Expected a finite number")`（第三个同名 raise → evidence 后缀 `~2`；nan 命中此条）；create_session 的 cash 校验调用；CLI stderr `错误: Expected a finite number`；其余两条（bool/转换异常）CLI float 不可达，已归 B8。
- **12.** `export:src/qagent/data.py#get_news` ← `cli:ask-news`
  - cli:ask-news（exit0，stderr 空；stdout 报告成功；.effects 含工具 `get_news` 调用/结果）；触发输入：scripted tool_call `get_news {"keyword":"510300","days":7,"limit":5}` 与 `get_news {}`（keyword+global 两次）；fixture news 4 行（含 future warning）；agent.py:255 dispatch `get_news` 分支 → data.get_news（data.py:201-227）；exit0；tool results 入上下文，stdout 报告完成；effects 记录两次工具调用与结果。其它被触达的 export（get_quotes/get_etf_allocation/get_history/get_calendar/render_report 等）已 bound/matched，不重复绑/不新增 id。
- **13.** `export:src/qagent/data.py#get_disclosures` ← `cli:ask-disclosures`
  - cli:ask-disclosures（exit0，stderr 空；stdout 报告成功；.effects 含工具 `get_disclosures` 调用/结果）；触发输入：scripted tool_call `get_disclosures {"symbol":"510300","kind":"company","start":"2026-09-01","end":"2026-09-21","limit":5}` 与 `kind="fund"`；fixture disclosures/fund_disclosures；agent.py:255 dispatch → data.get_disclosures（data.py:354-376）；company+fund 两分支均执行并返回；exit0。其它被触达的 export（get_quotes/get_etf_allocation/get_history/get_calendar/render_report 等）已 bound/matched，不重复绑/不新增 id。
- **14.** `export:src/qagent/data.py#get_research_reports` ← `cli:ask-reports`
  - cli:ask-reports（exit0，stderr 空；stdout 报告成功；.effects 含工具 `get_research_reports` 调用/结果）；触发输入：scripted tool_call `get_research_reports {"symbol":"510300","limit":5}`；fixture reports；agent.py:255 dispatch → data.get_research_reports（data.py:~378-383）；exit0。其它被触达的 export（get_quotes/get_etf_allocation/get_history/get_calendar/render_report 等）已 bound/matched，不重复绑/不新增 id。
- **15.** `export:src/qagent/data.py#screen_etfs` ← `cli:ask-screen-etfs`
  - cli:ask-screen-etfs（exit0，stderr 空；stdout 报告成功；.effects 含工具 `screen_etfs` 调用/结果）；触发输入：scripted tool_call `screen_etfs {"limit":3}`；fixture calendar/history/quotes（固定 10 ETF 池 60 日周轮动）；agent.py:255 dispatch → data.screen_etfs（data.py:319-352）→ get_etf_allocation 共用策略；exit0；stdout 报告。其它被触达的 export（get_quotes/get_etf_allocation/get_history/get_calendar/render_report 等）已 bound/matched，不重复绑/不新增 id。

### 18.3 边界判断（allocation 两例 / paper nan cash / 其它）

- **allocation 两例（可绑，已并入；边界口径）**：`get_etf_allocation` 的 try（data.py:255 起）内 :265/:272 两个 `raise ValueError(...)` 确实执行，但被 except 捕获并写入 `warnings`（不向上抛；effects 无 error；stderr 空；exit1 partial，`## 建议：数据受阻`）。文案在 stdout warnings 明确可见（`- Trading calendar must cover the previous and next weekly execution dates` / `- Trading calendar has insufficient 60-session warmup`），按“**行执行 + 文案可见**”口径绑定（两 case refs 各 1 条）；**若审阅只认异常上抛/非 warnings 路径，可剔除这 2 条**：N=13 → verify 409/415、sim9 161（error 153 + export 7 + env 1）。
- **paper `_decimal` 三条**：`paper-create-nan-cash` 命中第三处 :66（`not result.is_finite()`，evidence `~2`）；`:60` bool 分支（argparse float 不产生 bool）与 `:64` from None（`Decimal(str(float))` 对任何 CLI float——有限/±inf/nan——均可转换，不抛 ValueError/InvalidOperation）CLI 不可达 → **B8**（残余草案）。
- **`get_calendar` 两条**：均在 `data.get_calendar` 自身（:418-420 empty → unavailable；:421-425 duplicates/nans → Invalid trading calendar），非 strategy.validate_calendar；backtest 调 get_calendar 直接 stderr。
- **data 四 export**：`get_quotes`/`get_etf_allocation`/`get_history`/`get_calendar`/`render_report` 等被顺带触达的 export 已 bound/matched，不重复绑；`ask-screen-etfs` 内部走 `screen_etfs` 策略（非 `get_etf_allocation` export 调用），不另绑。

### 18.4 F/G 结论与后续归类（已同步残余草案）

- **`episode._validate_decision: Decision must be finite JSON within 30000 bytes`：工具路径不可达 → B**。`run_research` 在分发前检查 `len(tool.function.arguments)>16000`（agent.py:885-886 `工具参数过长`）；要构造 30000 字节的合法 decision 必先超过 16000 字节工具参数预算，故 scripted tool_call 永远到不了 super-30000 raise；仅直接内部调用可触发。残余草案从 A2 移至 B1（`_validate_decision` schema/预算遮蔽组）。
- **`streamed_message` 4 条：需流式 fixture 协议对齐 → C（C7；不建议本轮录）**。Python `FakeStream` 消费 `stream.chunks` 并在 `streamed_message` 校验 finish_reason/缺 id/预算/上下文；Rust `ScriptedModelClient::streamed_message` 只回放预烘焙 `events`+`message`、不做 chunk 组装校验；且 Python 流事件发射有 0.05s 节流，改成 Rust 组装会影响既有 `episode-run-stream-fixture` 确定性。对齐需改 Rust fixture 流式协议 + 重设计流事件确定性；本轮不录，残余草案标为“需流式 fixture 协议对齐（可选 waive 或延后）”，不作低成本 A2。
- **`paper.create_session: Invalid paper session parameters`：需 Rust fixture 支持 → C（C8；待定）**。Python 下异常 calendar fixture `[{"x":1}]` 使 `pd.to_datetime` 抛 TypeError → create_session `except (TypeError, OverflowError)` → 该 wrapper；但 Rust `Fixture::from_value` 的 `calendar` 只接受日期字符串列表，会在 fixture 加载层先报错 → 需扩展 Rust fixture 才能复现；残余草案由 A2 移至 C8（不算 B 的内部不可达，标注待定：可改 fixture 支持或 waive）。
- **`memory._snapshot`**：真正残余仅 **1 条**（`会话摘要格式无效，已从运行原文恢复`）；`会话状态格式无效` 已由 `memory-export-bad-snapshot` 绑定（batch 前）。**现有 seed 可触发方案**：`rust/app/tests/make_memory_fixtures.py` 已生成 `run-mem-bad-summary`（:222-226，`bad["summary"]["compacted_turns"]=True`，即 `type(...) is not int` → summary 校验失败），且在共享 qhome 中（多份 effects DB 可见）；**无需新 seed/新 fixture，只需新增 1 个 case** `memory-export-bad-summary`：args `["memory","export","run-mem-bad-summary"]`、env 同 `memory-export-bad-snapshot`（`QAGENT_APP_FIXTURE=app-fixture.json`、`QAGENT_CONFIG=rust/missing-config.json`、`QAGENT_HOME=../qhome`）、fs.base 复用该 `.in`、exit1，stderr 应为 `错误: 会话摘要格式无效，已从运行原文恢复`（`_snapshot` memory.py:85-97；state 合法但 summary.compacted_turns=True 非 int）。保留 **A2**（第 11 批低成本；无需 B/C）。
- **`paper_data` 6 条（内层 `_parse_history`/`get_tencent_history`）：归 C（C9；边界，不硬绑）**。`paper.create_session` 的 provider 调用在 try/except 内，异常被 `except Exception` 换成 `{symbol}: paper history unavailable, incomplete, or invalid` wrapper（与 `episode-create-hfq-history` 同理）；内层文案不出现在 stdout/stderr/effects（仅 wrapper 可见）；按“源码 raise 执行但消息被 wrapper 隐藏”归 C/边界；若要可见需宽口径或改 wrapper（不建议为绑定改源码）。`Require start <= end and hfq research prices`（paper_data）仍 B（create_session 已先校验日期顺序，仅直接调用可达）。

### 18.5 验证（`%TEMP%\oblig-bind-verify10\repo`，253 cases，256→271 bindings）
| 项目 | 旧 256 bindings（副本 baseline） | +第十批 15 后 |
|---|---:|---:|
| uncovered | **422** | **407** |
| family blockers | 6 | 6 |
| block `app lift` | **428** | **413** |
| validation error | 0 | **0** |
| removed | — | **15（恰为新 id 集合：11 error + 4 export）** |
| new uncovered | — | **0** |

- 命令：副本（253 cases、evidence cli_cases=253/entries 744）→ 复制 256 proposed 为 active → check=422/428 → 加第十批 15 条后 check=407/413；exit 1；无 validation error；差集恰为 15 个新 id；new 0；271 条全部被接受（0 强化）。
### 18.6 第九次全批准模拟（253 cases；271 bindings）

在全新副本 `%TEMP%\oblig-full-sim9\repo`（253 cases，271 bindings）执行 271 bindings → 248 waive（39 组，§1–§4 exact ids）→ 6 family attest（ADRs 009–053）：
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，253 证据） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（271 bindings，未 waive） | **407** | 6 | **413** | 0 | 0 | error 217 + export 165 + flag 16 + env 9；较 sim8 −15 |
| ① 248 条 waive 后 | **159** | 6 | **165** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **159** | **0** | **159** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `--check --json`：**uncovered 159（error-path 151 + export 7 + env 1）**、families []、waived 248、attested 6、wildcards 0、fallbacks 0、notes []；exit 1，文本 `Standing …: 159 block app lift`。
- 账目：**744 = matched 66 + bound 271 + waived 248 + uncovered 159**；较 sim8（174）**−15**；env waiver → **158**；剔除 allocation 两条 warnings 边界 → **161**（verify 409/415）；worker 边界剔除 → **160**；import2 绑定 → **157**。
- 残余 159：error 151 分模块 = episode 48、agent 19、paper 13、store 13、data 12、materials 12、episode_runtime 9、paper_data 7、strategy 6、cli 4、planning 4、memory 3、backtest 1（expert 0/trajectory 0；较 sim8：episode 50→48（2 opportunity 关）、agent 19 不变、paper 14→13（nan cash 关）、data 19→12（7 条：2 history+2 calendar+1 allocation×2+1 quotes transport）、cli 5→4（position 关）、backtest 1 不变）；export 7 = agent 3（compress_memory/definition/text_schema）+ memory 2（apply_summary/fallback_summary）+ episode 1（set_episode_opportunity）+ store 1（Store.get_snapshot）；env 1=`env:QAGENT_KNOWLEDGE_DIR`。
- 探针：`command:runs`/`#ask` 已关闭 id waive → exit 2 `nothing to waive: … has a recorded case`；39 组 waive 全 exit 0、0 skipped、0 refused；attest 6/6 exit 0。
### 18.7 残余与风险

- 本批后剩余 159；`OBLIGATIONS-RESIDUAL-DRAFT.md` 已同步新基线 **159 = A34（A2 24 + A3 10）+ B101 + C24**（第 10 批关 15：4 C4 export + 11 A2 error；F/G 重分类：Decision finite A2→B1、streamed4 A2→C7、Invalid params A2→C8、paper_data6 A2/A3→C9、paper `_decimal` 余 2 A2→B8；memory `_snapshot` 留 A2 待第 11 批；分配两例已在关闭项内）。地板估算更新。
- 风险：253 cases Python 全量 replay 进行中、Rust 待跑；allocation 两例为 warnings 捕获边界（可剔除 → 161）；streamed4/Invalid params/paper_data 需 fixture/宽口径或 waive（C7/C8/C9）；memory summary 可低成本第 11 批关闭；`QAGENT_KNOWLEDGE_DIR` waiver →158；attest 指纹随 ledger 变化须最后执行；真实仓库无 active decisions。
## 19. 第十一批绑定扩展（2026-12-23；260-case 快照；新增 7 error；0 export / 0 强化）

**状态**：`rust/obligations-bindings.proposed.toml` 由 271 → **278 条**（+7 error，proposed，仍未激活）；真实仓库无 active bindings/decisions，未 waive/attest、未改源码/case、未在真实仓库 `--evidence --write`（lead 已刷新真实证据 260/744；260 副本基线 407/413）。本批 7 个新 case 全部核对：**3 个低成本 error**（memory 摘要格式、episode 先调查、交易须引用指标）+ **4 个 streamed_message error**（Rust chunks 对齐后首次可录：截断/缺 tool id/工具预算/上下文预算）；0 export、0 强化；无其它额外真实触达。

### 19.1 7 个新 case 逐条归属
| # | 新 case | 输出/证据 | obligation | 处理 |
|---:|---|---|---|---|
| 1 | `memory-export-bad-summary` | exit1；stderr `错误: 会话摘要格式无效，已从运行原文恢复`；stdout 空；effects 无 error 项（seed 数据）；共享 qhome seed `run-mem-bad-summary`（make_memory_fixtures.py:222-226：state 合法、`summary.compacted_turns=True` bool 非 int；无需新 seed/fixture） | `memory._snapshot:raise ValueError("会话摘要格式无效，已从运行原文恢复")`（memory.py:95；`type(compacted_turns) is not int` 分支） | **新增 error** |
| 2 | `episode-run-decide-without-research` | exit1 partial；stderr 空；stdout `本轮未执行新决策，保留调查和失败，停止自动推进。`；effects tool event result.error=`先实际调查材料并取得当时指标，再提交决策`（fresh episode 首调 `episode_decide`；schema 合法；无 search/analyze） | `episode_runtime.dispatch_episode`（episode_runtime.py:168；检查在 `trajectory.validate_decision` :171 之前） | **新增 error** |
| 3 | `episode-run-trade-without-metrics` | exit1 partial；stderr 空；stdout 同上；effects result.error=`交易须引用实际取得的行情指标`（tool_calls: observe→search→analyze→decide；buy、target_weight>0、evidence_ids 2 个有效来源、metric_refs=[]） | `dispatch_episode`（episode_runtime.py:177；过 schema→trajectory→首次买入证据≥2 后触发） | **新增 error** |
| 4 | `episode-run-stream-truncated` | exit1 partial；stderr 空；stdout `本轮未执行新决策…`；effects 无 tool error；DB run row `result.report` `## 运行缺口` bullet `- 模型输出未完整结束（截断或连接中断），草稿未发布`（转储出现 2 次）；chunks-only：content chunks、`finish_reason` 始终 null、无 usage（`token_usage=[]`） | `agent.py#streamed_message:raise ValueError("模型输出未完整结束（截断或连接中断），草稿未发布")`（agent.py:425） | **新增 error**（streamed 证据在 effects run report，不在 tool event） |
| 5 | `episode-run-stream-missing-tool-id` | 同上 stdout/exit；effects run report `## 运行缺口` bullet `- 模型工具调用缺少 ID 或名称`；chunks-only tool_call `index=0, id="", function.name="episode_observe"`、finish_reason=tool_calls | `streamed_message:raise ValueError("模型工具调用缺少 ID 或名称")`（agent.py:432；流完整结束后逐个校验 id/name） | **新增 error** |
| 6 | `episode-run-stream-tool-budget` | 同上 stdout/exit；effects run report `## 运行缺口` bullet `- 模型工具请求超过预算`；chunks-only 单次流式 tool_call 的 arguments 累积 >16000 字符 | `streamed_message:raise ValueError("模型工具请求超过预算")`（agent.py:412；`len(arguments)>16000 or len(tools)>MAX_TOOL_CALLS`） | **新增 error** |
| 7 | `episode-run-stream-context-budget` | 同上 stdout/exit；effects run report `## 运行缺口` bullet `- 模型输出超过上下文预算`；chunks-only content 累积 > MAX_CONTEXT（约 16 万字节 fixture） | `streamed_message:raise ValueError("模型输出超过上下文预算")`（agent.py:414；`len(content)+len(reasoning) > MAX_CONTEXT`） | **新增 error** |

**合计**：7 个新 id = 7 error；0 export；0 强化。**streamed 证据位置**：4 条均无 tool event / 无 `"error"` 字段；错误文案出现在 effects 转储的 DB run row `report` 的 `## 运行缺口` 部分（每案出现 2 次：run row report 及其它转储字段），`status=partial`、`token_usage=[]`（chunks-only、无 usage）；stdout 仅 `本轮未执行新决策，保留调查和失败，停止自动推进。`；stderr 空；exit1。

### 19.2 新增 7 条（reason 详见 TOML §19）

- **1.** `error:src/qagent/memory.py#_snapshot:raise ValueError("会话摘要格式无效，已从运行原文恢复")` ← `cli:memory-export-bad-summary`
  - cli:memory-export-bad-summary（argv=['memory', 'export', 'run-mem-bad-summary']，exit 1；stderr=`错误: 会话摘要格式无效，已从运行原文恢复`；stdout 空；.effects 无 error 项（seed 已有数据））；触发输入：argv=`memory export run-mem-bad-summary`；共享 qhome seed `run-mem-bad-summary`（make_memory_fixtures.py:222-226：state 合法，`summary.compacted_turns=True` bool 非 int；seed 已有，无需新 fixture）；memory.py:85-97 `_snapshot`：state 校验（schema_version=1/session_id/state._valid_state/recent_turns list）通过后，summary 校验 `not isinstance(summary,dict) or not isinstance(summary.get('text'),str) or len(text)>SUMMARY_LIMIT or type(summary.get('compacted_turns')) is not int or compacted_turns<0` → :95 `raise ValueError("会话摘要格式无效，已从运行原文恢复")`；memory export → export_memory → _snapshot；CLI stderr；**对应复核 A2 计划**：现有 seed 直接触发，无需新增 seed/改 fixture。
- **2.** `error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("先实际调查材料并取得当时指标，再提交决策")` ← `cli:episode-run-decide-without-research`
  - cli:episode-run-decide-without-research（argv=['episode', 'run', 'e2000000000000000000000000000002', '--steps', '1']，exit 1（partial）；stderr 空；stdout `本轮未执行新决策，保留调查和失败，停止自动推进。`；.effects tool event result.error=`先实际调查材料并取得当时指标，再提交决策`（运行缺口亦见））；触发输入：`episode run e7…007 --steps 1`；fresh episode 首个 tool_call `episode_decide`（schema 合法 decision；evidence_ids/metric_refs 允许空数组）；episode_runtime.py:166-168 `dispatch_episode`：`if not context['analysis_seen'] or not context['search_seen']: raise ValueError("先实际调查材料并取得当时指标，再提交决策")`（:168）；检查在 `trajectory.validate_decision`（:171）之前，schema 已先通过；run_research 捕获 → failures + partial；effects tool event result.error 同文案；stdout `本轮未执行新决策…`。
- **3.** `error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("交易须引用实际取得的行情指标")` ← `cli:episode-run-trade-without-metrics`
  - cli:episode-run-trade-without-metrics（argv=['episode', 'run', 'e2000000000000000000000000000002', '--steps', '1']，exit 1（partial）；stderr 空；stdout `本轮未执行新决策，保留调查和失败，停止自动推进。`；.effects tool event result.error=`交易须引用实际取得的行情指标`（运行缺口亦见））；触发输入：`episode run e7…007 --steps 1`；tool_calls 顺序 `episode_observe`→`episode_search`→`episode_analyze`→`episode_decide`（buy、target_weight>0、evidence_ids 取 2 个本轮有效 source、metric_refs=[]）；episode_runtime.py:176-177 `dispatch_episode`：search/analyze 使 search_seen/analysis_seen；schema→trajectory.validate_decision（metric_refs=[] 允许；evidence_ids ⊆ 已读来源）→ :175 首次买入 evidence_ids≥2 → :177 `if decision['action'] in ('buy','increase','reduce','sell') and not decision['metric_refs']: raise ValueError("交易须引用实际取得的行情指标")`；episode._validate_decision 在 decide_episode 内（更晚）；run_research 捕获 → partial exit1；effects result.error 同文案。
- **4.** `error:src/qagent/agent.py#streamed_message:raise ValueError("模型输出未完整结束（截断或连接中断），草稿未发布")` ← `cli:episode-run-stream-truncated`
  - cli:episode-run-stream-truncated（argv=['episode', 'run', 'e2000000000000000000000000000002', '--steps', '1', '--stream']，exit 1（partial）；stderr 空；stdout `本轮未执行新决策，保留调查和失败，停止自动推进。`；.effects 无 tool error/`"error"` 字段；DB run row 的 `result.report` 含 `## 运行缺口` bullet `- 模型输出未完整结束（截断或连接中断），草稿未发布`（effects 转储中出现 2 次），`status=partial`、`token_usage=[]`（chunks-only fixture、无 usage））；触发输入：chunks-only model_responses：content chunks `第 1 个时点`+`的研究与决策`，`finish_reason` 始终 null（无 usage chunk）→ 流结束 finish=None；agent.py:395-425 `streamed_message`：循环消费 chunks 后 `finish = choice.finish_reason or finish` 仍 None；`if finish not in ('stop','tool_calls'): raise ValueError("模型输出未完整结束（截断或连接中断），草稿未发布")`（:425）；run_research 捕获 → failures；run partial；无 tool_calls；**证据位置**：不是 tool event，而是 effects DB run row 的 `report` `## 运行缺口` bullet（effects 转储出现 2 次）。
- **5.** `error:src/qagent/agent.py#streamed_message:raise ValueError("模型工具调用缺少 ID 或名称")` ← `cli:episode-run-stream-missing-tool-id`
  - cli:episode-run-stream-missing-tool-id（argv=['episode', 'run', 'e2000000000000000000000000000002', '--steps', '1', '--stream']，exit 1（partial）；stderr 空；stdout `本轮未执行新决策，保留调查和失败，停止自动推进。`；.effects 无 tool error/`"error"` 字段；DB run row 的 `result.report` 含 `## 运行缺口` bullet `- 模型工具调用缺少 ID 或名称`（effects 转储中出现 2 次），`status=partial`、`token_usage=[]`（chunks-only fixture、无 usage））；触发输入：chunks-only fixture：tool_call chunk `index=0, id="", function.name="episode_observe"`（缺 id；name 有）；finish_reason=tool_calls；agent.py:429-432：流完整结束后逐个 tool `if not tool['id'] or not tool['name']: raise ValueError("模型工具调用缺少 ID 或名称")`（:432）；Run partial；无 tool 真正执行；证据在 effects run row report `## 运行缺口` bullet。
- **6.** `error:src/qagent/agent.py#streamed_message:raise ValueError("模型工具请求超过预算")` ← `cli:episode-run-stream-tool-budget`
  - cli:episode-run-stream-tool-budget（argv=['episode', 'run', 'e2000000000000000000000000000002', '--steps', '1', '--stream']，exit 1（partial）；stderr 空；stdout `本轮未执行新决策，保留调查和失败，停止自动推进。`；.effects 无 tool error/`"error"` 字段；DB run row 的 `result.report` 含 `## 运行缺口` bullet `- 模型工具请求超过预算`（effects 转储中出现 2 次），`status=partial`、`token_usage=[]`（chunks-only fixture、无 usage））；触发输入：chunks-only fixture：单次流式 tool_call 的 arguments 累积超过 16000 字符（或 tool 数超过 MAX_TOOL_CALLS；本 fixture 为超长 arguments）；agent.py:407-412：`if len(target['arguments']) > 16000 or len(tools) > MAX_TOOL_CALLS: raise ValueError("模型工具请求超过预算")`（:412）；Run partial；无 tool 执行；证据在 effects run row report `## 运行缺口` bullet。
- **7.** `error:src/qagent/agent.py#streamed_message:raise ValueError("模型输出超过上下文预算")` ← `cli:episode-run-stream-context-budget`
  - cli:episode-run-stream-context-budget（argv=['episode', 'run', 'e2000000000000000000000000000002', '--steps', '1', '--stream']，exit 1（partial）；stderr 空；stdout `本轮未执行新决策，保留调查和失败，停止自动推进。`；.effects 无 tool error/`"error"` 字段；DB run row 的 `result.report` 含 `## 运行缺口` bullet `- 模型输出超过上下文预算`（effects 转储中出现 2 次），`status=partial`、`token_usage=[]`（chunks-only fixture、无 usage））；触发输入：chunks-only fixture：content 累积大量 `字` 字符，`len(content)+len(reasoning) > MAX_CONTEXT`；agent.py:413-414：`if len(content)+len(reasoning) > MAX_CONTEXT: raise ValueError("模型输出超过上下文预算")`（:414）；Run partial；无 tool 执行；证据在 effects run row report `## 运行缺口` bullet。

### 19.3 边界/复核状态同步

- **C7 流式已关闭**：`a77db5c` 后 Rust 消费 chunks 并校验 4 类 streamed 错误，Python/Rust 逐字节一致；4 个 chunks-only fixture（无 usage）已录为 `episode-run-stream-*`，C7 4 条 → 关闭（不再计入残余）。`streamed_message` 不再有未绑项。
- **A2 归零**：3 个第 11 批低成本 case 关闭 `memory._snapshot` 摘要格式、`先实际调查材料并取得当时指标，再提交决策`、`交易须引用实际取得的行情指标`；A2 23→0（其余 A2 项此前已复核/重分类）。
- **残余 152 = A10（A3 only）+ B112 + C30**：C7 4 关闭后 C 34→30（C1 6、C2 2、C3 2、C5 1、C6 2、C8 1、C9 6、C10 10）；A 13→10（A2 3 关闭、A3 10 不变）；B112 不变。
- **第 11 批后地板**：A 全关（10）→ **142 = B112 + C30**；B 全 waive → **C30**；C 按推荐处理/waive（C1 6/C2 2/C3 2/C5 1/C6 2/C8 1/C9 6/C10 10）→ 下界≈**112**（仅 B112），保守 **112–142**；若 C8+C9+C10 暂缓（17）→ 约 **129–142**；无 C7 项。
- **边界变体**：主口径 **152**；env waiver → **151**；worker 边界剔除 → **153**；allocation 严格剔除（batch10 两 warnings）→ **154**；import2 绑定 → **150**；第 9/10 批口径的 188/190→172/174 历史对照见残余草案。

### 19.4 验证（`%TEMP%\oblig-bind-verify11\repo`，260 cases，271→278 bindings）
| 项目 | 旧 271 bindings（副本 baseline） | +第十一批 7 后 |
|---|---:|---:|
| uncovered | **407** | **400** |
| family blockers | 6 | 6 |
| block `app lift` | **413** | **406** |
| validation error | 0 | **0** |
| removed | — | **7（恰为新 id 集合：7 error）** |
| new uncovered | — | **0** |

- 命令：副本（260 cases、evidence cli_cases=260/entries 744）→ 复制 271 proposed 为 active → check=407/413 → 加第十一批 7 条后 check=400/406；exit 1；无 validation error；差集恰为 7 个新 id；new 0；278 条全部被接受。
### 19.5 第十次全批准模拟（260 cases；278 bindings）

在全新副本 `%TEMP%\oblig-full-sim10\repo`（260 cases，278 bindings）执行 278 bindings → 248 waive（39 组，§1–§4 exact ids）→ 6 family attest（ADRs 009–053）：
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，260 证据） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（278 bindings，未 waive） | **400** | 6 | **406** | 0 | 0 | error 210 + export 165 + flag 16 + env 9；较 sim9 −7 |
| ① 248 条 waive 后 | **152** | 6 | **158** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **152** | **0** | **152** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `--check --json`：**uncovered 152（error-path 144 + export 7 + env 1）**、families []、waived 248、attested 6、wildcards 0、fallbacks 0、notes []；exit 1，文本 `Standing …: 152 block app lift`。
- 账目：**744 = matched 66 + bound 278 + waived 248 + uncovered 152**；较 sim9（159）**−7**；env waiver → **151**；worker 边界剔除 → **153**；allocation 严格剔除 → **154**；import2 绑定 → **150**。
- 残余 152：error 144 分模块 = episode 48、agent 15、paper 13、store 13、data 12、materials 12、episode_runtime 7、paper_data 7、strategy 6、cli 4、planning 4、memory 2、backtest 1（expert 0/trajectory 0；较 sim9：episode_runtime 9→7（2 dispatch 关）、agent 19→15（4 streamed 关）、memory 3→2（summary 关））；export 7 = agent 3（compress_memory/definition/text_schema）+ memory 2（apply_summary/fallback_summary）+ episode 1（set_episode_opportunity）+ store 1（Store.get_snapshot）；env 1=`env:QAGENT_KNOWLEDGE_DIR`。
- 探针：`command:runs`/`#ask` 已关闭 id waive → exit 2 `nothing to waive: … has a recorded case`；39 组 waive 全 exit 0、0 skipped、0 refused；attest 6/6 exit 0。
### 19.6 残余与风险

- 本批后剩余 152 = A10（A3 only）+ B112 + C30；`OBLIGATIONS-RESIDUAL-DRAFT.md` 已同步（基线 152；A2 归零；C7 关闭；159→152 对应：关 A2 3 + C7 4；C 30 = C1 6/C2 2/C3 2/C5 1/C6 2/C8 1/C9 6/C10 10）。
- 后续（第 12 批/决策）：A3 10（opportunity 大 JSON argv 限制、`_review`、decide attempt/stale 2、paper _target、step_session 2、run_research budget、cli 来源包、review_projection）；B112（内部/不可达/遮蔽/远程/TUI/Feishu/存储防御/argparse/schema 前置）；C30（C1 overflow 6、C2 import 2、C3 无调用者 2、C5 env 1、C6 chat 2、C8 invalid params 1、C9 paper_data 6、C10 materials 10）。地板：A 全关 10 → 142=B112+C30；B waive → C30；推荐下界≈112，保守 112–142。
- 风险：260 cases 的 Python 全量 replay 进行中、Rust 待跑；streamed 4 条依赖 `a77db5c` 的 chunks 对齐（fixture 无 usage，`token_usage=[]`；证据在 effects run report 而非 tool event）；C8/C9/C10 需 Rust fixture/wrapper/宽口径/fetch seam 或 waive；`QAGENT_KNOWLEDGE_DIR` waiver →151；worker/allocation/import2 边界影响 153/154/150；attest 指纹随 ledger 变化须最后执行；真实仓库无 active decisions。
## 20. 第十二批绑定扩展（2026-12-23；264-case 快照；新增 4 error；0 export / 0 强化）

**状态**：`rust/obligations-bindings.proposed.toml` 由 278 → **282 条**（+4 error，proposed，仍未激活）；真实仓库无 active bindings/decisions，未 waive/attest、未改源码/case、未在真实仓库 `--evidence --write`（lead 已刷新真实证据 264/744；264 副本基线 400/406）。本批 4 个新 case 全部核对，对应此前 A3 的 4 条：`cli.main 来源包超过大小上限`、`episode._opportunity bounded finite JSON`、`paper.step_session audit attempt limit`、`paper._target no observable weekly signal`；0 export/0 强化；无其它额外真实触达。

### 20.1 4 个新 case 逐条归属
| # | 新 case | 输出/证据 | obligation | 处理 |
|---:|---|---|---|---|
| 1 | `episode-create-packet-too-large` | exit1；stderr `错误: 来源包超过大小上限`；stdout 空；effects 无 error（仅 DB 元信息，`store.create_run` 之前失败、无 run）；packet 2,000,001 字节（>2,000,000） | `cli.main:raise ValueError("来源包超过大小上限")`（cli.py:238） | **新增 error**（A3 复核项已关） |
| 2 | `episode-create-opportunity-too-large` | exit1；stderr `错误: Opportunity must be bounded finite JSON`；stdout 空；effects ValueError（failed `episode_create` run）；`--event` 29,899 字符 → opportunity JSON 30,001 字节 | `episode._opportunity:raise ValueError("Opportunity must be bounded finite JSON")`（episode.py:193） | **新增 error**（A3 复核项已关；实测 argv/fixture 可行，复核时 argv 顾虑消除） |
| 3 | `paper-run-attempt-limit` | exit1 partial；stderr 空；stdout partial JSON（`errors`: `Agent did not advance the paper account; stopped without inventing a decision.`；`attempt_count: 2500`）；effects tool event（`paper_step`）result.error=`Paper session audit attempt limit reached`；seed trajectory=2500 个 `{}` | `paper.step_session:raise ValueError("Paper session audit attempt limit reached")`（paper.py:443；MAX_ATTEMPTS=2500；`_load` 允许 len==2500） | **新增 error**（A3 复核项已关） |
| 4 | `paper-run-no-weekly-signal` | exit1；stderr `错误: Paper session has no observable weekly signal`；stdout 空；effects 无 error（无 run）；seed calendar 同周 3 天 + 重算 snapshot_id | `paper._target:raise ValueError("Paper session has no observable weekly signal")`（paper.py:276） | **新增 error**（A3 复核项已关） |

**合计**：4 个新 id = 4 error；0 export/0 强化。

### 20.2 新增 4 条（reason 详见 TOML §20）

- **1.** `error:src/qagent/cli.py#main:raise ValueError("来源包超过大小上限")` ← `cli:episode-create-packet-too-large`
  - cli:episode-create-packet-too-large（argv=['episode', 'create', '--start', '2026-04-13', '--end', '2026-04-17', '--source', 'akshare', '--event', '合成事件线索', '--hypothesis', '合成待验证假设', '--source-packet', 'big-packet.json']，exit 1；stderr=`错误: 来源包超过大小上限`；stdout 空；.effects 无 error（未创建 run / effects 仅 DB 元信息））；触发输入：argv=episode create … --source-packet <file>；packet 文件 2,000,001 字节（>2,000,000 上限）；cli.py:238 `if packet.stat().st_size > 2_000_000: raise ValueError("来源包超过大小上限")`（在 store.create_run 之前；无 run 创建、effects 仅 DB 元信息）；CLI stderr `错误:`；对应复核 A3 项 `cli.main 来源包`（已关）。
- **2.** `error:src/qagent/episode.py#_opportunity:raise ValueError("Opportunity must be bounded finite JSON") ` ← `cli:episode-create-opportunity-too-large`
  - cli:episode-create-opportunity-too-large（argv=['episode', 'create', '--start', '2026-04-13', '--end', '2026-04-17', '--source', 'akshare', '--event', 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa', '--hypothesis', '合成待验证假设']，exit 1；stderr=`错误: Opportunity must be bounded finite JSON`；stdout 空；.effects ValueError（failed `episode_create` run））；触发输入：argv=episode create ... --event <29,899 字符> --hypothesis …；创建 opportunity 后 `json.dumps` 约 30,001 字节（>30000）；episode.py:178-193 `_opportunity`：event/hypothesis 非空后 `try: if len(json.dumps(value, ensure_ascii=False, allow_nan=False).encode("utf-8")) > 30000: raise ValueError` / `except (TypeError, ValueError): raise ValueError("Opportunity must be bounded finite JSON") from None`（:193）；create_episode 调 `_opportunity`；CLI stderr；failed `episode_create` run；对应复核 A3 项 opportunity 大 JSON（已关）；**说明**：`--event` ~30k 字符在 Windows argv 下本 case 已成功录制/执行（真实 fixture 参数文件驱动），故复核时的 argv 顾虑已由实测消除。
- **3.** `error:src/qagent/paper.py#step_session:raise ValueError("Paper session audit attempt limit reached"` ← `cli:paper-run-attempt-limit`
  - cli:paper-run-attempt-limit（argv=['paper', 'run', '0a000000000000000000000000000001', '--steps', '1']，exit 1（partial）；stderr 空；stdout partial JSON（`errors`: `Agent did not advance the paper account; stopped without inventing a decision.`、`attempt_count: 2500`）；.effects tool event（paper_step）result.error=`Paper session audit attempt limit reached`）；触发输入：`paper run 0a…001 --steps 1`；seed `trajectory`=2500 个 `{}`（MAX_ATTEMPTS=2500）；scripted paper_step；`_load` 允许 len(trajectory)==2500；paper.py:438-443 `step_session`：加锁加载 state 后 `if len(state["trajectory"]) >= MAX_ATTEMPTS: raise ValueError("Paper session audit attempt limit reached")`（:443）；dispatch/agent 捕获 → failures；run partial；无 attempt 追加；stdout errors `Agent did not advance the paper account; stopped without inventing a decision.`；effects tool event paper_step result.error 同文案 + paper_observe 调用。
- **4.** `error:src/qagent/paper.py#_target:raise ValueError("Paper session has no observable weekly sig` ← `cli:paper-run-no-weekly-signal`
  - cli:paper-run-no-weekly-signal（argv=['paper', 'run', '0a000000000000000000000000000001', '--steps', '1']，exit 1；stderr=`错误: Paper session has no observable weekly signal`；stdout 空；.effects 无 error（未创建 run / effects 仅 DB 元信息））；触发输入：`paper run 0a…001 --steps 1`；seed calendar 同周仅 3 天并重算 snapshot_id（无 prior/可观测 weekly signal）；paper.py:269-276 `_target(state, observed, execution)`：`if not prior ...: raise ValueError("Paper session has no observable weekly signal")`（:276）；paper run 路径在状态观察/目标计算阶段抛出（失败于创建 run 前；effects 仅 DB 元信息）；CLI stderr `错误:`；对应复核 A3 项 `paper._target`（已关）。

### 20.3 A3 余 6 条复核结论（只读；已并入残余 148）
| A3 项（第 11 批后 6 条） | 结论 | 归类 |
|---|---|---|
| `episode.decide_episode: Episode attempt limit reached` | **可达**：`_load` 仅拒 `len(attempts)>2500`（episode.py:108），seed `attempts`=2500 个 `{}` 通过；`decide_episode` :577 `if len(state["attempts"]) >= 2500: raise`（:578）；dispatch 经 observe→search→analyze→合法 decide 后由 episode.decide_episode 抛（tool error/run partial）。 | **A2**（第 13 批低成本；新 case `episode-run-attempt-limit`，seed 复制现有 episode seed + attempts 2500 `{}`、重算 snapshot_id） |
| `episode._review: Result and counterfactual review requires a completed episode` | **不可达**：`_review` 仅由 `review_episode`（episode_outcome，dispatch 仅 review phase 可调）与 `episode_trajectory` 的 `if completed`（episode.py:723）调用；review phase 由 make_context `initial.status==completed` 判定；active episode 不进入 `_review`。 | **B4**（内部/阶段守卫） |
| `episode.decide_episode: Stale episode observation…` | **不可达**：dispatch 传 `expected_as_of=context["as_of"]`（来自本轮 observe 初始观察）；单 CLI run 内 decide 前 state 不变（decide 后 steps 非空，research 先报“本轮决策已执行…”）；仅并发外部写者可触发，单进程/`_locked` 下无路径。 | **B4**（防御性并发守卫） |
| `paper.step_session: Paper session changed after observation…` | **不可达**：expected_as_of 来自本轮 paper observe 的 as_of；`step_session` 在 `_locked` 内重载 state 后比较（paper.py:447-452）；单 run 无并发写者，恒等。 | **B8**（防御性并发守卫） |
| `episode_runtime.review_projection: 完整复盘超出单轮上下文预算…` | **可造但成本中高**：`review_projection` 在 `json.dumps(projected)` >110,000 时抛（episode_runtime.py:232-233）；需 completed seed + steps 膨胀（`_load` 要求 len(steps)==cursor==len(execution_dates)、文件 ≤50MB、重算 snapshot_id；约 12–20 步×每步 ~10KB 决策/证据可过阈值）。 | **留 A3（第 13 批可选）**；新 case `episode-run-review-projection-over-budget`；若不做则 A3 或转 C/waive |
| `run_research: 实验预算耗尽` | **可达但高成本**：`experiments_used > MAX_EXPERIMENTS`（agent.py:883-884；MAX_EXPERIMENTS=12）需 >12 次 run_backtest 工具调用；可行但 effects/fixture 体积与耗时大。 | **留 A3（延后/高成本）**；本轮不做 |

- 另：`本轮只可复盘` 仍未绑、在 **B5**（review phase available_tools 仅 observe/outcome/submit_review，agent.py:704-706）。第 12 批 4 条关闭后，A3 10→6；复核后 **148 = A3（A2 1：attempt limit；A3 2：review_projection + run_research budget）+ B115（B4 8、B8 10；+3：_review、decide stale、paper step stale）+ C30**；A2 1、B115、C30。

### 20.4 验证（`%TEMP%\oblig-bind-verify12\repo`，264 cases，278→282 bindings）
| 项目 | 旧 278 bindings（副本 baseline） | +第十二批 4 后 |
|---|---:|---:|
| uncovered | **400** | **396** |
| family blockers | 6 | 6 |
| block `app lift` | **406** | **402** |
| validation error | 0 | **0** |
| removed | — | **4（恰为新 id 集合：4 error）** |
| new uncovered | — | **0** |

- 命令：副本（264 cases、evidence cli_cases=264/entries 744）→ 复制 278 proposed 为 active → check=400/406 → 加第十二批 4 条后 check=396/402；exit 1；无 validation error；差集恰为 4 个新 id；new 0；282 条全部被接受。
### 20.5 第十一次全批准模拟（264 cases；282 bindings）

在全新副本 `%TEMP%\oblig-full-sim11\repo`（264 cases，282 bindings）执行 282 bindings → 248 waive（39 组，§1–§4 exact ids）→ 6 family attest（ADRs 009–053）：
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，264 证据） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（282 bindings，未 waive） | **396** | 6 | **402** | 0 | 0 | error 206 + export 165 + flag 16 + env 9；较 sim10 −4 |
| ① 248 条 waive 后 | **148** | 6 | **154** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **148** | **0** | **148** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `--check --json`：**uncovered 148（error-path 140 + export 7 + env 1）**、families []、waived 248、attested 6、wildcards 0、fallbacks 0、notes []；exit 1，文本 `Standing …: 148 block app lift`。
- 账目：**744 = matched 66 + bound 282 + waived 248 + uncovered 148**；较 sim10（152）**−4**；env waiver → **147**；worker 边界剔除 → **149**；allocation 严格剔除 → **150**；import2 绑定 → **146**；第 13 批关 attempt limit → **147**；若同批关 review_projection → **146**。
- 残余 148：error 140 分模块 = episode 47、agent 15、store 13、data 12、materials 12、paper 11、episode_runtime 7、paper_data 7、strategy 6、planning 4、cli 3、memory 2、backtest 1（expert 0/trajectory 0；较 sim10：episode 48→47（attempt 仍余 1）、paper 13→11（attempt limit+_target 关）、cli 4→3（来源包关）、episode_runtime 7 不变、agent 15 不变）；export 7 = agent 3（compress_memory/definition/text_schema）+ memory 2（apply_summary/fallback_summary）+ episode 1（set_episode_opportunity）+ store 1（Store.get_snapshot）；env 1=`env:QAGENT_KNOWLEDGE_DIR`。
- 探针：`command:runs`/`#ask` 已关闭 id waive → exit 2 `nothing to waive: … has a recorded case`；39 组 waive 全 exit 0、0 skipped、0 refused；attest 6/6 exit 0。
### 20.6 残余与风险

- 本批后剩余 148 = A3（A2 1 + A3 2）+ B115 + C30；`OBLIGATIONS-RESIDUAL-DRAFT.md` 已同步（148 基线；A3 复核：attempt→A2；_review+decide stale→B4；paper step stale→B8；review_projection/experiment budget 留 A3；B4 8、B8 10；C30 不变）。
- 第 13 批建议：`episode-run-attempt-limit`（A2 1，低成本；seed attempts=2500 `{}` + observe/search/analyze/合法 decide）→ 147；可选 `episode-run-review-projection-over-budget`（A3 1，seed 膨胀 steps >110,000；成本中高）→ 146；其余为 C30 决策/waive 与 A3 experiment budget。
- 地板：A 全关（3）→ **145 = B115 + C30**；B 全 waive → **C30**；推荐处理下界≈**115**，保守 **115–145**；C8+C9+C10 暂缓（17）→ **132–145**。
- 风险：264 cases 的 Python 全量 replay 进行中、Rust 待跑（另有未提交 `pynum.rs`/`argparse.rs` Unicode Nd 映射，不影响 obligations 扫描，本回复未动）；`episode-create-opportunity-too-large` 依赖约 30k `--event` 参数（已实测录制成功）；C8/C9/C10 需 fixture/wrapper/宽口径/fetch seam；review_projection seed 膨胀需保持 `_load` 约束/snapshot_id；worker/allocation/import2/env 边界影响 149/150/146/147；attest 指纹随 ledger 变化须最后执行；真实仓库无 active decisions。
## 21. 第十三批绑定扩展（2026-12-23；266-case 快照；新增 2 error；0 export / 0 强化）

**状态**：`rust/obligations-bindings.proposed.toml` 由 282 → **284 条**（+2 error，proposed，仍未激活）；真实仓库无 active bindings/decisions，未 waive/attest、未改源码/case、未在真实仓库 `--evidence --write`（lead 已刷新真实证据 266/744；266 副本基线 396/402）。本批 2 个新 case 全部核对：`episode.decide_episode Episode attempt limit reached`、`episode_runtime.review_projection 完整复盘超出单轮上下文预算…`；0 export/0 强化；无其它额外真实触达。

### 21.1 2 个新 case 逐条归属
| # | 新 case | 输出/证据 | obligation | 处理 |
|---:|---|---|---|---|
| 1 | `episode-run-attempt-limit` | exit1 partial；stderr 空；stdout partial JSON 含 `本轮未执行新决策，保留调查和失败，停止自动推进。`；effects tool event（`episode_decide`）result.error=`Episode attempt limit reached`；tool_calls: observe→search→analyze→decide；seed `attempts`=2500 个 `{}`（`_load` 仅拒 >2500，放行；cursor=0、steps=0、execution_dates=5） | `episode.decide_episode:raise ValueError("Episode attempt limit reached")`（episode.py:577-578；在 expected_as_of 检查 :579 之前） | **新增 error**（对应 A2；第 13 批计划已关） |
| 2 | `episode-run-review-projection-over-budget` | exit1 partial；stderr 空；stdout 含 `结果与反事实复盘尚未完整保存。`；effects tool event（`episode_outcome`）result.error=`完整复盘超出单轮上下文预算，需要分段审阅；未截取成已完成复盘`；completed review seed（version=1、cursor=1=steps=execution_dates、snapshot_id 校验通过），`steps[0].evidence` `source_id="big-ev"` content=`"b"*110000`（无 facts）、`decision.evidence_ids=["big-ev"]`；base projection 6,744 → 116,987 字节 | `episode_runtime.review_projection:raise ValueError("完整复盘超出单轮上下文预算，需要分段审阅；未截取成已完成复盘")`（episode_runtime.py:232-233；cited_sources 收录 big-ev 完整 content :217-218） | **新增 error**（对应 A3；第 13 批可选已关） |

**合计**：2 个新 id = 2 error；0 export/0 强化。

### 21.2 新增 2 条（reason 详见 TOML §21）

- **1.** `error:src/qagent/episode.py#decide_episode:raise ValueError("Episode attempt limit reached")` ← `cli:episode-run-attempt-limit`
  - cli:episode-run-attempt-limit（argv=['episode', 'run', 'e2000000000000000000000000000002', '--steps', '1']，exit 1（partial）；stderr 空；stdout 含 `本轮未执行新决策，保留调查和失败，停止自动推进。`；.effects tool event result.error=`Episode attempt limit reached`）；触发输入：`episode run e7…007 --steps 1`；seed `attempts`=2500 个 `{}`（episode-seed.json；`_load` 仅拒 `len(attempts)>2500`，episode.py:108，2500 通过），cursor=0、steps=0、execution_dates=5；tool_calls 顺序 episode_observe→episode_search→episode_analyze→episode_decide（合法 schema decision）；episode.py:573-578 `decide_episode`：`state=_load(...)` 后 `if len(state["attempts"]) >= 2500: raise ValueError("Episode attempt limit reached")`（:577-578；在 expected_as_of 检查 :579 之前）；episode_runtime dispatch 经 schema→trajectory.validate_decision→首次买入证据/交易 metrics 检查后进入 decide_episode；agent 工具循环捕获记 failures → run partial；effects episode_decide result.error 同文案；无 attempt 追加；**对应 A2 第 13 批计划**（复核确认可达）。
- **2.** `error:src/qagent/episode_runtime.py#review_projection:raise ValueError("完整复盘超出单轮上下文预算，需要分段审阅；未截取成已完成复盘")` ← `cli:episode-run-review-projection-over-budget`
  - cli:episode-run-review-projection-over-budget（argv=['episode', 'run', 'e4000000000000000000000000000004', '--steps', '1']，exit 1（partial）；stderr 空；stdout 含 `结果与反事实复盘尚未完整保存。`；.effects tool event result.error=`完整复盘超出单轮上下文预算，需要分段审阅；未截取成已完成复盘`）；触发输入：`episode run e7…007 --steps 1`；completed review seed（version=1、cursor=1=steps 长度=execution_dates 长度、snapshot_id 校验通过）；`steps[0].evidence` 含 `source_id="big-ev"`、`content="b"*110000`（无 facts）、`decision.evidence_ids=["big-ev"]`；脚本 episode_outcome；base projection 6,744 字节 → 116,987 字节；episode_runtime.py:185-188 dispatch `episode_outcome`（review phase）→ `episode.review_episode` + `episode.episode_trajectory` → `review_projection(trajectory, payload)`（:201-235）；`cited_sources` 收录被引用的 big-ev 且无 facts 时带完整 content（:217-218）；`if len(json.dumps(projected, ensure_ascii=False)) > 110_000: raise ValueError("完整复盘超出单轮上下文预算，需要分段审阅；未截取成已完成复盘")`（:232-233）；agent 工具循环捕获 → failures；run partial；effects episode_outcome result.error 同文案；**对应 A3 第 13 批可选计划**（seed 膨胀可行；复核确认）。

### 21.3 残余与第 14 批

- 本批关闭 A2 1（attempt limit）+ A3 1（review_projection over budget）→ **A2/A3 归零**；`episode-run-review-projection-over-budget` 归入第 13 批记录（seed 膨胀可行：completed seed 1 步 + big-ev content 110,000 字符，base 6,744→116,987 >110,000；无需改源码/新 seam）。
- 残余 **146 = A1（run_research 实验预算耗尽）+ B115 + C30**：A1 仅 1 条；B = B1 18、B2 11、B3 9、B4 8、B5 6、B6 12、B7 13、B8 10、B9 13、B10 15；C30 = C1 6、C2 2、C3 2、C5 1、C6 2、C8 1、C9 6、C10 10（C4/C7 已关闭）。
- **第 14 批已无低成本可达项**：A1 实验预算需 >12 次 run_backtest（MAX_EXPERIMENTS=12；agent.py:883-884；13 次 scripted 可行但 effects/fixture 体积与耗时大）→ 建议保留 A 或转 C/waive；其余为 C30 决策/waive（C1 overflow/压缩、C2 import、C3 无调用者、C5 env、C6 chat、C8 Rust fixture、C9 paper_data wrapper、C10 materials fetch seam/大 fixture）与 B115 waive。
- 地板：A 全关（1）→ **145 = B115 + C30**；B 全 waive → **C30**；C 按推荐处理/waive → 下界≈**115**（仅 B115）；保守 **115–145**；C8+C9+C10 暂缓（17）→ **132–145**。
- 边界变体：主口径 **146**；env waiver → **145**；worker 边界剔除 → **147**；allocation 严格剔除 → **148**；import2 绑定 → **144**。

### 21.4 验证（`%TEMP%\oblig-bind-verify13\repo`，266 cases，282→284 bindings）
| 项目 | 旧 282 bindings（副本 baseline） | +第十三批 2 后 |
|---|---:|---:|
| uncovered | **396** | **394** |
| family blockers | 6 | 6 |
| block `app lift` | **402** | **400** |
| validation error | 0 | **0** |
| removed | — | **2（恰为新 id 集合：2 error）** |
| new uncovered | — | **0** |

- 命令：副本（266 cases、evidence cli_cases=266/entries 744）→ 复制 282 proposed 为 active → check=396/402 → 加第十三批 2 条后 check=394/400；exit 1；无 validation error；差集恰为 2 个新 id；new 0；284 条全部被接受。
### 21.5 第十二次全批准模拟（266 cases；284 bindings）

在全新副本 `%TEMP%\oblig-full-sim12\repo`（266 cases，284 bindings）执行 284 bindings → 248 waive（39 组，§1–§4 exact ids）→ 6 family attest（ADRs 009–053）：
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，266 证据） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（284 bindings，未 waive） | **394** | 6 | **400** | 0 | 0 | error 204 + export 165 + flag 16 + env 9；较 sim11 −2 |
| ① 248 条 waive 后 | **146** | 6 | **152** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **146** | **0** | **146** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `--check --json`：**uncovered 146（error-path 138 + export 7 + env 1）**、families []、waived 248、attested 6、wildcards 0、fallbacks 0、notes []；exit 1，文本 `Standing …: 146 block app lift`。
- 账目：**744 = matched 66 + bound 284 + waived 248 + uncovered 146**；较 sim11（148）**−2**；env waiver → **145**；worker 边界剔除 → **147**；allocation 严格剔除 → **148**；import2 绑定 → **144**。
- 残余 146：error 138 分模块 = episode 46、agent 15、store 13、data 12、materials 12、paper 11、paper_data 7、episode_runtime 6、strategy 6、planning 4、cli 3、memory 2、backtest 1（expert 0/trajectory 0；较 sim11：episode 47→46（attempt 关）、episode_runtime 7→6（review_projection 关））；export 7 = agent 3（compress_memory/definition/text_schema）+ memory 2（apply_summary/fallback_summary）+ episode 1（set_episode_opportunity）+ store 1（Store.get_snapshot）；env 1=`env:QAGENT_KNOWLEDGE_DIR`。
- 探针：`command:runs`/`#ask` 已关闭 id waive → exit 2 `nothing to waive: … has a recorded case`；39 组 waive 全 exit 0、0 skipped、0 refused；attest 6/6 exit 0。
### 21.6 残余与风险

- 本批后剩余 146 = A1（run_research 实验预算）+ B115 + C30；`OBLIGATIONS-RESIDUAL-DRAFT.md` 已同步（146 基线；A1 only；A2/A3 归零；第 13 批关闭 2；第 14 批无低成本；地板 115–145；17 条命令）。
- 第 14 批建议：不再新增低成本 case；A1 实验预算（13 次 backtest，effects 大）保留 A 或转 C/waive；C30 进入用户决策/waive（C1 overflow、C2 import、C3 无调用者、C5 env、C6 chat、C8 Rust fixture、C9 paper_data wrapper、C10 materials fetch seam/大 fixture）；B115 批量 waive 审阅。
- 风险：266 cases 的 Python 全量 replay 进行中、Rust 待跑（lead 另有未提交 `pynum.rs`/`argparse.rs` Unicode Nd 改动，不关 obligations，未触碰）；review_projection 依赖 big-ev 110,000 字符 seed（6,744→116,987，阈值 110,000；重录时需保持）；C8/C9/C10 需 fixture/wrapper/宽口径/fetch seam；worker/allocation/import2/env 边界影响 147/148/144/145；attest 指纹随 ledger 变化须最后执行；真实仓库无 active decisions。
## 22. 第十四批绑定扩展与最终残余（2026-12-23；268-case 快照；新增 2 error；0 export / 0 强化）

**状态**：`rust/obligations-bindings.proposed.toml` 由 284 → **286 条**（+2 error，proposed，仍未激活）；真实仓库无 active bindings/decisions，未 waive/attest、未改源码/case、未在真实仓库 `--evidence --write`（lead 已刷新真实证据 268/744；268 副本基线 394/400）。本批 2 个 chat stdin case 全部核对：`cli._chat_run 会话 ID 不唯一或不存在`、`cli.main 待确认记忆 ID 不存在或不唯一`（C6 交互 chat 归零）；另复核 `materials._fetch: Too many redirects` 为死代码 → C10→B10；最终残余 **144 = A1（run_research 实验预算耗尽）+ B116 + C27**。

### 22.1 2 个新 case 逐条归属
| # | 新 case | 输出/证据 | obligation | 处理 |
|---:|---|---|---|---|
| 1 | `chat-open-missing-session` | `chat --plain` + `.stdin` `/open zzz-missing`、`/exit`；exit1；stderr `错误: 会话 ID 不唯一或不存在`；stdout chat 头部+提示（无模型请求）；effects 仅 DB 元信息（无 error）；QAGENT_HOME=`rust/qa-seed` 无历史 run → `matches` 0 个 | `cli._chat_run:raise ValueError("会话 ID 不唯一或不存在")`（cli.py:146-150，:149；`_chat_open`→`_chat_run`） | **新增 error**（C6；第 14 批关闭） |
| 2 | `chat-approve-missing-memory` | `chat --plain` + `.stdin` `/approve zzz-no-such`、`/exit`；exit1；stderr `错误: 待确认记忆 ID 不存在或不唯一`；stdout chat 头部+提示；effects 仅 DB 元信息；qa-seed pending 无匹配 → `matches` 0 个 | `cli.main:raise ValueError("待确认记忆 ID 不存在或不唯一")`（cli.py:375-382，:380；chat 主循环 `/approve` 分支） | **新增 error**（C6；第 14 批关闭） |

**合计**：2 个新 id = 2 error；0 export/0 强化。

### 22.2 新增 2 条（reason 详见 TOML §22）

- **1.** `error:src/qagent/cli.py#_chat_run:raise ValueError("会话 ID 不唯一或不存在")` ← `cli:chat-open-missing-session`
  - cli:chat-open-missing-session（argv=['chat', '--plain']（`chat --plain`，.stdin=`/open zzz-missing / /exit`），exit 1；stderr=`错误: 会话 ID 不唯一或不存在`；stdout 为 chat 交互头部+提示（无模型请求）；.effects 仅 DB 元信息（无 error））；触发输入：QAGENT_HOME=rust/qa-seed（无历史 run）；stdin `/open zzz-missing` → 命令解析 `/open <prefix>` → `_chat_open` → `_chat_run(store, 'zzz-missing')`；`matches=[run for run in store.list_runs() if run['id'].startswith(prefix)]` 为 0 个；cli.py:146-150 `_chat_run`：`if len(matches) != 1: raise ValueError("会话 ID 不唯一或不存在")`（:149）；`_chat_open` 调用；chat 主循环捕获 → stderr `错误:`；LLM env 全空且未触发模型请求；**对应 C6 交互 chat 项**（第 14 批关闭）。
- **2.** `error:src/qagent/cli.py#main:raise ValueError("待确认记忆 ID 不存在或不唯一")` ← `cli:chat-approve-missing-memory`
  - cli:chat-approve-missing-memory（argv=['chat', '--plain']（`chat --plain`，.stdin=`/approve zzz-no-such / /exit`），exit 1；stderr=`错误: 待确认记忆 ID 不存在或不唯一`；stdout 为 chat 交互头部+提示（无模型请求）；.effects 仅 DB 元信息（无 error））；触发输入：QAGENT_HOME=rust/qa-seed（pending 无匹配）；stdin `/approve zzz-no-such` → chat 主循环 `question.startswith(('/approve ', '/reject '))` → `matches=[item for item in store.memory_list('pending') if item['id'].startswith('zzz-no-such')]` 为 0 个；cli.py:375-382 chat 主循环：`if len(matches) != 1: raise ValueError("待确认记忆 ID 不存在或不唯一")`（:380）；main 捕获 → stderr `错误:`；未进入 memory_approve/reject；**对应 C6 交互 chat 项**（第 14 批关闭）。

### 22.3 收尾复核：`materials._fetch: Too many redirects` 死代码（C10→B10）

- **结论：不可达/死代码 → B10**。`materials.py:52-96 _fetch`：`for hop in range(4)`（hop=0..3）；redirect 分支（301/302/303/307/308）在 `hop == 3` 时 `if not location or hop == 3: raise ValueError("Missing redirect target or too many redirects")`（:67），先于 `continue`；非 redirect 分支只会 `return` 或继续 `raise`（超时/HTTP/10MB/压缩等）；循环不可能正常结束到 :96，故 :95 `raise ValueError("Too many redirects")` 不可达；无 CLI/tool/worker 路径可触发（`_fetch` 仅在 `materials` worker 内，redirect 4 次必在 :67 抛）。**C10 10→9、C 28→27、B 115→116**。
- 最终残余 **144 = A1（1：run_research 实验预算耗尽）+ B116 + C27**；B 组：B1 18、B2 11、B3 9、B4 8、B5 6、B6 12、B7 13、B8 10、B9 13、B10 16（含 Too many redirects）；C 组：C1 6、C2 2、C3 2、C5 1、C8 1、C9 6、C10 9（C4/C6/C7 已关闭）；A2/A3 归零。
- **第 15 批结论：无低成本可达项**。C10（9）需远端 materials fetch seam；C9（6）paper_data wrapper 宽口径/改 wrapper；C8（1）需 Rust fixture calendar 类型；C1（6）overflow fixture；C2 import（2）/C3 无调用者（2）/C5 env（1）为决策/waive；A1 实验预算需 >12 次 run_backtest（MAX_EXPERIMENTS=12；agent.py:883-884；13 次可行但 effects/fixture 体积与耗时大）→ 建议保留 A/转 C/waive。建议收尾进入 waive/决策审批。
- 地板：A 全关（1）→ **143 = B116 + C27**；B 全 waive → **C27**；推荐处理下界≈**116**（仅 B116）；保守 **116–143**；C8+C9+C10 暂缓（1+6+9=16）→ **132–143**。
- 边界变体：主口径 **144**；env waiver → **143**；worker 边界剔除 → **145**；allocation 严格剔除 → **146**；import2 绑定 → **142**。

### 22.4 验证（`%TEMP%\oblig-bind-verify14\repo`，268 cases，284→286 bindings）
| 项目 | 旧 284 bindings（副本 baseline） | +第十四批 2 后 |
|---|---:|---:|
| uncovered | **394** | **392** |
| family blockers | 6 | 6 |
| block `app lift` | **400** | **398** |
| validation error | 0 | **0** |
| removed | — | **2（恰为新 id 集合：2 error）** |
| new uncovered | — | **0** |

- 命令：副本（268 cases、evidence cli_cases=268/entries 744）→ 复制 284 proposed 为 active → check=394/400 → 加第十四批 2 条后 check=392/398；exit 1；无 validation error；差集恰为 2 个新 id；new 0；286 条全部被接受。
### 22.5 第十三次全批准模拟（268 cases；286 bindings）

在全新副本 `%TEMP%\oblig-full-sim13\repo`（268 cases，286 bindings）执行 286 bindings → 248 waive（39 组，§1–§4 exact ids）→ 6 family attest（ADRs 009–053）：
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，268 证据） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（286 bindings，未 waive） | **392** | 6 | **398** | 0 | 0 | error 202 + export 165 + flag 16 + env 9；较 sim12 −2 |
| ① 248 条 waive 后 | **144** | 6 | **150** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **144** | **0** | **144** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `--check --json`：**uncovered 144（error-path 136 + export 7 + env 1）**、families []、waived 248、attested 6、wildcards 0、fallbacks 0、notes []；exit 1，文本 `Standing …: 144 block app lift`。
- 账目：**744 = matched 66 + bound 286 + waived 248 + uncovered 144**；较 sim12（146）**−2**；env waiver → **143**；worker 边界剔除 → **145**；allocation 严格剔除 → **146**；import2 绑定 → **142**。
- 残余 144：error 136 分模块 = episode 46、agent 15、store 13、data 12、materials 12、paper 11、paper_data 7、episode_runtime 6、strategy 6、planning 4、memory 2、backtest 1、cli 1（较 sim12：cli 3→1（chat 2 关）；其余不变）；export 7 = agent 3（compress_memory/definition/text_schema）+ memory 2（apply_summary/fallback_summary）+ episode 1（set_episode_opportunity）+ store 1（Store.get_snapshot）；env 1=`env:QAGENT_KNOWLEDGE_DIR`。
- 探针：`command:runs`/`#ask` 已关闭 id waive → exit 2 `nothing to waive: … has a recorded case`；39 组 waive 全 exit 0、0 skipped、0 refused；attest 6/6 exit 0。
### 22.6 最终残余与风险

- 最终 `OBLIGATIONS-RESIDUAL-DRAFT.md`：**144 = A1（1）+ B116 + C27**（144/144 id 全列；历史 190→174→159→152→148→146→144；第 14 批关闭记录 + Too many redirects 复核；第 15 批无低成本结论；地板 143/116–143；17 条 waive 命令）。
- 第 15 批/收尾：无低成本可达项；建议就 B116 批量 waive、C27 逐组决策（C10 远端 fetch seam 9、C9 paper_data wrapper 6、C8 Rust fixture 1、C1 overflow 6、C2 import 2、C3 无调用者 2、C5 env 1）、A1 实验预算 1 条转 C/waive 或保留延后；env waiver →143。
- 风险：268 cases 的 Python 全量 replay 进行中、Rust 待跑；chat 2 条依赖 `.stdin` 与 qa-seed 无匹配（stdin `/open`、`/approve`）；Too many redirects 死代码判定依赖 `for hop in range(4)` 与 :67 分支（若未来改 hop 数/redirect 处理需复核）；C8/C9/C10 需 fixture/wrapper/fetch seam 或 waive；worker/allocation/import2/env 边界影响 145/146/142/143；attest 指纹随 ledger 变化须最后执行；真实仓库无 active decisions。
## 23. 第十五批绑定扩展与最终闭环（2026-12-23；270-case 快照；新增 2 error；0 export / 0 强化；A 归零、C8 关闭）

**状态**：`rust/obligations-bindings.proposed.toml` 由 286 → **288 条**（+2 error，proposed，仍未激活）；真实仓库无 active bindings/decisions，未 waive/attest、未改源码/case、未在真实仓库 `--evidence --write`（lead 已刷新真实证据 270/744；270 副本基线 392/398；Rust 改动为工作树未提交：`fixture.rs`、`qagent-data/src/client.rs`、`data_test.rs`，未触碰）。本批 2 条为“证据不足”项真正闭环：**A1 `run_research 实验预算耗尽`**（低成本 case 关闭，复核更正）与 **C8 `paper.create_session Invalid paper session parameters`**（Rust fixture/data TypeError 对齐后关闭）。**A1/A2/A3 全部归零**；残余 **142 = A0 + B116 + C26**。

### 23.1 2 个新 case 逐条归属
| # | 新 case | 输出/证据 | obligation | 处理 |
|---:|---|---|---|---|
| 1 | `ask-experiment-budget` | exit1 partial；stderr 空；stdout failure bullets `- run_backtest: 实验预算耗尽`、`- 工具或实验预算达到上限。`（另有 `- 未完成最终模型回答…`、`- 模型未返回规定报告结构…`）与 12 个 `arguments.start: expected YYYY-MM-DD`；effects `events` 13（call-0..call-11 `arguments.start` 错；call-12 result.error=`实验预算耗尽`）、TABLE experiments 空（0 条实验落库）、runs 1 行 partial；单条 assistant 消息 13 个 `run_backtest` | `run_research:raise ValueError("实验预算耗尽")`（agent.py:881-884；`if name=='run_backtest': experiments_used+=1; if experiments_used > MAX_EXPERIMENTS: raise`，先于 16000 参数检查/json/白名单/dispatcher 与参数校验；:951-952 `experiments_used>=MAX_EXPERIMENTS` 追加 `工具或实验预算达到上限。` 并 break） | **新增 error**（A1 关闭；**复核更正：低成本**，单条消息 13 个 run_backtest 即可，不再是高成本/延后项） |
| 2 | `paper-create-invalid-calendar-params` | exit1；stderr `错误: Invalid paper session parameters`；stdout 空；effects runs 1 行 failed（error=`ValueError`，run-paper-create-invalid-calendar-params）；fixture `calendar:[{"x":1}]`（非字符串 JSON 值） | `paper.create_session:raise ValueError("Invalid paper session parameters") from None`（paper.py:208-209；`except (TypeError, OverflowError)`） | **新增 error**（C8 关闭；Python `pd.to_datetime` TypeError；Rust：fixture calendar 允许非字符串 JSON 直通 + qagent-data client 按 pandas 抛 `<class 'dict'> is not convertible to datetime, at position 0`（全 bool 列 `dtype bool cannot be converted...`）+ paper provider 映射对齐） |

**合计**：2 个新 id = 2 error；0 export/0 强化。

### 23.2 新增 2 条（reason 详见 TOML §23）

- **1.** `error:src/qagent/agent.py#run_research:raise ValueError("实验预算耗尽")` ← `cli:ask-experiment-budget`
  - cli:ask-experiment-budget（argv=[ask, 帮我批量回测多个参数]，exit 1 partial；stderr 空；stdout 含 `- run_backtest: 实验预算耗尽`、`- 工具或实验预算达到上限。`（failure bullet，非 stderr）、12 个 `arguments.start: expected YYYY-MM-DD` 工具错误；.effects `events` 13 条（call-0..call-12：12 条 `arguments.start: expected YYYY-MM-DD`，call-12 result.error=`实验预算耗尽`；TABLE experiments 空/0 条实验落库；runs 1 行 partial；usage/计数中 experiments=13（尝试计数）））；触发输入：单条 assistant 消息 13 个 `run_backtest` tool_call（前 12 个参数校验失败；第 13 个 `experiments_used` 增至 13 > MAX_EXPERIMENTS=12）；agent.py:875-884：`if name == 'run_backtest': experiments_used += 1; if experiments_used > MAX_EXPERIMENTS: raise ValueError('实验预算耗尽')`（:881-884），先于 `len(arguments)>16000`/json/白名单/dispatcher 与参数校验；:951-952 预算达上限追加 failure `工具或实验预算达到上限。` 并 break；run_research 捕获 → run partial；无 tool 参数校验/实验执行，故 TABLE experiments 为空。**A1 复核更正**：该条为低成本（单条消息 13 个 run_backtest 即可），已由第 15 批 case 关闭，不再高成本。
- **2.** `error:src/qagent/paper.py#create_session:raise ValueError("Invalid paper session parameters") from No` ← `cli:paper-create-invalid-calendar-params`
  - cli:paper-create-invalid-calendar-params（argv=[paper, create, --start, 2026-04-20, --end, 2026-04-22]，exit 1；stderr=`错误: Invalid paper session parameters`；stdout 空；.effects runs 1 行 failed（error=`ValueError`，run-paper-create-invalid-calendar-params））；触发输入：fixture `calendar: [{"x":1}]`（非字符串 JSON 值）；Python 路径：paper.create_session 的 try（paper.py:174-209）调 `get_calendar()` → `pd.to_datetime` 对 dict 抛 `TypeError: <class 'dict'> is not convertible to datetime, at position 0` → `except (TypeError, OverflowError): raise ValueError("Invalid paper session parameters") from None`（:208-209）；Rust 侧：`rust/app/src/units/fixture.rs` calendar 允许非字符串 JSON 直通 → `rust/qagent-data/src/client.rs` 非可转换值按 pandas 抛同型 TypeError（dict/list/bool；全 bool 列 `dtype bool cannot be converted...`）→ paper provider 映射对齐 → 同一 stderr wrapper；**C8 复核关闭**（源码/fixture 支持已补齐）。

### 23.3 独立复核（verify-impact）更正并入

- **A1 更正**：`实验预算耗尽` 为低成本——单条 assistant 消息 13 个 `run_backtest`（前 12 个参数校验失败、第 13 个计数 13>12 在 dispatcher 前抛）；`ask-experiment-budget` 已录并关闭；不再列高成本/延后。
- **C1 精确化**：`摘要输出未完整结束或请求了工具` 由 `compress_finish_null`/`compress_length`/`compress_tool_calls` 3 场景覆盖；`compress_progress_raise_tokens` 为 on_progress 抛错；`compression_invalid_fallback` 为 JSONDecodeError；`摘要为空` 可达但无场景（临时探针 Python/Rust 逐字节一致，warning `摘要压缩失败（ValueError）…`、extractive）；`apply_summary: 摘要须为1–4000字符` 在 run_research 不可达（validate 先拦；仅直接 API；Rust `qagent-memory` 同文案单测）；3 个 export 已被 10 个压缩场景执行。
- **C10 模块覆盖**：9/9 在 `rust/qagent-materials/tests/` 模块差分覆盖（http 49/parse 73/local 17/140 全过）；“无远端 seam”仅 app 层成立（app 级关闭需夹具/豁免）。映射：compressed→`content_encoding_gzip_rejected`；10MB→`size_content_length_over`/`size_streamed_over`/`size_chunked_over` + parse `limit_bytes_*`；redirect→`redirect_missing_location`/`redirect_chain_4_too_many`/`redirect_loop_too_many`；HTTP→`status_404/204/201/500`；parse→`limit_text_pdf_page_over`、`html_no_paragraphs` 等、`unsupported_*`；`/bad-cl` 未列入 read_cases、TLS/代理不在其中。
- **C9 覆盖缺口**：`Invalid Tencent hfq daily row` 无任何测试覆盖；`Invalid Tencent hfq OHLCV or date range` 仅断言 class=ValueError；`Tencent history response exceeds the size limit` 在 Python 被立即折叠、两边均不可观测（http_adapter_test 以 `unavailable or invalid` 覆盖超限行为）；其余已覆盖。
- **未认领回退形态/known-diff**：paper `--` 形态至少 9 种（`status ID --`、`export ID --`、`export ID --limit N --`、`export --limit N ID --`、`step ID --action A --summary S --`、`run ID --`、`run --steps N -- ID`、`step --action A --summary S -- ID`、`run -- ID`；`status -- ID` 已认领）；argparse Unmodeled：int 选项 >i64、数值但非 Nd（`²`）、错误文案需非平凡 Python repr 的值（引号/反斜杠/控制字符/非 ASCII，如 `--cash a'b`、`-h=é`）、非 UTF-8 argv；短选项簇（`-hx/-xh/-x/-xq`）、全部 Nd、34 屏 help/usage 已认领；**新增 known-diff**：`COLUMNS`/TTY 宽度 ≠80 时 help 不重排（用户可触发、Python 会按宽度重排；非回退）。
- **bridge/lift 事实**：app `rust-anything.json` `units: []`；`.app-record` 空/未跟踪；4 个 bridge crate（expert gate failed[size,runtime]、planning failed[size,literals]、strategy passed、trajectory passed）均不在 app 依赖图；`app lift` 第一道硬门是 obligations；lift 后未录形态不再有 Python 兜底。

### 23.4 验证（`%TEMP%\oblig-bind-verify15\repo`，270 cases，286→288 bindings）
| 项目 | 旧 286 bindings（副本 baseline） | +第十五批 2 后 |
|---|---:|---:|
| uncovered | **392** | **390** |
| family blockers | 6 | 6 |
| block `app lift` | **398** | **396** |
| validation error | 0 | **0** |
| removed | — | **2（恰为新 id 集合：2 error）** |
| new uncovered | — | **0** |

- 命令：副本（270 cases、evidence cli_cases=270/entries 744）→ 复制 286 proposed 为 active → check=392/398 → 加第十五批 2 条后 check=390/396；exit 1；无 validation error；差集恰为 2 个新 id；new 0；288 条全部被接受。
### 23.5 第十四次全批准模拟（270 cases；288 bindings）

在全新副本 `%TEMP%\oblig-full-sim14\repo`（270 cases，288 bindings）执行 288 bindings → 248 waive（39 组，§1–§4 exact ids）→ 6 family attest（ADRs 009–053）：
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，270 证据） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（288 bindings，未 waive） | **390** | 6 | **396** | 0 | 0 | error 200 + export 165 + flag 16 + env 9；较 sim13 −2 |
| ① 248 条 waive 后 | **142** | 6 | **148** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **142** | **0** | **142** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `--check --json`：**uncovered 142（error-path 134 + export 7 + env 1）**、families []、waived 248、attested 6、wildcards 0、fallbacks 0、notes []；exit 1，文本 `Standing …: 142 block app lift`。
- 账目：**744 = matched 66 + bound 288 + waived 248 + uncovered 142**；较 sim13（144）**−2**；env waiver → **141**；worker 边界剔除 → **143**；allocation 严格剔除 → **144**；import2 绑定 → **140**。
- 残余 142：error 134 分模块 = episode 46、agent 14、store 13、data 12、materials 12、paper 10、paper_data 7、episode_runtime 6、strategy 6、planning 4、memory 2、backtest 1、cli 1（较 sim13：agent 15→14（实验预算关）、paper 11→10（invalid params 关））；export 7 = agent 3（compress_memory/definition/text_schema）+ memory 2（apply_summary/fallback_summary）+ episode 1（set_episode_opportunity）+ store 1（Store.get_snapshot）；env 1=`env:QAGENT_KNOWLEDGE_DIR`。
- 探针：`command:runs`/`#ask` 已关闭 id waive → exit 2 `nothing to waive: … has a recorded case`；39 组 waive 全 exit 0、0 skipped、0 refused；attest 6/6 exit 0。
### 23.6 最终残余与收尾

- 最终 **142 = A0 + B116 + C26**：A1/A2/A3 全部归零；B116 = B1 18、B2 11、B3 9、B4 8、B5 6、B6 12、B7 13、B8 10、B9 13、B10 16（含 Too many redirects）；C26 = C1 6、C2 2、C3 2、C5 1、C9 6、C10 9（C4/C6/C7/C8 已关闭）。
- **第 16 批结论：无低成本可达项**。C26 需决策/豁免或 fixture/seam/宽口径（C10 app 级 fetch seam 9、C9 wrapper 6、C1 overflow 6、C2 import 2、C3 无调用者 2、C5 env 1）；B116 为 waive 审批；A 已归零。建议收尾进入 B116 批量 waive + C26 决策/豁免审批。
- 地板：B 全 waive → **C26**；C 按推荐处理/waive（C1 overflow case、C2 import、C3/C5 waive、C9/C10 宽口径/fetch seam 或 waive）→ 下界≈**116**（仅 B116）；保守 **116–142**；C9+C10 暂缓（6+9=15）→ **131–142**。
- 文档：`OBLIGATIONS-RESIDUAL-DRAFT.md` 已重写为 **142 最终版**（142/142 id 全列；A 归零；C8 关闭；历史 190→174→159→152→148→146→144→142；§7 独立复核更正 + 回退/known-diff/lift 清单；16 条 waive 命令）。

### 23.7 风险

- 270 cases 的 Python/Rust 全量 replay 收尾；Rust 工作树改动（`fixture.rs`/`data_client`/`data_test.rs`）未提交，应用前需确认；`ask-experiment-budget` 依赖单条消息 13 个 run_backtest（effects events13/TABLE experiments 空/runs1 partial）；`paper-create-invalid-calendar-params` 依赖 fixture calendar 非字符串 JSON 与 Rust data TypeError 映射（dict/list/bool/全 bool 列）。
- C10 模块级已验证但 app 级需夹具/豁免；C9 三处覆盖缺口（daily row 无覆盖、OHLCV/date range 仅 class、size limit 折叠不可观测）；C1 `摘要为空` 可达但无场景、`apply_summary` 字符数 error 仅直接 API；B116 为人工 waive 审批；attest 指纹随 ledger 变化须最后执行；真实仓库无 active decisions。
## 24. 第 16 批验收 case（302-case 快照；非 obligations 口径变化；288 绑定不变）

**状态**：真实仓库 case 由 270 → **302**（+32 条，来自 `app-fallback-fix` 收口的 CLI 形态：`paper --` 9 形态+变体、负 ID/limit 顺序、>i64 int、非 Nd 数值、Python repr 错误文案、Unicode Nd 负数、`episode run --` 等）；`rust/obligations-bindings.proposed.toml` 仍 **288 条**（0 新增/0 强化）；真实仓库未激活/未 waive/attest、未 `--evidence --write`；Rust 工作树改动（`argparse/pynum/paper/plan/episode.rs`）未提交、未触碰。证据 `cli_cases=302`、entries 744。

### 24.1 32 条新 case 的归属（全部为非 obligations 口径 / 已绑定）

- **17 条 exit2 argparse/usage**（无 obligation 行；stderr 为 usage/argparse 错误、effects 无 error）：`backtest-lookback-{big-choice,long-digits,big-underscores,fullwidth-negative,roman-nondigit}`、`episode-run-id-before-options-trailing-dash`、`episode-run-steps-long-digits`、`help-option-equals-nonascii`、`paper-create-trailing-dash`、`paper-export-limit-{control-char,superscript-nondigit}`、`paper-step-id-before-options-trailing-dash`、`plan-cash-{backslash,control-char,embedded-quote,fullwidth-negative-fee-error,superscript-nondigit}`。
- **7 条 exit1 → 已绑定 error 行**（不新增/不强化）：`episode-run-options-before-id-steps-zero`、`episode-run-steps-big-choice` → `episode_runner.run_episode: steps must be an integer in 1..150`（已由 `cli:episode-run-steps-too-many` 绑定）；`paper-run-steps-big-choice` → `paper_runner.run_session: steps must be an integer in 1..150`（`cli:paper-run-steps-zero`）；`paper-export-limit-big-choice`、`paper-export-negative-id-limit-zero` → `paper.get_trajectory: trajectory limit must be 1..2000`（`cli:paper-export-limit-zero`）；`paper-status-negative-id`、`paper-status-fullwidth-negative-id` → `paper._path: Invalid paper session ID`（`cli:paper-status-missing`）。
- **8 条 exit0 → 已绑定 export/行**（不新增/不强化；形态回归 case）：`paper-export-id-trailing-dash`、`paper-export-limit-before-id-trailing-dash` → `export:paper.get_trajectory`（`cli:paper-export-active`）；`paper-run-double-dash-id`、`paper-run-id-trailing-dash`、`paper-run-steps-before-id-trailing-dash` → `export:paper_runner.run_session` / `paper.status_session`（`cli:paper-run-fixture`、`cli:paper-run-completed`）；`paper-status-id-trailing-dash` → `export:paper.status_session`（`cli:paper-status-active`/`paper-run-completed`）；`paper-step-equals-options-double-dash`、`paper-step-options-before-id-trailing-dash` → `export:paper.step_session`（`cli:paper-step-execute`）。
- **结论**：无新 obligation 行、无新 uncovered、无需新增绑定或强化（32 条全部落在 argparse 错误或已绑定行/导出；其中 `--` 形态等仅作为验收 case 记录）。

### 24.2 验证（`%TEMP%\oblig-bind-verify16\repo`，302 cases，288 bindings）

- 302 cases + 证据 `cli_cases=302`/entries 744 + 288 proposed 作为 active → `obligations --check --json`：**390 uncovered / 396 block**（error 200 + export 165 + flag 16 + env 9）；`--check` exit 1、无 validation error。
- 与 sim14 前 390 id 集合对比：旧 blocking(142)+waived(248)=390，新 blocking(390)+waived(0)=390；**new-only 0、missing 0**（完全同一组 390 个 id）。无新增/减少/新 uncovered。
- **sim14 口径不变（已复核）**：在 `%TEMP%\oblig-full-sim15\repo`（302 cases、288 bindings）重跑 288 bindings → 248 waive → 6 attest：baseline 390+6=396 → 142+6=148 → **最终 142 uncovered（error 134 + export 7 + env 1）/0 family/waived 248/attested 6/block 142**；exit 1；账目 **744 = 66 + 288 + 248 + 142**。
- 最终残余 **142 = A0 + B116 + C26**（C1 6、C2 2、C3 2、C5 1、C9 6、C10 9）；B 全 waive → C26；推荐下界≈116；保守 116–142；C9+C10 暂缓（15）→ 131–142。
- 文档同步：`obligations-bindings.proposed.toml` 头注释加 302-case 一行（288 绑定不变、390/396、142 不变）；`OBLIGATIONS-RESIDUAL-DRAFT.md` 顶部/§0 加 302-case 说明（142 不变）、§7.6 记录本批映射；`OBLIGATIONS-REACHABILITY.md` 顶部加 302-case 快照说明。其它文档（MAP/HANDOFF/USER-DECISIONS/LIFT-READINESS/BY-USER-IMPACT）由 lead 改；本回复未触碰。

### 24.3 存疑/风险

- 302 cases 的 Python/Rust 全量 replay 收尾中；Rust 工作树改动（`argparse/pynum/paper/plan/episode.rs`）未提交，应用前需确认。
- 17 条 argparse 退出码/文案属非 obligations 口径（app fallback fix 收口），不在 obligations 账本内；`paper --`/负 ID/limit 等形态已作为验收 case 记录，不改变 142 残余。
- 8 条 exit0 paper 形态 case 仅作回归；既有 export 绑定仍以原核心 case 为据（可选未来强化，但本轮按“无需强化”处理，不改 bindings）。
- 无 active bindings/decisions；attest 指纹/waive 未执行；真实 `--check` 仍 684/678。

## 25. 337-case 复核：数字不变（2026-12-23 22:40；第 17/18 批验收 case）

**核对方法**：把真实仓库当前 337 个 app case 复制到 `%TEMP%\oblig-bind-verify17\repo`（排除 target），evidence `cli_cases=337`/entries 744，激活当前 288 条 `obligations-bindings.proposed.toml` 为副本 active，执行 `obligations --check --json`；与上一版 390 个 id 集合（142 blocking + 248 waived）做差集；并核对 35 个新 case 的 stderr/effects 与 evidence/绑定行。另在 `%TEMP%\oblig-full-sim16\repo`（337 cases、288 bindings）重跑 288 bindings → 248 waive → 6 attest 复核残余。

- **核对结果**：**uncovered 390 / block 396**（error 200 + export 165 + flag 16 + env 9），与 302-case 时完全一致（390 个 id new-only 0、missing 0）；288 bindings 不变、无新 uncovered、无新绑定/强化、无 validation error（check exit 1）。
- **sim 复核**（337-case 副本重跑）：baseline 390+6=396 → 248 waive → 142+6=148 → 6 attest → **最终 142 uncovered（error 134 + export 7 + env 1）/0 family/waived 248/attested 6/block 142**，exit 1；账目 **744 = 66 + 288 + 248 + 142**；残余 **142 = A0 + B116 + C26**（与 sim14 完全相同）。
- **35 个新 case 归属**（无新 obligation 行/无绑定变化）：
  - **5 条 exit2 argparse/usage**（无 obligation 行）：`paper-bad-export-limit1`、`paper-export-limit-double-dash-help`、`paper-run-double-dash-help-extra`、`paper-run-double-dash-steps1`、`root-paper-bad`。
  - **13 条 exit0 help/list 路径**（无新错误行；help/list 输出）：`episode-run-help`、`memory-list`、`memory-list-help`、`memory-nested-delete-nope`、`paper-create-help`、`paper-list`、`paper-status-abbrev-help`、`paper-status-help`、`root-paper-help`、`root-paper-list`、`root-paper-status-help`、`runs-list`、`runs-list-help`。
  - **15 条 exit1 → 已绑定 error 行**（不新增/不强化）：`episode-run-double-dash-help`、`episode-status-session-id` → `episode._path`/`episode._load`（已绑 `episode-status-missing`/`episode-assess-valid-missing`）；`paper-export-abbrev-limit1`、`paper-export-limit1-session-id`、`paper-run-missing-session`、`paper-run-steps1-session-id`、`paper-status-session-id` → `paper._load`（已绑 `paper-status-valid-missing`）；`paper-run-double-dash-help`、`paper-run-marker-help`、`paper-run-steps1-double-dash-help`、`paper-status-double-dash-help`、`paper-status-invalid-id`、`paper-step-double-dash-action`、`paper-step-double-dash-help` → `paper._path`（已绑 `paper-status-missing`）；`runs-nested-show-abc` → `store.Store.get_run`（已绑 `runs-show-missing`；同文案 `运行不存在` 的 `Store.finish_run` 在 B9 残余，**未被触发**——`runs show` 走 get_run，非 finish_run）。
  - **2 条 exit1 ENOENT 文案**（无 obligation 行）：`paper-step-missing-session`、`paper-step-dashed-missing-session` → stderr `错误: [Errno 2] No such file or directory: '[CWD]\rust\qa-seed\paper\0b…002.lock'`，来自 qagent-paper `persist.rs` 的 `io_error`（FileNotFoundError 的 OSError 处理，非 Python `raise ValueError` obligation 行）。
- **全量 replay（lead 提供，未由本回复重跑）**：两次全量 `final-replay-337a/b.log` 均 **Python 337/337、Rust 337/337、fallback 0**。
- **结论**：337-case 快照下数字与分类**完全不变**：288 bindings、390 uncovered、396 block、sim 残余 142 = A0+B116+C26；不产生新绑定、不覆盖此前 678 uncovered（新错误仅落已绑定行/argparse/ENOENT/无 obligation 路径）。文档同步：本 §25、`OBLIGATIONS-RESIDUAL-DRAFT.md` 顶部/§7.6、`OBLIGATIONS-REACHABILITY.md` 顶部；未改 bindings/源码/case/其他文档；未 commit/waive/attest。



## 26. 第 18 批 C10 绑定（348-case）：297 bindings / 残余 133（唯一 744 账本）

**状态**：真实仓库 348 cases（337 + 11 条 C10 app 级远程/本地材料用例；含 2 条 exit0 成功远端 TXT/HTML）；`scripts/record_original.py` 仅保留材料 fixture hook（helper 移至 `rust/app/tests/material_fixture_recorder.py`，tests 不计入 obligations）；`rust/OBLIGATIONS.evidence.json` 已刷新：**entries=744、cli_cases=348**（66 matched + 678 uncovered）；真实 `--check` = **678 uncovered / 684 block**（与 337 时相同）。`obligations-bindings.proposed.toml` 由 288 → **297 条**（288 原样 + 9 C10）；本回复在 `%TEMP%` 副本核对，未改源码/case/bindings 以外文档、未 commit/waive/attest/activate。

**C10 9 条绑定（288 → 297；现有 288 条原样保留）**：

| # | obligation（evidence 精确 id 前缀） | 新 case | 实测证据 |
|---:|---|---|---|
| 1 | `materials.py#_fetch:raise ValueError("Compressed transfer unsupported; request a` | `ask-material-remote-gzip` | exit1；stderr 空；stdout `- read_material: Compressed transfer unsupported; request an uncompressed document`；effects result.error 同文案 |
| 2 | `materials.py#_fetch:raise ValueError("Document exceeds 10 MB limit")` | `ask-material-remote-size-header` | exit1；Content-Length >10MB；stdout/effects `Document exceeds 10 MB limit` |
| 3 | `materials.py#_fetch:raise ValueError("Document exceeds 10 MB limit")~2` | `ask-material-remote-size-stream` | exit1；流式计数 >10MB；stdout/effects `Document exceeds 10 MB limit` |
| 4 | `materials.py#_fetch:raise ValueError("Missing redirect target or too many redire` | `ask-material-remote-redirect-missing` | exit1；302 无 Location；`Missing redirect target or too many redirects` |
| 5 | `materials.py#_fetch:raise ValueError(f"Document unavailable: HTTP {response.stat` | `ask-material-remote-http-404` | exit1；HTTP 404；`Document unavailable: HTTP 404` |
| 6 | `materials.py#_parse:raise ValueError("Document exceeds 10 MB limit")` | `ask-material-local-size-limit` | exit1；本地 `huge.txt` 10,485,761 字节；`Document exceeds 10 MB limit` |
| 7 | `materials.py#_parse:raise ValueError("Extracted PDF exceeds text limit")` | `ask-material-remote-pdf-text-limit` | exit1；PDF 文本超限；`Extracted PDF exceeds text limit` |
| 8 | `materials.py#_parse:raise ValueError("No readable HTML paragraphs; page may requ` | `ask-material-remote-html-no-paragraphs` | exit1；`No readable HTML paragraphs; page may require login or JavaScript` |
| 9 | `materials.py#_parse:raise ValueError("Unsupported document type; use HTML, TXT, ` | `ask-material-remote-unsupported` | exit1；`Unsupported document type; use HTML, TXT, Markdown or text PDF` |

- 9 条均 exit1、stderr 空、stdout `未完成事项：` bullet `- read_material: <msg>`、effects tool event（read_material）result.error 同文案；由真实 Python `materials._fetch`/`_parse` 经 fixture loopback 触发（非伪造），Rust app 走真实 qagent-materials fetch/parse。
- 2 条 exit0：`ask-material-remote-text-ok`、`ask-material-remote-html-ok` 为远端 TXT/HTML 成功路径，无 C10 error 行；`export:materials.read_material` 已 bound（batch6），不新增/不强化。
- **C10 → 0**；`Too many redirects`（死代码，B10）、`Invalid material location`（B10）、`Material worker failed`（B10）不在 C10。

**验证（348 cases / 744 ledger / 297 binds，`%TEMP%\oblig-bind-verify19`）**：
- 旧 288 baseline：**390 uncovered / 396 block**（error 200 + export 165 + flag 16 + env 9）；297 后：**381 uncovered / 387 block**（error 191 + export 165 + flag 16 + env 9）；差集恰为 **9 个 C10 id**（missing/closed=9、new-only=0）；无 validation error、exit 1；297 条全部被接受（前 288 条逐条比对完全一致）。
- **第十五次全批准模拟**（348 cases、297 binds）：baseline 381+6=387 → 248 waive（39 组，skip 0/refuse 0；探针 exit2）→ 133+6=139，waived 248 → 6 attest（ADRs 009–053）→ **最终 133 uncovered = error 125 + export 7 + env 1；family 0、waived 248、attested 6、block 133**；exit 1；账目 **744 = 66 + 297 + 248 + 133**；残余 **133 = A0 + B116 + C17**（C1 6、C2 2、C3 2、C5 1、C9 6；C4/C6/C7/C8/C10 已关闭）；较 sim14（142）**−9**（C10 9 条关闭）。边界：env waiver→**132**；worker 剔除→**134**；allocation 严格→**135**；import2 绑定→**131**。
- 地板：B 全 waive → **C17**；C 按推荐（C1 overflow case −6、C2 import −2、C3/C5 waive −3、C9 宽口径/wrapper 或 waive −6）→ 下界≈**116**（仅 B116）；保守 **116–133**；C9 暂缓（6）→ **122–133**。

**实现备注**：材料 fixture 辅助最初落在 `scripts/record_original.py`，曾产生 30 条 recorder-harness 扫描项（`_material_response`/`_material_body`/`_parse_material_fixture`/`_material_route` 等，非 qagent app obligations）；已移至 `rust/app/tests/material_fixture_recorder.py`（tests 不扫描），账本恢复 744；**以本节 744/381/387/133 口径为准**，无需 waive 任何 recorder-harness 项。

**Replay 与复核**：`%TEMP%\final-replay-348a/b.log`（重构前）均 **Python 348/348、Rust 348/348、fallback 0.0%（0/348）**；最终树完整全量 `348c` 由 case-recorder 重跑（报告恢复 348/348；本回复写时以 lead/case-recorder 结果为准）。337-case 复核（§25）：288/390/396/142 不变。文档同步：本 §26、`OBLIGATIONS-RESIDUAL-DRAFT.md` §7.7/顶部、`OBLIGATIONS-REACHABILITY.md` 顶部、`OBLIGATIONS-APPROVAL-SIMULATION.md` 第十五次模拟、`OBLIGATIONS-BY-USER-IMPACT.md`（0/133/0）、`obligations-bindings.proposed.toml`（297 条）。
