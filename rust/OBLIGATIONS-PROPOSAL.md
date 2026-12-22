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
