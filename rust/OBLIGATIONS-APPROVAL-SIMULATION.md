# Obligations“若用户批准”完整模拟（waive + attest + bindings，临时副本）

日期：2026-12-23（Asia/Taipei）。**只在临时副本执行**：`%TEMP%\oblig-full-sim\repo`。真实仓库**未**激活 bindings、**未**执行 waive/attest、**未**改源码/case；真实 `rust/` 仍只有 `obligations-bindings.proposed.toml`（无 active `obligations-bindings.toml` / `obligations-decisions.toml`）。本文件是唯一新增到真实仓库的输出。

## 0. 快照与总结果

- 真实仓库基准（134 CLI cases）：`obligations --check` = **683 block** = **677 uncovered**（error-path 350 / export 249 / flag 66 / env 8 / command 4）+ **6 family**；matched 66；`waived: []`、`attested: []`。
- 模拟按顺序：**102 条 proposed bindings → 248 条 waive → 6 family attest → 最终 check**。
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库 baseline | 677 | 6 | 683 | 0 | 0 | 未动真实仓库 |
| 副本 baseline（未加 bindings） | 677 | 6 | 683 | 0 | 0 | 与真实一致 |
| ① 复制 102 条 bindings 后 | **575** | 6 | **581** | 0 | 0 | 102/102 接受，无 validation error；575 = error 317 + export 234 + flag 16 + env 8（command 0） |
| ② 248 条 waive 后 | **327** | 6 | **333** | **248** | 0 | 39 组全部 exit 0； waived 131+73+8+36=248；327 = error 251 + export 76 |
| ③ 6 family attest 后（最终） | **327** | **0** | **327** | **248** | **6** | family blockers 6→5→4→3→2→1→0；仍非 lift-ready |

- 最终 `obligations --check --json`：**uncovered 327**（error-path 251 / export 76）、**families []（6 个全部 attested）**、**waived 248**、**attested 6**、`wildcards` 0、`fallbacks` 0、`notes` []；`--check` 仍 **exit 1**（文本首行 `Standing …: 327 block app lift`）。CLI standing JSON 没有 MCP `obligations_check` 的 `clear`/`closed_by_binding` 字段；按 `blocking` 非空可判断 **clear=false，仍不可 lift**。
- 账目闭合：743 ledger = **matched 66** + **won by bindings 102** + **waived 248** + **uncovered 327**（66+102+248+327=743）。
- 模拟副本里生成：`rust/obligations-bindings.toml`（102 条）、`rust/obligations-decisions.toml`（`[[waive]]` 39 组 / 248 ids，`[[attest]]` 6 family）、`rust/DECISIONS.md` 新 ADR-009…ADR-053（39 waive + 6 attest；ADR 日期字段为工具写入的 `2026-12-22`）。**这些都不在真实仓库。**

## 1. 真实命令与执行结果

环境：`$env:Path='F:\环境\rust\cargo\bin;'+$env:Path; $env:HTTP_PROXY='';$env:HTTPS_PROXY='';$env:ALL_PROXY=''`；exe=`C:\npm-global\node_modules\rust-anything\binaries\win32-x64\rust-anything.exe`；`$sim="%TEMP%\oblig-full-sim\repo"`。

### 1.1 复制副本与 bindings

```powershell
# 复制仓库（排除 target/.rust-anything 等）；真实仓库只读
robocopy "<repo>\rust" "$sim\rust" /E /XD target .rust-anything ...
Copy-Item "<repo>\rust\obligations-bindings.proposed.toml" "$sim\rust\obligations-bindings.toml"
& $ra obligations $sim --check --json   # exit 1；575 uncovered + 6 family = 581 block；0 validation errors
```

结果：102 条全部被接受；`before−after` 差集 = 102 个绑定 id，`after−before` = 0；无 validation error。（与 §9 的独立验证一致；134-case 快照中 3 条依赖 recorder 新 case 的绑定均存在。）

### 1.2 非 blocking id 的 waive 拒绝行为（探针）

在正式 waive 前，对两个“已不再 blocking”的 id 故意执行 waive，记录工具拒绝（不改变状态）：

- 命令：`& $ra obligations waive "command:src/qagent/cli.py#runs" --reason "PROBE: nonblocking id rejection behaviour" --repo $sim`（bound/closed by proposed binding, not blocking）
  - 结果：exit **2**；输出：`error: nothing to waive: `command:src/qagent/cli.py#runs` has a recorded case`
- 命令：`& $ra obligations waive "command:src/qagent/cli.py#ask" --reason "PROBE: already matched id rejection behaviour" --repo $sim`（already auto-matched, not blocking）
  - 结果：exit **2**；输出：`error: nothing to waive: `command:src/qagent/cli.py#ask` has a recorded case`
- 探针后重新 check：uncovered 仍 575、waived 0 → 拒绝不产生决定条目。

### 1.3 waive 执行与“跳过项”

- 正式 waive 前过滤：对本提案 §1–§4 的 **248 个 exact id** 逐一与当前 `blocking.uncovered`（575）求交：**全部 248 个仍 blocking，skipped = 0**（没有因绑定/自动匹配而失效的 id，因此无需为 waive 过滤掉任何提案 id；若未来有已被 case 关闭的 id，工具会以 `nothing to waive: \`<id>\` has a recorded case` 拒绝，须先过滤）。
- 分组：**39 组**（out-of-scope 16 组 + 常量 14 组 + Feishu Store 1 组 + internal 候选 8 组）。命令统一形式：`& $ra obligations waive '<组内 exact ids…>' --reason '<组 reason>' --repo $sim`；每组 exact id 见 **附录 A**，reason 同附录 A/提案 §1–§4。**39 组全部 exit 0，0 被拒，0 跳过，写 ADR-009…ADR-047**。
| # | 组 | 条数 | 跳过 | exit | ADR |
|---:|---|---:|---:|---:|---|
| 1 | `out-export-tui` | 42 | 0 | 0 | ADR-009 |
| 2 | `out-export-feishu` | 10 | 0 | 0 | ADR-010 |
| 3 | `out-export-scripts/check_expert_paper.py` | 7 | 0 | 0 | ADR-011 |
| 4 | `out-export-scripts/run_episode_pilot.py` | 15 | 0 | 0 | ADR-012 |
| 5 | `out-export-scripts/record_original.py` | 1 | 0 | 0 | ADR-013 |
| 6 | `out-export-scripts/app_db_dump.py` | 1 | 0 | 0 | ADR-014 |
| 7 | `out-export-scripts/app_db_reset.py` | 1 | 0 | 0 | ADR-015 |
| 8 | `out-error-feishu` | 2 | 0 | 0 | ADR-016 |
| 9 | `out-error-scripts/run_episode_pilot.py` | 16 | 0 | 0 | ADR-017 |
| 10 | `out-error-scripts/record_original.py` | 9 | 0 | 0 | ADR-018 |
| 11 | `out-error-scripts/check_expert_paper.py` | 2 | 0 | 0 | ADR-019 |
| 12 | `out-error-scripts/app_db_reset.py` | 1 | 0 | 0 | ADR-020 |
| 13 | `out-flag-scripts/check_expert_paper.py` | 6 | 0 | 0 | ADR-021 |
| 14 | `out-flag-scripts/run_episode_pilot.py` | 10 | 0 | 0 | ADR-022 |
| 15 | `out-env-feishu` | 2 | 0 | 0 | ADR-023 |
| 16 | `out-env-scripts` | 6 | 0 | 0 | ADR-024 |
| 17 | `const-src/qagent/agent.py` | 14 | 0 | 0 | ADR-025 |
| 18 | `const-src/qagent/backtest.py` | 1 | 0 | 0 | ADR-026 |
| 19 | `const-src/qagent/data.py` | 7 | 0 | 0 | ADR-027 |
| 20 | `const-src/qagent/episode.py` | 7 | 0 | 0 | ADR-028 |
| 21 | `const-src/qagent/episode_runner.py` | 2 | 0 | 0 | ADR-029 |
| 22 | `const-src/qagent/episode_runtime.py` | 3 | 0 | 0 | ADR-030 |
| 23 | `const-src/qagent/expert.py` | 6 | 0 | 0 | ADR-031 |
| 24 | `const-src/qagent/materials.py` | 3 | 0 | 0 | ADR-032 |
| 25 | `const-src/qagent/memory.py` | 5 | 0 | 0 | ADR-033 |
| 26 | `const-src/qagent/paper.py` | 12 | 0 | 0 | ADR-034 |
| 27 | `const-src/qagent/planning.py` | 2 | 0 | 0 | ADR-035 |
| 28 | `const-src/qagent/store.py` | 1 | 0 | 0 | ADR-036 |
| 29 | `const-src/qagent/strategy.py` | 7 | 0 | 0 | ADR-037 |
| 30 | `const-src/qagent/trajectory.py` | 3 | 0 | 0 | ADR-038 |
| 31 | `feishu-store` | 8 | 0 | 0 | ADR-039 |
| 32 | `internal-src/qagent/__main__.py` | 1 | 0 | 0 | ADR-040 |
| 33 | `internal-src/qagent/agent.py` | 8 | 0 | 0 | ADR-041 |
| 34 | `internal-src/qagent/backtest.py` | 2 | 0 | 0 | ADR-042 |
| 35 | `internal-src/qagent/cli.py` | 4 | 0 | 0 | ADR-043 |
| 36 | `internal-src/qagent/data.py` | 1 | 0 | 0 | ADR-044 |
| 37 | `internal-src/qagent/episode.py` | 7 | 0 | 0 | ADR-045 |
| 38 | `internal-src/qagent/materials.py` | 4 | 0 | 0 | ADR-046 |
| 39 | `internal-src/qagent/paper.py` | 9 | 0 | 0 | ADR-047 |

结果：`Waived 248`。中间 check：**uncovered 327 + 6 family = 333 block**、waived 248、attested 0（327 = error-path 251 + export 76）。

### 1.4 6 个 family attest

在全部 waive 完成后（ledger 不再由本模拟改变）逐个 attest。命令（完整 reason 见命令；exe 同上）：

```powershell

& $ra obligations attest export --reason "export family 仍为 partial：未读取的 Node/JS 启动器文件（bin/bootstrap.cjs、bin/qagent.cjs、tests/npm-bootstrap.test.cjs 等）导致 2 个 unlisted site；ADR-001 已确认 Node/npm 启动器不移植，TUI/Feishu/scripts 导出已 waive；134 个 app case + 102 条绑定覆盖 qagent CLI 行为。" --repo $sim
& $ra obligations attest command --reason "command family 仍为 partial：14 个 unlisted site 来自未读取的 JS/Node 启动器文件与 Python 未知包（pandas/openai/vectorbt/akshare/lark_oapi/textual）、argparse parser 存入集合（ask/chat）、sys.argv 直读等扫描盲区；qagent 纯 Rust CLI 的命令集合以 cli.py argparse 声明与 app cases 为准，Node 启动器不移植。" --repo $sim
& $ra obligations attest flag --reason "flag family 仍为 partial：14 个 unlisted site 与 listed flag 声明未读均来自同一组 JS/未知包/argparse 集合扫描盲区；qagent cli.py 的 50 个 flag/位置参数已全部以现有 case 绑定（含 13 个用新增正/负向 case），scripts flag 已 waive。" --repo $sim
& $ra obligations attest route --reason "qagent 是本地 CLI，无 HTTP route；route family 0 listed、8 unlisted，unlisted 均来自未读取的 JS/Node 启动器文件，按 ADR-001 不移植。" --repo $sim
& $ra obligations attest env --reason "env family 仍为 partial：21 个 unlisted site 来自未读取的 JS 文件、未知 Python 包、expanduser 路径与非字面量变量名；14 条 listed env 中 LLM_*/QAGENT_* 已由 case 覆盖，FEISHU_*/平台 scripts env 已 waive，纯 Rust 侧以 QAGENT_HOME/标准库平台路径与 ADR 为准。" --repo $sim
& $ra obligations attest error-path --reason "error-path family 仍为 partial：2 个 unlisted site 来自未读取的 JS/Node 启动器文件；src/qagent 的 374 条 listed error-path 已按 CLI 可达性分别以 case 绑定（CLI 27 + unit 6）、补 case（新增负向 N）或逐项 waive（out-of-scope 30 + internal 36）处理，Node 启动器不移植。" --repo $sim
```
| family | exit | 结果 | post-attest block / families / attested |
|---|---:|---|---|
| `export` | 0 | Attested export under ADR-048, written in rust/DECISIONS.md and rust/obligations-decisions.toml. | 332 / 5 / 1 |
| `command` | 0 | Attested command under ADR-049, written in rust/DECISIONS.md and rust/obligations-decisions.toml. | 331 / 4 / 2 |
| `flag` | 0 | Attested flag under ADR-050, written in rust/DECISIONS.md and rust/obligations-decisions.toml. | 330 / 3 / 3 |
| `route` | 0 | Attested route under ADR-051, written in rust/DECISIONS.md and rust/obligations-decisions.toml. | 329 / 2 / 4 |
| `env` | 0 | Attested env under ADR-052, written in rust/DECISIONS.md and rust/obligations-decisions.toml. | 328 / 1 / 5 |
| `error-path` | 0 | Attested error-path under ADR-053, written in rust/DECISIONS.md and rust/obligations-decisions.toml. | 327 / 0 / 6 |

- 6 个 attest 全部 exit 0，无 fingerprint/ledger-stable 错误；`attested` 记录：`export(partial, listed 266, unlisted 2, ADR-048); command(partial, listed 23, unlisted 14, ADR-049); flag(partial, listed 66, unlisted 14, ADR-050); route(unknown, listed 0, unlisted 8, ADR-051); env(partial, listed 14, unlisted 21, ADR-052); error-path(partial, listed 374, unlisted 2, ADR-053)`。
- attest 成功前提：6 个 family 都仍为 partial/unknown（未变 complete）；attestation 记录当前 state/listed/unlisted 指纹。**之后若 ledger 的 listed/unlisted 改变（如新增源/flag/重扫），attestation 会失效，必须重新 attest。**

### 1.5 最终 check

```powershell
& $ra obligations $sim --check --json   # exit 1；blocking.uncovered 327；families []；waived 248；attested 6
```

文本摘要：
```text
Standing of the original's obligations (Python): 327 block `app lift`.

Obligations with no recorded case: 327 (export 76, error-path 251)
  export:src/qagent/agent.py#add_sources  not an export of any bridged unit: bridge it, or bind a case
      to record it: {"fn":"add_sources","args":["<arg>"]}
  export:src/qagent/agent.py#backtest_report  not an export of any bridged unit: bridge it, or bind a case
```

对照：真实仓库未加 bindings/未 waive/未 attest，仍为 **683 block / 677 uncovered / 6 family**；真实 `rust/` 下无 `obligations-bindings.toml`、无 `obligations-decisions.toml`，只有 `obligations-bindings.proposed.toml`（proposed）。

## 2. 最终仍 blocking 的 327 条：分组统计

按 family/文件：
| family | 文件 | 条数 |
|---|---|---:|
| error-path | `src/qagent/episode.py` | 64 |
| error-path | `src/qagent/agent.py` | 36 |
| error-path | `src/qagent/expert.py` | 26 |
| error-path | `src/qagent/data.py` | 24 |
| error-path | `src/qagent/paper.py` | 22 |
| error-path | `src/qagent/materials.py` | 21 |
| error-path | `src/qagent/store.py` | 15 |
| error-path | `src/qagent/episode_runtime.py` | 12 |
| error-path | `src/qagent/paper_data.py` | 7 |
| error-path | `src/qagent/strategy.py` | 7 |
| error-path | `src/qagent/cli.py` | 5 |
| error-path | `src/qagent/planning.py` | 5 |
| error-path | `src/qagent/memory.py` | 3 |
| error-path | `src/qagent/backtest.py` | 2 |
| error-path | `src/qagent/paper_runner.py` | 1 |
| error-path | `src/qagent/trajectory.py` | 1 |
| export | `src/qagent/agent.py` | 22 |
| export | `src/qagent/store.py` | 13 |
| export | `src/qagent/data.py` | 9 |
| export | `src/qagent/episode.py` | 8 |
| export | `src/qagent/episode_runtime.py` | 8 |
| export | `src/qagent/memory.py` | 8 |
| export | `src/qagent/cli.py` | 5 |
| export | `src/qagent/materials.py` | 1 |
| export | `src/qagent/paper_data.py` | 1 |
| export | `src/qagent/paper_runner.py` | 1 |
| **合计** | — | **327** |

### 2.1 error-path 251 条原因分类（之前 320 in-scope 的去向）

`320 in-scope error-path` − 27 CLI 绑定 − 6 unit 绑定 − 36 internal waive = **251**；out-of-scope 30 已 waive。251 按文件：`episode.py` 64、`agent.py` 36、`expert.py` 26、`data.py` 24、`paper.py` 22、`materials.py` 21、`store.py` 15、`episode_runtime.py` 12、`paper_data.py` 7、`strategy.py` 7、`cli.py` 5、`planning.py` 5、`memory.py` 3、`backtest.py` 2、`paper_runner.py` 1、`trajectory.py` 1。

按 evidence note 类型（前 12）：
| 条数 | note 摘要 |
|---:|---|
| 34 | the message is a message that is not a plain string literal: bind a case |
| 15 | `_validate_decision` is not an exported function of a bridged unit: bind a case |
| 13 | the message is not an error built with a message literal: bind a case |
| 11 | `create_session` is not an exported function of a bridged unit: bind a case |
| 10 | the message is more than a single message literal in the call: bind a case |
| 10 | `dispatch_episode` is not an exported function of a bridged unit: bind a case |
| 8 | `dispatch` is not an exported function of a bridged unit: bind a case |
| 8 | `_parse` is not an exported function of a bridged unit: bind a case |
| 7 | `run_research` is not an exported function of a bridged unit: bind a case |
| 7 | `_source_snapshot` is not an exported function of a bridged unit: bind a case |
| 6 | `get_history` is not an exported function of a bridged unit: bind a case |
| 6 | `create_episode` is not an exported function of a bridged unit: bind a case |

解释与未关闭原因：

- **没有 case（或只有不能自动读的 exit≠0 case）**：例如 backtest 的 `Invalid momentum parameters`、`simulate` ArithmeticError；paper create 的 Dates/initial_cash/insufficient history/stale/busy/audit；episode review/decide/observe 的不变量；agent dispatch/stream/compress/validate；data/materials 网络/文件错误；store 状态错误。本轮只有 16 个新负向 N case + 可匹配的旧 case，覆盖到 27 CLI + 6 unit；其余需继续录负向 case 或人工读 unit 输出匹配。
- **消息含变量/非字面量**：34 条“not a plain string literal”、13 条“not an error built with a message literal”、10 条“more than a single message literal”；这些不能用字面量自动匹配，需人工核对 case 输出或补充触发 case。
- **bridged unit 私有 helper**：`_validate_decision` 15、`create_session` 11、`dispatch_episode` 10、`dispatch` 8、`_parse` 8、`run_research` 7、`_source_snapshot` 7、`get_history` 6、`create_episode` 6 等；其中 `expert.py` 26 条本轮按指示未绑（`unit:rust/expert` 有 104 条 error case 可用）；planning/strategy/trajectory 仍有 5+7+1 条未匹配（消息带占位符或 case 未触发对应 raise）。
- **内部/不可达未纳入 36 候选的**：剩余 251 中包含未列入 §4 的内部防御性 raise（如 `_load` 裸 `ValueError`、状态不变量、未触发的错误分支）；需逐条复核后决定“补负向 case 触发”或“逐项 waive（需用户批准）”。

### 2.2 export 76 条原因分类（之前 234 的去向）

`234 export` = out-of-scope 77（waive）+ 常量 73（waive）+ Feishu Store 8（waive）+ **剩余 76**。剩余 76 = 直接端口 91 个非 Feishu 可调用/方法（原 99 可调用 − 8 Feishu）− 本次绑定 15 = **76**（全部是函数/方法，无常量）。按文件：`agent.py` 22、`store.py` 13、`data.py` 9、`episode.py` 8、`episode_runtime.py` 8、`memory.py` 8、`cli.py` 5、`materials.py` 1、`paper_data.py` 1、`paper_runner.py` 1。

未关闭原因：本批只收录了 15 条调用链最明确的 export（见 §9.2.5）；其余函数要么调用链未逐条确认（如 `episode_runtime` 的 make_context/render_run/record_tool/finalize_context、`store` 的 create_run/finish_run/get_run/list_runs、`cli` 的 main/parser/output、`agent` 的 clean/dispatch/backtest_report/compress 等），要么是内部 helper/可能只被间接调用；需要逐函数核对 cli.py/调用链后绑定（多数可能可绑），或对纯内部 helper 经用户批准 waive。`materials.read_material` 当前 `chat-file-fixture` 的模型响应无工具调用，故未绑；`paper_data.get_tencent_history` 可由 `paper-create-options-fixture` 调用链进一步核实。

### 2.3 family 与其它

- family blockers：0（6/6 attested）；`wildcards` 0、`fallbacks` 0。

- 还有 **16 flag** 是 out-of-scope scripts 已 waive；**50 qagent flag** 全部 closed；**4 parent command** 全部 closed；**8 env** 全部 waive。

## 3. 结论与建议

1. **如果用户批准当前 102 bindings + 248 waive + 6 attest**：可以从 683 block 降到 **327 block**（327 uncovered、0 family、248 waived、6 attested），但仍不可 `app lift`；剩余 327（error 251 + export 76）。
2. 余下最优先：① 对 `expert.py` 26、`strategy.py` 7、`planning.py` 5、`trajectory.py` 1 的 bridged-unit error 做 unit-case 匹配（expert 有 104 条 error case；需逐行核 fn/行号）；② 补录 20–30 条负向 CLI case（backtest 参数、paper create/step/export 状态、episode review/decide、agent dispatch/stream、data/materials、store 等）→ 绑定；③ 扩展 export 调用链绑定（store/episode/episode_runtime/cli/agent/data/paper_runner 等，保守可再关 30–50 条）；④ 剩余内部/unreachable error 逐项复核后 waive（需用户批准，不要用 `*`）。
3. **任何新增 case/waive/绑定都会改变 ledger**：本次 6 个 attestation 的 fingerprint 可能失效，必须重新 `obligations --evidence --write` + `--check`，必要时重新 attest；`attest` 始终放最后。新增 case 还可能让部分本次 waive 的 out-of-scope 条目之外的情况变化，执行前以最新 `--check` 过滤（对已 nonblocking 的 id 工具会 `nothing to waive: … has a recorded case` 拒绝，必须先剔除）。
4. 建议决定：先只批准低风险部分（如 out-of-scope 131 + 常量 73 + Feishu 8 + internal 36 中可确认的内部项 + 102 bindings），保留 error/export 剩余作为下一轮；或者一次性批准并接受 327 仍为未清；不建议为把数字降到 0 而批量 waive 可达项。
5. 风险：recorder 可能继续增加 case（本次快照 134；§9 时验证副本为 134）；3 条绑定依赖 recorder 新 case；4 条 parent command 绑定与 `episode-run-continue-after-partial` flag 有语义审阅点（见 §9）；export 为静态调用链证明；unit 行号随 `cases.jsonl` 变化。

## 附录 A：实际执行的 39 组 waive（exact ids / reason / ADR）

### A.1 `out-export-tui`（42 ids，ADR-009，exit 0）

Reason：
```text
ADR-001 明确不移植 Textual TUI（src/qagent/tui.py）；这些导出属于 TUI 界面模块，纯 Rust CLI v1 不提供 TUI，保留旧 Python 归档。
```

Exact ids：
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

### A.2 `out-export-feishu`（10 ids，ADR-010，exit 0）

Reason：
```text
ADR-001 明确不移植 Feishu 通道（src/qagent/feishu.py）；纯 Rust 二进制不提供 Feishu 子命令/工具。
```

Exact ids：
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

### A.3 `out-export-scripts/check_expert_paper.py`（7 ids，ADR-011，exit 0）

Reason：
```text
ADR-001/MAP：scripts/（验证脚本、录制/DB 辅助脚本、pilot）不移植，旧 Python 留档；这些导出不是 qagent CLI 契约。
```

Exact ids：
```text
export:scripts/check_expert_paper.py#MODEL
export:scripts/check_expert_paper.py#QUESTION
export:scripts/check_expert_paper.py#check
export:scripts/check_expert_paper.py#main
export:scripts/check_expert_paper.py#process_config
export:scripts/check_expert_paper.py#synthetic_histories
export:scripts/check_expert_paper.py#validate_online
```

### A.4 `out-export-scripts/run_episode_pilot.py`（15 ids，ADR-012，exit 0）

Reason：
```text
ADR-001/MAP：scripts/（验证脚本、录制/DB 辅助脚本、pilot）不移植，旧 Python 留档；这些导出不是 qagent CLI 契约。
```

Exact ids：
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

### A.5 `out-export-scripts/record_original.py`（1 ids，ADR-013，exit 0）

Reason：
```text
ADR-001/MAP：scripts/（验证脚本、录制/DB 辅助脚本、pilot）不移植，旧 Python 留档；这些导出不是 qagent CLI 契约。
```

Exact ids：
```text
export:scripts/record_original.py#ROOT
```

### A.6 `out-export-scripts/app_db_dump.py`（1 ids，ADR-014，exit 0）

Reason：
```text
ADR-001/MAP：scripts/（验证脚本、录制/DB 辅助脚本、pilot）不移植，旧 Python 留档；这些导出不是 qagent CLI 契约。
```

Exact ids：
```text
export:scripts/app_db_dump.py#dump
```

### A.7 `out-export-scripts/app_db_reset.py`（1 ids，ADR-015，exit 0）

Reason：
```text
ADR-001/MAP：scripts/（验证脚本、录制/DB 辅助脚本、pilot）不移植，旧 Python 留档；这些导出不是 qagent CLI 契约。
```

Exact ids：
```text
export:scripts/app_db_reset.py#main
```

### A.8 `out-error-feishu`（2 ids，ADR-016，exit 0）

Reason：
```text
Feishu 通道不移植（ADR-001），其错误路径不属于纯 Rust CLI。
```

Exact ids：
```text
error:src/qagent/feishu.py#FeishuBridge.send:raise RuntimeError("飞书连接尚未就绪")
error:src/qagent/feishu.py#FeishuConfig.from_env:raise ValueError("飞书配置必须同时提供 FEISHU_APP_ID 和 FEISHU_APP_SECR
```

### A.9 `out-error-scripts/run_episode_pilot.py`（16 ids，ADR-017，exit 0）

Reason：
```text
scripts/ 不移植（ADR-001/MAP）：这些 raise 只在录制/验证/pilot 脚本中，不是 CLI 行为。
```

Exact ids：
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

### A.10 `out-error-scripts/record_original.py`（9 ids，ADR-018，exit 0）

Reason：
```text
scripts/ 不移植（ADR-001/MAP）：这些 raise 只在录制/验证/pilot 脚本中，不是 CLI 行为。
```

Exact ids：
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

### A.11 `out-error-scripts/check_expert_paper.py`（2 ids，ADR-019，exit 0）

Reason：
```text
scripts/ 不移植（ADR-001/MAP）：这些 raise 只在录制/验证/pilot 脚本中，不是 CLI 行为。
```

Exact ids：
```text
error:scripts/check_expert_paper.py#(module):raise SystemExit(main())
error:scripts/check_expert_paper.py#check:raise ValueError("Validation failed: " + label)
```

### A.12 `out-error-scripts/app_db_reset.py`（1 ids，ADR-020，exit 0）

Reason：
```text
scripts/ 不移植（ADR-001/MAP）：这些 raise 只在录制/验证/pilot 脚本中，不是 CLI 行为。
```

Exact ids：
```text
error:scripts/app_db_reset.py#main:raise SystemExit( f"refusing to reset {home}: not inside a r
```

### A.13 `out-flag-scripts/check_expert_paper.py`（6 ids，ADR-021，exit 0）

Reason：
```text
这些 argparse flag 声明属于不移植的 scripts/（ADR-001）。
```

Exact ids：
```text
flag:scripts/check_expert_paper.py#--base-url
flag:scripts/check_expert_paper.py#--gateway-state
flag:scripts/check_expert_paper.py#--home
flag:scripts/check_expert_paper.py#--model
flag:scripts/check_expert_paper.py#--online
flag:scripts/check_expert_paper.py#--steps
```

### A.14 `out-flag-scripts/run_episode_pilot.py`（10 ids，ADR-022，exit 0）

Reason：
```text
这些 argparse flag 声明属于不移植的 scripts/（ADR-001）。
```

Exact ids：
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

### A.15 `out-env-feishu`（2 ids，ADR-023，exit 0）

Reason：
```text
Feishu 不移植，纯 Rust 忽略 FEISHU_APP_ID/FEISHU_APP_SECRET，不读取/不联网。
```

Exact ids：
```text
env:FEISHU_APP_ID
env:FEISHU_APP_SECRET
```

### A.16 `out-env-scripts`（6 ids，ADR-024，exit 0）

Reason：
```text
这些 env 的 ledger site 在 scripts/run_episode_pilot.py 或 scripts/check_expert_paper.py（不移植）；平台路径变量由 Python pathlib/tempfile 读取，纯 Rust 侧以 QAGENT_HOME 与标准库路径工作。
```

Exact ids：
```text
env:HOME
env:QAGENT_GATEWAY_STATE
env:TEMP
env:TMP
env:TMPDIR
env:USERPROFILE
```

### A.17 `const-src/qagent/agent.py`（14 ids，ADR-025，exit 0）

Reason：
```text
模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。
```

Exact ids：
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

### A.18 `const-src/qagent/backtest.py`（1 ids，ADR-026，exit 0）

Reason：
```text
模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。
```

Exact ids：
```text
export:src/qagent/backtest.py#LIMITATIONS
```

### A.19 `const-src/qagent/data.py`（7 ids，ADR-027，exit 0）

Reason：
```text
模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。
```

Exact ids：
```text
export:src/qagent/data.py#APIS
export:src/qagent/data.py#CALL_TIMEOUT
export:src/qagent/data.py#ETF_UNIVERSE
export:src/qagent/data.py#KLINE_URL
export:src/qagent/data.py#MARKET_TZ
export:src/qagent/data.py#QUOTE_TIMEOUT
export:src/qagent/data.py#QUOTE_URL
```

### A.20 `const-src/qagent/episode.py`（7 ids，ADR-028，exit 0）

Reason：
```text
模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。
```

Exact ids：
```text
export:src/qagent/episode.py#ACTIONS
export:src/qagent/episode.py#COLUMNS
export:src/qagent/episode.py#FEE
export:src/qagent/episode.py#LIMITATIONS
export:src/qagent/episode.py#MARKET_TZ
export:src/qagent/episode.py#UNIT
export:src/qagent/episode.py#VERSION
```

### A.21 `const-src/qagent/episode_runner.py`（2 ids，ADR-029，exit 0）

Reason：
```text
模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。
```

Exact ids：
```text
export:src/qagent/episode_runner.py#QUESTION
export:src/qagent/episode_runner.py#REVIEW_QUESTION
```

### A.22 `const-src/qagent/episode_runtime.py`（3 ids，ADR-030，exit 0）

Reason：
```text
模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。
```

Exact ids：
```text
export:src/qagent/episode_runtime.py#ACTIONS
export:src/qagent/episode_runtime.py#PROMPT_VERSION
export:src/qagent/episode_runtime.py#PROTOCOL_ID
```

### A.23 `const-src/qagent/expert.py`（6 ids，ADR-031，exit 0）

Reason：
```text
模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。
```

Exact ids：
```text
export:src/qagent/expert.py#CASES_PATH
export:src/qagent/expert.py#IDENTIFIER
export:src/qagent/expert.py#KNOWLEDGE
export:src/qagent/expert.py#MAX_FILE_BYTES
export:src/qagent/expert.py#MAX_OUTPUT_CHARACTERS
export:src/qagent/expert.py#PROTOCOL_PATH
```

### A.24 `const-src/qagent/materials.py`（3 ids，ADR-032，exit 0）

Reason：
```text
模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。
```

Exact ids：
```text
export:src/qagent/materials.py#MAX_BYTES
export:src/qagent/materials.py#MAX_TEXT
export:src/qagent/materials.py#TIMEOUT
```

### A.25 `const-src/qagent/memory.py`（5 ids，ADR-033，exit 0）

Reason：
```text
模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。
```

Exact ids：
```text
export:src/qagent/memory.py#COMPACT_INPUT_BUDGET
export:src/qagent/memory.py#MAX_CHAIN
export:src/qagent/memory.py#RECENT_BUDGET
export:src/qagent/memory.py#STATE_PROPERTIES
export:src/qagent/memory.py#SUMMARY_LIMIT
```

### A.26 `const-src/qagent/paper.py`（12 ids，ADR-034，exit 0）

Reason：
```text
模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。
```

Exact ids：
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

### A.27 `const-src/qagent/planning.py`（2 ids，ADR-035，exit 0）

Reason：
```text
模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。
```

Exact ids：
```text
export:src/qagent/planning.py#LOT
export:src/qagent/planning.py#MARKET_TZ
```

### A.28 `const-src/qagent/store.py`（1 ids，ADR-036，exit 0）

Reason：
```text
模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。
```

Exact ids：
```text
export:src/qagent/store.py#MEMORY_CATEGORIES
```

### A.29 `const-src/qagent/strategy.py`（7 ids，ADR-037，exit 0）

Reason：
```text
模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。
```

Exact ids：
```text
export:src/qagent/strategy.py#INVESTED_WEIGHT
export:src/qagent/strategy.py#LOOKBACK
export:src/qagent/strategy.py#REBALANCE
export:src/qagent/strategy.py#STRATEGY_ID
export:src/qagent/strategy.py#STRATEGY_VERSION
export:src/qagent/strategy.py#TOP_K
export:src/qagent/strategy.py#UNIVERSE_VERSION
```

### A.30 `const-src/qagent/trajectory.py`（3 ids，ADR-038，exit 0）

Reason：
```text
模块级常量/别名（schema、限制、路径、版本、市场时区、动作枚举等）；非独立 CLI 行为，行为契约由对应 app case 与直接端口测试覆盖。
```

Exact ids：
```text
export:src/qagent/trajectory.py#ACTIONS
export:src/qagent/trajectory.py#ORIGINS
export:src/qagent/trajectory.py#THESIS_STATES
```

### A.31 `feishu-store`（8 ids，ADR-039，exit 0）

Reason：
```text
Feishu 通道不移植（ADR-001）；这些 Store 方法（channel_binding*/channel_session*/channel_unbind/pairing_*）只被 feishu.py 使用，不属于纯 Rust qagent CLI 契约。
```

Exact ids：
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

### A.32 `internal-src/qagent/__main__.py`（1 ids，ADR-040，exit 0）

Reason：
```text
内部不变量/中断/锁竞态/受信上下文/损坏存储防御性错误，无正常 CLI 输入路径可触发；经用户逐条复核后确认不可由 CLI 负向 case 触发则 waive（若可触发须改为补 case 或绑定）。
```

Exact ids：
```text
error:src/qagent/__main__.py#(module):raise SystemExit(main())
```

### A.33 `internal-src/qagent/agent.py`（8 ids，ADR-041，exit 0）

Reason：
```text
内部不变量/中断/锁竞态/受信上下文/损坏存储防御性错误，无正常 CLI 输入路径可触发；经用户逐条复核后确认不可由 CLI 负向 case 触发则 waive（若可触发须改为补 case 或绑定）。
```

Exact ids：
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

### A.34 `internal-src/qagent/backtest.py`（2 ids，ADR-042，exit 0）

Reason：
```text
内部不变量/中断/锁竞态/受信上下文/损坏存储防御性错误，无正常 CLI 输入路径可触发；经用户逐条复核后确认不可由 CLI 负向 case 触发则 waive（若可触发须改为补 case 或绑定）。
```

Exact ids：
```text
error:src/qagent/backtest.py#run_backtest:raise
error:src/qagent/backtest.py#simulate:raise ArithmeticError("Portfolio violated long-only/shared-c
```

### A.35 `internal-src/qagent/cli.py`（4 ids，ADR-043，exit 0）

Reason：
```text
内部不变量/中断/锁竞态/受信上下文/损坏存储防御性错误，无正常 CLI 输入路径可触发；经用户逐条复核后确认不可由 CLI 负向 case 触发则 waive（若可触发须改为补 case 或绑定）。
```

Exact ids：
```text
error:src/qagent/cli.py#_direct_plan:raise
error:src/qagent/cli.py#main:raise
error:src/qagent/cli.py#main:raise~2
error:src/qagent/cli.py#main:raise~3
```

### A.36 `internal-src/qagent/data.py`（1 ids，ADR-044，exit 0）

Reason：
```text
内部不变量/中断/锁竞态/受信上下文/损坏存储防御性错误，无正常 CLI 输入路径可触发；经用户逐条复核后确认不可由 CLI 负向 case 触发则 waive（若可触发须改为补 case 或绑定）。
```

Exact ids：
```text
error:src/qagent/data.py#_call:raise TimeoutError(f"AKShare {name} exceeded {CALL_TIMEOUT}s
```

### A.37 `internal-src/qagent/episode.py`（7 ids，ADR-045，exit 0）

Reason：
```text
内部不变量/中断/锁竞态/受信上下文/损坏存储防御性错误，无正常 CLI 输入路径可触发；经用户逐条复核后确认不可由 CLI 负向 case 触发则 waive（若可触发须改为补 case 或绑定）。
```

Exact ids：
```text
error:src/qagent/episode.py#_audit_value:raise ValueError("Trusted audit context exceeds JSON bounds"
error:src/qagent/episode.py#_audit_value:raise ValueError("Trusted audit context must be an object")
error:src/qagent/episode.py#_execute:raise ArithmeticError("Episode account constraint violated")
error:src/qagent/episode.py#_folder:raise ValueError("Invalid episode storage path")
error:src/qagent/episode.py#_locked:raise TimeoutError("Episode is busy") from None
error:src/qagent/episode.py#_locked:raise ValueError("Invalid episode storage path")
error:src/qagent/episode.py#_path:raise ValueError("Invalid episode storage path")
```

### A.38 `internal-src/qagent/materials.py`（4 ids，ADR-046，exit 0）

Reason：
```text
内部不变量/中断/锁竞态/受信上下文/损坏存储防御性错误，无正常 CLI 输入路径可触发；经用户逐条复核后确认不可由 CLI 负向 case 触发则 waive（若可触发须改为补 case 或绑定）。
```

Exact ids：
```text
error:src/qagent/materials.py#_PinnedConnection.connect:raise
error:src/qagent/materials.py#_fetch:raise TimeoutError("Material download timed out")
error:src/qagent/materials.py#_fetch:raise TimeoutError("Material download timed out")~2
error:src/qagent/materials.py#read_material:raise TimeoutError("Material fetch or parsing exceeded 20s")
```

### A.39 `internal-src/qagent/paper.py`（9 ids，ADR-047，exit 0）

Reason：
```text
内部不变量/中断/锁竞态/受信上下文/损坏存储防御性错误，无正常 CLI 输入路径可触发；经用户逐条复核后确认不可由 CLI 负向 case 触发则 waive（若可触发须改为补 case 或绑定）。
```

Exact ids：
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

## 附录 B：最终仍 blocking 的 327 个 exact id（按 family/文件分组）

### B.1 error-path（251 条）

#### `src/qagent/episode.py`（64 条）

```text
error:src/qagent/episode.py#_audit_value:raise ValueError
error:src/qagent/episode.py#_load:raise ValueError
error:src/qagent/episode.py#_load:raise ValueError~2
error:src/qagent/episode.py#_opportunity:raise ValueError
error:src/qagent/episode.py#_opportunity:raise ValueError("Opportunity must be an object")
error:src/qagent/episode.py#_opportunity:raise ValueError("Opportunity must be bounded finite JSON") 
error:src/qagent/episode.py#_opportunity:raise ValueError("Opportunity requires a hypothesis or thesi
error:src/qagent/episode.py#_opportunity:raise ValueError("Opportunity requires an event, trigger or 
error:src/qagent/episode.py#_persist:raise ValueError("Episode storage limit reached; state was n
error:src/qagent/episode.py#_review:raise ValueError("Result and counterfactual review requires 
error:src/qagent/episode.py#_source_snapshot:raise ValueError("Episode evidence archive unavailable; expl
error:src/qagent/episode.py#_source_snapshot:raise ValueError("Evidence archive exceeds size limit")
error:src/qagent/episode.py#_source_snapshot:raise ValueError("Evidence archive exceeds size limit")~2
error:src/qagent/episode.py#_source_snapshot:raise ValueError("Evidence content exceeds limit")
error:src/qagent/episode.py#_source_snapshot:raise ValueError("Evidence needs unique IDs and titles")
error:src/qagent/episode.py#_source_snapshot:raise ValueError("Invalid evidence facts")
error:src/qagent/episode.py#_source_snapshot:raise ValueError("Invalid evidence source")
error:src/qagent/episode.py#_timestamp:raise ValueError
error:src/qagent/episode.py#_timestamp:raise ValueError("Evidence requires an ISO date or timezone-
error:src/qagent/episode.py#_timestamp:raise ValueError("Evidence requires an available_at timestam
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
error:src/qagent/episode.py#_validate_decision:raise ValueError("hold/wait must use target_weight=null")
error:src/qagent/episode.py#_validate_decision:raise ValueError("increase requires a position and a higher 
error:src/qagent/episode.py#_validate_decision:raise ValueError("max_loss_pct must be a percentage in 0..10
error:src/qagent/episode.py#_validate_decision:raise ValueError("reduce requires a position and a lower tar
error:src/qagent/episode.py#_validate_decision:raise ValueError("sell requires a position and target_weight
error:src/qagent/episode.py#_validate_decision:raise ValueError("target_weight must be in 0..0.6")
error:src/qagent/episode.py#_validate_decision:raise ValueError("uncertainties must be a bounded string lis
error:src/qagent/episode.py#_validate_decision:raise ValueError(f"{key} must reference currently available 
error:src/qagent/episode.py#_validate_decision:raise ValueError(f"{name} must be an object")
error:src/qagent/episode.py#analyze_episode:raise ValueError("Symbol is outside the explicit episode uni
error:src/qagent/episode.py#analyze_episode:raise ValueError("lookback must be 1..120")
error:src/qagent/episode.py#attach_episode_audit:raise ValueError("Episode tool audit is immutable")
error:src/qagent/episode.py#attach_episode_audit:raise ValueError("Unknown episode step")
error:src/qagent/episode.py#attach_episode_audit:raise ValueError("tool_log must be a bounded list")
error:src/qagent/episode.py#create_episode:raise ValueError
error:src/qagent/episode.py#create_episode:raise ValueError("Calendar must cover range, warmup, and nex
error:src/qagent/episode.py#create_episode:raise ValueError("Injected histories must exactly cover the 
error:src/qagent/episode.py#create_episode:raise ValueError("Insufficient 66-session warmup")
error:src/qagent/episode.py#create_episode:raise ValueError("Require 1..1250 execution sessions")
error:src/qagent/episode.py#create_episode:raise ValueError("Require ordered completed historical dates
error:src/qagent/episode.py#create_episode:raise ValueError("history_source must be tencent or akshare"
error:src/qagent/episode.py#create_episode:raise ValueError(f"{symbol}: episode hfq history unavailable
error:src/qagent/episode.py#create_episode:raise ValueError~2
error:src/qagent/episode.py#create_episode:raise ValueError~3
error:src/qagent/episode.py#decide_episode:raise ValueError("Episode attempt limit reached")
error:src/qagent/episode.py#decide_episode:raise ValueError("Episode is completed")
error:src/qagent/episode.py#decide_episode:raise ValueError("Stale episode observation; no action execu
error:src/qagent/episode.py#decide_episode:raise ValueError("tool_log must be a list")
error:src/qagent/episode.py#save_episode_review:raise ValueError("Public episode review must be an object")
error:src/qagent/episode.py#save_episode_review:raise ValueError("Public review requires a completed episode
error:src/qagent/episode.py#save_episode_review:raise ValueError("Saved public review is immutable")
error:src/qagent/episode.py#search_episode_evidence:raise ValueError("Require bounded query and limit 1..10")
error:src/qagent/episode.py#set_episode_opportunity:raise ValueError("Episode opportunity is immutable")
error:src/qagent/episode.py#set_episode_opportunity:raise ValueError("Opportunity must be set before the first d
```

#### `src/qagent/agent.py`（36 条）

```text
error:src/qagent/agent.py#client_from_env:raise ValueError("LLM_BASE_URL 端口无效") from exc
error:src/qagent/agent.py#client_from_env:raise ValueError("缺少模型配置: " + ", ".join(labels[key] for key 
error:src/qagent/agent.py#compress_memory:raise ValueError("摘要为空")
error:src/qagent/agent.py#compress_memory:raise ValueError("摘要输出未完整结束或请求了工具")
error:src/qagent/agent.py#dispatch:raise ValueError("仅可召回当前远程会话的历史")
error:src/qagent/agent.py#dispatch:raise ValueError("仅可复盘当前远程会话的方案")
error:src/qagent/agent.py#dispatch:raise ValueError("只可引用本轮按时间屏障检索到的案例 ID")
error:src/qagent/agent.py#dispatch:raise ValueError("工具不在白名单中")
error:src/qagent/agent.py#dispatch:raise ValueError("案例查询不得越过本轮初始观察时间")
error:src/qagent/agent.py#dispatch:raise ValueError("缺少当前会话状态或更新字段")
error:src/qagent/agent.py#dispatch:raise ValueError("虚拟盘决策摘要不可为空")
error:src/qagent/agent.py#dispatch:raise ValueError("远程会话不开放本机长期记忆管理")
error:src/qagent/agent.py#dispatch:raise ValueError((result.get("last_step") or {}).get("error"
error:src/qagent/agent.py#framework_section:raise ValueError("方法库章节缺失")
error:src/qagent/agent.py#framework_section:raise ValueError("未知方法库章节")
error:src/qagent/agent.py#render_report:raise ValueError()
error:src/qagent/agent.py#run_research:raise ValueError("一次运行只能绑定一个模拟账户")
error:src/qagent/agent.py#run_research:raise ValueError("实验预算耗尽")
error:src/qagent/agent.py#run_research:raise ValueError("工具不在本轮白名单中")
error:src/qagent/agent.py#run_research:raise ValueError("工具参数过长")
error:src/qagent/agent.py#run_research:raise ValueError("缺少 LLM_MODEL")
error:src/qagent/agent.py#run_research:raise ValueError("虚拟盘已经完成，没有可推进的决策时点")
error:src/qagent/agent.py#run_research:raise ValueError("虚拟盘缺少固定训练案例截止时间")
error:src/qagent/agent.py#streamed_message:raise ValueError("模型工具请求超过预算")
error:src/qagent/agent.py#streamed_message:raise ValueError("模型工具调用缺少 ID 或名称")
error:src/qagent/agent.py#streamed_message:raise ValueError("模型输出未完整结束（截断或连接中断），草稿未发布")
error:src/qagent/agent.py#streamed_message:raise ValueError("模型输出超过上下文预算")
error:src/qagent/agent.py#validate:raise ValueError(f"{path}: array length out of range")
error:src/qagent/agent.py#validate:raise ValueError(f"{path}: duplicate items")
error:src/qagent/agent.py#validate:raise ValueError(f"{path}: expected YYYY-MM-DD")
error:src/qagent/agent.py#validate:raise ValueError(f"{path}: expected {kind}")
error:src/qagent/agent.py#validate:raise ValueError(f"{path}: invalid choice")
error:src/qagent/agent.py#validate:raise ValueError(f"{path}: invalid symbol")
error:src/qagent/agent.py#validate:raise ValueError(f"{path}: number out of range")
error:src/qagent/agent.py#validate:raise ValueError(f"{path}: text length out of range")
error:src/qagent/agent.py#validate:raise ValueError(f"{path}: unknown or missing properties")
```

#### `src/qagent/expert.py`（26 条）

```text
error:src/qagent/expert.py#_evidence:raise ValueError("案例引用了未登记来源")
error:src/qagent/expert.py#_evidence:raise ValueError("证据与来源 URL 不一致")
error:src/qagent/expert.py#_evidence:raise ValueError("证据与来源发布时间不一致")
error:src/qagent/expert.py#_evidence:raise ValueError("证据时间精度无效")
error:src/qagent/expert.py#_evidence:raise ValueError("证据记录无效")
error:src/qagent/expert.py#_identifier:raise ValueError("案例或来源 ID 无效")
error:src/qagent/expert.py#_read_json:raise ValueError("研究资料不是有效 UTF-8 JSON") from exc
error:src/qagent/expert.py#_read_json:raise ValueError("研究资料版本无效")
error:src/qagent/expert.py#_read_json:raise ValueError("研究资料超过大小上限")
error:src/qagent/expert.py#_sources:raise ValueError("来源 ID 重复")
error:src/qagent/expert.py#_sources:raise ValueError("来源记录数量无效")
error:src/qagent/expert.py#_sources:raise ValueError("来源记录无效")
error:src/qagent/expert.py#_sources:raise ValueError("来源记录无效")~2
error:src/qagent/expert.py#_text:raise ValueError("研究资料文本无效")
error:src/qagent/expert.py#_texts:raise ValueError("研究资料列表无效")
error:src/qagent/expert.py#_time:raise ValueError(label + "无效")
error:src/qagent/expert.py#_time:raise ValueError(label + "无效") from exc
error:src/qagent/expert.py#_time:raise ValueError(label + "须含时区")
error:src/qagent/expert.py#_url:raise ValueError("研究资料 URL 无效")
error:src/qagent/expert.py#_url:raise ValueError("研究资料 URL 无效")~2
error:src/qagent/expert.py#get_historical_cases:raise ValueError("案例 ID 重复")
error:src/qagent/expert.py#get_historical_cases:raise ValueError("案例 provenance 无效")
error:src/qagent/expert.py#get_historical_cases:raise ValueError("案例数量无效")
error:src/qagent/expert.py#get_historical_cases:raise ValueError("案例标的无效")
error:src/qagent/expert.py#get_historical_cases:raise ValueError("案例记录无效")
error:src/qagent/expert.py#get_historical_cases:raise ValueError("案例证据数量无效")
```

#### `src/qagent/data.py`（24 条）

```text
error:src/qagent/data.py#_call:raise ValueError("Unknown data API")
error:src/qagent/data.py#_call:raise ValueError(f"AKShare {name} failed ({detail}); no data
error:src/qagent/data.py#_fetch_tencent_daily:raise ValueError("Tencent adjusted daily history unavailable
error:src/qagent/data.py#_fetch_tencent_daily:raise ValueError(f"Tencent daily history failed ({type(exc).
error:src/qagent/data.py#_fetch_tencent_quotes:raise ValueError(f"Tencent realtime quotes failed ({type(exc
error:src/qagent/data.py#_limit:raise ValueError("limit must be 1..50")
error:src/qagent/data.py#_symbol:raise ValueError("symbol must be a six digit code")
error:src/qagent/data.py#fetch:raise ValueError(f"{symbol}: expected hfq research prices")
error:src/qagent/data.py#get_calendar:raise ValueError("Invalid trading calendar")
error:src/qagent/data.py#get_calendar:raise ValueError("Trading calendar unavailable")
error:src/qagent/data.py#get_disclosures:raise ValueError("kind must be company or fund")
error:src/qagent/data.py#get_disclosures:raise ValueError("start must not exceed end")
error:src/qagent/data.py#get_etf_allocation:raise ValueError("Trading calendar has insufficient 60-sessi
error:src/qagent/data.py#get_etf_allocation:raise ValueError("Trading calendar must cover the previous a
error:src/qagent/data.py#get_etf_allocation:raise ValueError("now must be a timezone-aware datetime")
error:src/qagent/data.py#get_history:raise ValueError("ETF history is empty or missing required c
error:src/qagent/data.py#get_history:raise ValueError("Invalid OHLC range")
error:src/qagent/data.py#get_history:raise ValueError("Invalid or duplicate daily dates")
error:src/qagent/data.py#get_history:raise ValueError("Nonpositive, zero-volume, or nonfinite his
error:src/qagent/data.py#get_history:raise ValueError("Provider returned dates outside requested 
error:src/qagent/data.py#get_history:raise ValueError("Require start <= end and hfq research pric
error:src/qagent/data.py#get_news:raise ValueError("Invalid news query")
error:src/qagent/data.py#get_quotes:raise ValueError("Specify 1..20 unique ETF symbols")
error:src/qagent/data.py#screen_etfs:raise ValueError("limit must be 1..5")
```

#### `src/qagent/paper.py`（22 条）

```text
error:src/qagent/paper.py#_decimal:raise ValueError("Expected a finite number")
error:src/qagent/paper.py#_decimal:raise ValueError("Expected a finite number") from None
error:src/qagent/paper.py#_decimal:raise ValueError("Expected a finite number")~2
error:src/qagent/paper.py#_load:raise ValueError
error:src/qagent/paper.py#_load:raise ValueError~2
error:src/qagent/paper.py#_target:raise ValueError("Paper session has no observable weekly sig
error:src/qagent/paper.py#create_session:raise ValueError
error:src/qagent/paper.py#create_session:raise ValueError("Dates must use YYYY-MM-DD")
error:src/qagent/paper.py#create_session:raise ValueError("Dates must use YYYY-MM-DD")~2
error:src/qagent/paper.py#create_session:raise ValueError("Injected histories must cover the fixed te
error:src/qagent/paper.py#create_session:raise ValueError("Insufficient 60-session weekly signal warm
error:src/qagent/paper.py#create_session:raise ValueError("Insufficient weekly signal warmup")
error:src/qagent/paper.py#create_session:raise ValueError("Invalid paper session parameters") from No
error:src/qagent/paper.py#create_session:raise ValueError("Paper date range must be ordered and at mo
error:src/qagent/paper.py#create_session:raise ValueError("Paper date range must contain 1..1250 trad
error:src/qagent/paper.py#create_session:raise ValueError("Paper sessions require completed historica
error:src/qagent/paper.py#create_session:raise ValueError("Trading calendar must cover the requested 
error:src/qagent/paper.py#create_session:raise ValueError("history_source must be akshare or tencent"
error:src/qagent/paper.py#create_session:raise ValueError("initial_cash must be positive and at most 
error:src/qagent/paper.py#create_session:raise ValueError~2
error:src/qagent/paper.py#step_session:raise ValueError("Paper session audit attempt limit reached"
error:src/qagent/paper.py#step_session:raise ValueError("Paper session changed after observation; s
```

#### `src/qagent/materials.py`（21 条）

```text
error:src/qagent/materials.py#_addresses:raise ValueError("Only public HTTP(S) URLs without credentia
error:src/qagent/materials.py#_addresses:raise ValueError("Private, reserved, loopback, or mixed-publ
error:src/qagent/materials.py#_fetch:raise ValueError("Compressed transfer unsupported; request a
error:src/qagent/materials.py#_fetch:raise ValueError("Document exceeds 10 MB limit")
error:src/qagent/materials.py#_fetch:raise ValueError("Document exceeds 10 MB limit")~2
error:src/qagent/materials.py#_fetch:raise ValueError("Missing redirect target or too many redire
error:src/qagent/materials.py#_fetch:raise ValueError("Too many redirects")
error:src/qagent/materials.py#_fetch:raise ValueError(f"Document unavailable: HTTP {response.stat
error:src/qagent/materials.py#_parse:raise ValueError("Document contains no readable text")
error:src/qagent/materials.py#_parse:raise ValueError("Document exceeds 10 MB limit")
error:src/qagent/materials.py#_parse:raise ValueError("Encrypted PDF cannot be read")
error:src/qagent/materials.py#_parse:raise ValueError("Extracted PDF exceeds text limit")
error:src/qagent/materials.py#_parse:raise ValueError("Extracted document exceeds text limit")
error:src/qagent/materials.py#_parse:raise ValueError("No readable HTML paragraphs; page may requ
error:src/qagent/materials.py#_parse:raise ValueError("PDF has no extractable text; scanned PDFs 
error:src/qagent/materials.py#_parse:raise ValueError("Unsupported document type; use HTML, TXT, 
error:src/qagent/materials.py#read_material:raise ValueError("Invalid material location")
error:src/qagent/materials.py#read_material:raise ValueError("Local file was not explicitly authorized w
error:src/qagent/materials.py#read_material:raise ValueError("Material worker failed; document unavailab
error:src/qagent/materials.py#read_material:raise ValueError("Only authorized TXT, Markdown and PDF file
error:src/qagent/materials.py#read_material:raise ValueError(result["error"])
```

#### `src/qagent/store.py`（15 条）

```text
error:src/qagent/store.py#Store._decide_memory:raise ValueError("仅待确认记忆可以批准或拒绝")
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
error:src/qagent/store.py#_text:raise ValueError("文本须为 1–12000 字符")
```

#### `src/qagent/episode_runtime.py`（12 条）

```text
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("交易须引用实际取得的行情指标")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("先在回放结束后读取程序结果，再提交复盘")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("先实际调查材料并取得当时指标，再提交决策")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("工具不在交易机会白名单")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("本轮决策已执行，新的研究在下一轮进行")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("本轮只可复盘")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("机会尚在运行，反事实与未来结果未开放")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("机会时钟已改变，请从新观察重新运行")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("机会时钟已改变，请从新观察重新运行")~2
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError("首次买入须交叉核查至少两个已实际读取的来源")
error:src/qagent/episode_runtime.py#dispatch_episode:raise ValueError((payload.get("last_step") or {}).get("error
error:src/qagent/episode_runtime.py#review_projection:raise ValueError("完整复盘超出单轮上下文预算，需要分段审阅；未截取成已完成复盘")
```

#### `src/qagent/paper_data.py`（7 条）

```text
error:src/qagent/paper_data.py#_parse_history:raise ValueError("Invalid Tencent hfq OHLCV or date range")
error:src/qagent/paper_data.py#_parse_history:raise ValueError("Invalid Tencent hfq daily row")
error:src/qagent/paper_data.py#_parse_history:raise ValueError("Tencent hfq OHLCV unavailable; no other pr
error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Require start <= end and hfq research pric
error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Tencent hfq history unavailable or invalid
error:src/qagent/paper_data.py#get_tencent_history:raise ValueError("Tencent history response exceeds the size 
error:src/qagent/paper_data.py#get_tencent_history:raise ValueError(f"Tencent hfq history failed ({type(exc).__
```

#### `src/qagent/strategy.py`（7 条）

```text
error:src/qagent/strategy.py#rotation_targets:raise ValueError("Invalid momentum schedule")
error:src/qagent/strategy.py#rotation_targets:raise ValueError("Price dates must follow the trading calend
error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: illegal OHLC")
error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: invalid daily dates")
error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: missing OHLCV columns")
error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: missing or unexpected trading d
error:src/qagent/strategy.py#validate_frame:raise ValueError(f"{symbol}: nonfinite, nonpositive price or
```

#### `src/qagent/cli.py`（5 条）

```text
error:src/qagent/cli.py#_chat_run:raise ValueError("会话 ID 不唯一或不存在")
error:src/qagent/cli.py#_position:raise ValueError("--position 格式为 CODE:QUANTITY:AVAILABLE，例如 
error:src/qagent/cli.py#main:raise ValueError("待确认记忆 ID 不存在或不唯一")
error:src/qagent/cli.py#main:raise ValueError("来源包超过大小上限")
error:src/qagent/cli.py#write_report:raise ValueError("无效的运行 ID")
```

#### `src/qagent/planning.py`（5 条）

```text
error:src/qagent/planning.py#_prices:raise ValueError()
error:src/qagent/planning.py#_prices:raise ValueError()~2
error:src/qagent/planning.py#build_plan:raise ArithmeticError("计划违反现金或只做多约束")
error:src/qagent/planning.py#review_plan:raise ValueError("该运行没有已留档的行动方案")
error:src/qagent/planning.py#validate_portfolio:raise ValueError()
```

#### `src/qagent/memory.py`（3 条）

```text
error:src/qagent/memory.py#_snapshot:raise ValueError("会话摘要格式无效，已从运行原文恢复")
error:src/qagent/memory.py#apply_summary:raise ValueError("摘要须为1–4000字符")
error:src/qagent/memory.py#apply_summary:raise ValueError("无效摘要方法")
```

#### `src/qagent/backtest.py`（2 条）

```text
error:src/qagent/backtest.py#run_backtest:raise ValueError("Invalid momentum parameters")
error:src/qagent/backtest.py#run_backtest:raise ValueError("Trading calendar does not cover requested 
```

#### `src/qagent/paper_runner.py`（1 条）

```text
error:src/qagent/paper_runner.py#run_session:raise ValueError("steps must be an integer in 1..150")
```

#### `src/qagent/trajectory.py`（1 条）

```text
error:src/qagent/trajectory.py#_text:raise ValueError(f"{label}: expected nonempty text up to {li
```

### B.2 export（76 条）

#### `src/qagent/agent.py`（22 条）

```text
export:src/qagent/agent.py#add_sources
export:src/qagent/agent.py#backtest_report
export:src/qagent/agent.py#clean
export:src/qagent/agent.py#client_from_env
export:src/qagent/agent.py#compress_memory
export:src/qagent/agent.py#definition
export:src/qagent/agent.py#dispatch
export:src/qagent/agent.py#encoded
export:src/qagent/agent.py#experiment_summary
export:src/qagent/agent.py#framework_core
export:src/qagent/agent.py#framework_section
export:src/qagent/agent.py#model_tool_payload
export:src/qagent/agent.py#parse_sections
export:src/qagent/agent.py#probe_tools
export:src/qagent/agent.py#render_action_report
export:src/qagent/agent.py#render_paper_report
export:src/qagent/agent.py#render_report
export:src/qagent/agent.py#route_intent
export:src/qagent/agent.py#stream_preview
export:src/qagent/agent.py#streamed_message
export:src/qagent/agent.py#text_schema
export:src/qagent/agent.py#validate
```

#### `src/qagent/store.py`（13 条）

```text
export:src/qagent/store.py#Store.close
export:src/qagent/store.py#Store.create_run
export:src/qagent/store.py#Store.event
export:src/qagent/store.py#Store.finish_run
export:src/qagent/store.py#Store.get_run
export:src/qagent/store.py#Store.get_snapshot
export:src/qagent/store.py#Store.list_runs
export:src/qagent/store.py#Store.memory_approve
export:src/qagent/store.py#Store.memory_delete
export:src/qagent/store.py#Store.memory_list
export:src/qagent/store.py#Store.memory_reject
export:src/qagent/store.py#Store.record_experiment
export:src/qagent/store.py#Store.save_snapshot
```

#### `src/qagent/data.py`（9 条）

```text
export:src/qagent/data.py#format_quotes_for_llm
export:src/qagent/data.py#get_calendar
export:src/qagent/data.py#get_disclosures
export:src/qagent/data.py#get_etf_allocation
export:src/qagent/data.py#get_history
export:src/qagent/data.py#get_news
export:src/qagent/data.py#get_quotes
export:src/qagent/data.py#get_research_reports
export:src/qagent/data.py#screen_etfs
```

#### `src/qagent/episode.py`（8 条）

```text
export:src/qagent/episode.py#analyze_episode
export:src/qagent/episode.py#attach_episode_audit
export:src/qagent/episode.py#decide_episode
export:src/qagent/episode.py#observe_episode
export:src/qagent/episode.py#review_episode
export:src/qagent/episode.py#save_episode_review
export:src/qagent/episode.py#search_episode_evidence
export:src/qagent/episode.py#set_episode_opportunity
```

#### `src/qagent/episode_runtime.py`（8 条）

```text
export:src/qagent/episode_runtime.py#dispatch_episode
export:src/qagent/episode_runtime.py#episode_tools
export:src/qagent/episode_runtime.py#finalize_context
export:src/qagent/episode_runtime.py#initial_messages
export:src/qagent/episode_runtime.py#make_context
export:src/qagent/episode_runtime.py#record_tool
export:src/qagent/episode_runtime.py#render_run
export:src/qagent/episode_runtime.py#review_projection
```

#### `src/qagent/memory.py`（8 条）

```text
export:src/qagent/memory.py#apply_summary
export:src/qagent/memory.py#compact_input
export:src/qagent/memory.py#empty_memory
export:src/qagent/memory.py#export_memory
export:src/qagent/memory.py#fallback_summary
export:src/qagent/memory.py#finalize_memory
export:src/qagent/memory.py#prepare_memory
export:src/qagent/memory.py#render_memory
```

#### `src/qagent/cli.py`（5 条）

```text
export:src/qagent/cli.py#doctor
export:src/qagent/cli.py#main
export:src/qagent/cli.py#output
export:src/qagent/cli.py#parser
export:src/qagent/cli.py#write_report
```

#### `src/qagent/materials.py`（1 条）

```text
export:src/qagent/materials.py#read_material
```

#### `src/qagent/paper_data.py`（1 条）

```text
export:src/qagent/paper_data.py#get_tencent_history
```

#### `src/qagent/paper_runner.py`（1 条）

```text
export:src/qagent/paper_runner.py#run_session
```

## 第二次全批准模拟（2026-12-23；146 cases；171 bindings；第三批后）

**范围**：仅在 `%TEMP%\oblig-full-sim2\repo`（按 146-case 仓库复制，排除 target）执行；真实仓库未激活任何 bindings/decisions、未 waive/attest，`--check` 仍 **683 block / 677 uncovered**。本次把第三批 7 条 bindings 纳入（171 条），waive/attest 草案沿用 §1–§5（248 waive + 6 family attest，未改动）。

### 结果总览
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库 baseline（146 cases） | 677 | 6 | 683 | 0 | 0 | 未动真实仓库 |
| 副本 baseline（未加 bindings） | 677 | 6 | 683 | 0 | 0 | 与真实一致 |
| ① 复制 171 条 bindings 后 | **506** | 6 | **512** | 0 | 0 | 171/171 接受；旧 164 条 baseline 513 → 新 7 条再减 7（见 `OBLIGATIONS-PROPOSAL.md` §11） |
| ② 248 条 waive 后 | **258** | 6 | **264** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ③ 6 family attest 后（最终） | **258** | **0** | **258** | **248** | **6** | family 6→5→4→3→2→1→0；ADRs 048–053；仍非 lift-ready |

- 最终 `obligations --check --json`：**uncovered 258**（error-path **243** / export **15**）、families []、**waived 248**、**attested 6**、wildcards 0、fallbacks 0、notes []；`--check` **exit 1**，文本 `Standing …: 258 block app lift`。CLI standing 无 `clear` 字段；按 blocking 非空判定 **clear=false**。
- 账目：**743 = matched 66 + bound 171 + waived 248 + uncovered 258**。
- 与第一次全批准模拟（134/137-case 快照，102 bindings，最终 327）相比：最终剩余 **327 → 258（−69）** = 第二批新增 62 + 第三批新增 7；waive 248 与 attest 6 不变。模拟副本最终生成 active `rust/obligations-bindings.toml`（171）、`rust/obligations-decisions.toml`（39 组 248 waive + 6 attest）、`rust/DECISIONS.md` ADR-009…ADR-053；**均只在副本**。

### 执行命令与结果

```powershell
# 1) 复制副本并激活 171 条 proposed bindings（仅副本）
Copy-Item "<repo>\rust\obligations-bindings.proposed.toml" "%TEMP%\oblig-full-sim2\repo\rust\obligations-bindings.toml"
& $ra obligations "%TEMP%\oblig-full-sim2\repo" --check --json   # 506 uncovered + 6 family = 512 block
# 2) 39 组 waive（每组 exact ids 同 §1–§4 / 附录 A，命令形式）
& $ra obligations waive '<组内 exact ids…>' --reason '<组 reason>' --repo "%TEMP%\oblig-full-sim2\repo"
& $ra obligations "%TEMP%\oblig-full-sim2\repo" --check --json   # 258 uncovered + 6 = 264 block；waived 248
# 3) 6 family attest
& $ra obligations attest <export|command|flag|route|env|error-path> --reason '<理由>' --repo "%TEMP%\oblig-full-sim2\repo"
& $ra obligations "%TEMP%\oblig-full-sim2\repo" --check --json   # exit 1；258 / 0 / 258；waived 248；attested 6
```

- **非 blocking 探针**（正式 waive 前）：对 `command:src/qagent/cli.py#runs`（已绑定关闭）与 `#ask`（自动 matched）执行 waive → 均 **exit 2**，`error: nothing to waive: \`<id>\` has a recorded case`；状态未变（506 uncovered/waived 0）。
- **过滤/跳过**：248 个提案 waive id 在 171 bindings 后逐一与当前 `blocking.uncovered`（506）求交：**全部 248 个仍 blocking → skipped 0**；39 组全部 exit 0、被拒 0；写 ADR-009…ADR-047。
- **attest**：`export`/`command`/`flag`/`route`/`env`/`error-path` 6 个全 exit 0（ADRs 048–053）；state 均为 partial/unknown 且 listed/unlisted 与 §9 相同（export 266/2、command 23/14、flag 66/14、route 0/8、env 14/21、error-path 374/2）；attest 前 waive 已全部完成，无 fingerprint/ledger-stable 错误。

### 最终仍 blocking 的 258 条（分组）
| family | 文件 | 条数 |
|---|---|---:|
| error-path | `src/qagent/episode.py` | 62 |
| error-path | `src/qagent/agent.py` | 35 |
| error-path | `src/qagent/expert.py` | 26 |
| error-path | `src/qagent/data.py` | 23 |
| error-path | `src/qagent/paper.py` | 22 |
| error-path | `src/qagent/materials.py` | 21 |
| error-path | `src/qagent/store.py` | 15 |
| error-path | `src/qagent/episode_runtime.py` | 9 |
| error-path | `src/qagent/paper_data.py` | 7 |
| error-path | `src/qagent/strategy.py` | 7 |
| error-path | `src/qagent/cli.py` | 5 |
| error-path | `src/qagent/planning.py` | 5 |
| error-path | `src/qagent/memory.py` | 3 |
| error-path | `src/qagent/backtest.py` | 2 |
| error-path | `src/qagent/paper_runner.py` | 1 |
| export | `src/qagent/agent.py` | 5 |
| export | `src/qagent/data.py` | 4 |
| export | `src/qagent/memory.py` | 2 |
| export | `src/qagent/store.py` | 2 |
| export | `src/qagent/episode.py` | 1 |
| export | `src/qagent/materials.py` | 1 |
| **合计** | — | **258** |

**error-path 243**：相对第一次 251 减少 8（第二批 1 条 unit `_text` + 第三批 7 条新 error）；仍以 `episode.py` 62、`agent.py` 35、`expert.py` 26、`data.py` 23、`paper.py` 22、`materials.py` 21、`store.py` 15、`episode_runtime.py` 9 为主。原因：① `expert.py` 26 条在 expert cases.jsonl 的 104 条 error 中仅 3 种文案（query limit/截止时间），无匹配输入；需新增 knowledge fixture 触发输入或 waive；② strategy 7/planning 5/其余 bridged error 无对应 unit 文案；③ 其余为尚未录制的负向 CLI 输入/未纳入 §4 的内部 raise 候选（需逐条复核后补 case 或 waive）。

**export 15**：`agent.py` 5（compress_memory、definition、framework_section、render_action_report、text_schema）、`data.py` 4（get_news、get_research_reports、get_disclosures、screen_etfs）、`store.py` 2（Store.get_snapshot、Store.memory_reject）、`memory.py` 2（apply_summary、fallback_summary）、`materials.py` 1（read_material）、`episode.py` 1（set_episode_opportunity）。未绑原因同 §10.5：需 overflow 记忆 case、数据工具 tool_call case、read_material tool_call、action_mode case、memory reject case，或（get_snapshot/set_episode_opportunity 无调用者、definition/text_schema 仅 import 期）改为 waive/接受 import 证明。

### 结论与建议

- 若用户批准当前 171 bindings + 248 waive + 6 attest：可从真实 683 block 降到 **258 block**（258 uncovered、0 family、248 waived、6 attested）；**仍不可 `app lift`**，剩余 258（error 243 + export 15）。
- 下一步（按收益）：① 补 expert knowledge fixture 触发 26 条中可达者 + strategy/planning/trajectory 剩余 unit 输入；② 补 15–25 个负向 CLI case（episode review/decide 其它约束、paper create/step 状态、agent stream/compress/validate、data/materials、store 等）；③ 关闭 export 15：如接受 `definition`/`text_schema` 的 import 期证明、`compress/apply/fallback` 的 overflow case、`get_news` 等 tool_call、`render_action_report` 的 action_mode case、`memory_reject`；`get_snapshot`/`set_episode_opportunity` 无调用者可 waive；④ 每次 ledger 变化后重跑 `--evidence --write`/`--check`，attest 放最后。
- 风险：recorder 仍可能加 case（本轮 146；本次 `--evidence --write` 时 137→146）；任何新增 case/绑定/waive 都可能改变 attested 指纹或使旧绑定变为已 matched；`episode-run-*` 的 tool error 依赖 `.effects` DB events（不是 stderr），重录格式变化需重核；export 为静态调用链证明；真实仓库无 active decisions，未执行任何 waive/attest。

（第二次模拟的 39 组 waive exact id 与第一次 §附录 A 相同，仍为 248 个 id；本次同样零跳过/零拒绝，ADRs 009–047 + 048–053。）

## 第三次全批准模拟（2026-12-23；158 cases；176 bindings；第四批后）

仅在 `%TEMP%\oblig-full-sim3\repo`（158-case 仓库副本，排除 target）执行；真实仓库未激活 bindings/decisions、未 waive/attest。本次沿用 §1–§5 的 248 条 waive + 6 family attest（未改），把第四批 5 条新 error bindings（+2 条强化既有 binding）纳入（171→176）。

### 结果总览
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库（含新增 env 漂移） |
| 副本 baseline（176 bindings，未 waive） | **502** | 6 | **508** | 0 | 0 | 含漂移 env:QAGENT_KNOWLEDGE_DIR；158-case 无漂移时为 501/507 |
| ① 248 条 waive 后 | **254** | 6 | **260** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **254** | **0** | **254** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `obligations --check --json`：**uncovered 254**（error-path **238** / export **15** / env **1**=`env:QAGENT_KNOWLEDGE_DIR`）、families []、**waived 248**、**attested 6**、wildcards 0、fallbacks 0、notes []；`--check` **exit 1**，文本 `258?` → 实际 `254 block app lift`。CLI 无 `clear` 字段；按 blocking 非空判断 clear=false。
- 账目：**744 = matched 66 + bound 176 + waived 248 + uncovered 254**。
- 相对第二次模拟（146 快照、171 bindings、最终 258）：**258 → 254（−4）** = 第四批 −5 bindings + 新 env 漂移 +1；若用户批准把新 `env:QAGENT_KNOWLEDGE_DIR` 加入 out-of-scope waive，则最终 **253**（−5）；预计的“约 245”未达到，原因是 12 个新 case 中只有 5 条对应此前 uncovered 的 obligation（portfolio 4 条已被旧绑定/已 matched 覆盖；episode reduce/sell 已 matched），其余为强化/无需新增。
### 执行命令与结果

```powershell
# 1) 副本激活 176 条 proposed bindings
Copy-Item "<repo>\rust\obligations-bindings.proposed.toml" "%TEMP%\oblig-full-sim3\repo\rust\obligations-bindings.toml"
& $ra obligations "%TEMP%\oblig-full-sim3\repo" --check --json   # 502 uncovered + 6 = 508 block
# 2) 39 组/248 ids waive（exact ids/reason 同第一次模拟附录 A）
& $ra obligations waive '<组内 exact ids…>' --reason '<组 reason>' --repo "%TEMP%\oblig-full-sim3\repo"
# 3) 6 family attest
& $ra obligations attest <export|command|flag|route|env|error-path> --reason '<理由>' --repo "%TEMP%\oblig-full-sim3\repo"
& $ra obligations "%TEMP%\oblig-full-sim3\repo" --check --json   # exit 1；254 / 0 / 254；waived 248；attested 6
```

- **探针**：`command:runs`（已绑定关闭）与 `#ask`（自动 matched）waive → 均 exit 2，`error: nothing to waive: \`<id>\` has a recorded case`；状态不变（502 uncovered/waived 0）。
- **过滤/跳过**：248 个提案 waive id 对 176 bindings 后的 blocking（502）求交：**全部仍 blocking → skipped 0**；39 组 exit 0、被拒 0；ADRs 009–047。
- **attest**：6/6 exit 0（ADRs 048–053）；state listed/unlisted 同 §9（export 266/2、command 23/14、flag 66/14、route 0/8、env 14/21、error-path 374/2）；无 fingerprint 错误。
- **注意**：本副本中 `env:QAGENT_KNOWLEDGE_DIR` 未被 waive（不在用户已审阅的 §1 list），故留 1 条；它来自 `scripts/record_original.py:192`（录制 harness，out-of-scope 候选），建议用户批准后按 §1 同方式追加 waiver（需重跑 check；不影响其余决定的合法性）。
### 最终仍 blocking 的 254 条（分组）

- error-path（238）：`src/qagent/episode.py` 62、`src/qagent/agent.py` 34、`src/qagent/expert.py` 26、`src/qagent/paper.py` 22、`src/qagent/materials.py` 21、`src/qagent/data.py` 20、`src/qagent/store.py` 15、`src/qagent/episode_runtime.py` 9、`src/qagent/paper_data.py` 7、`src/qagent/strategy.py` 6、`src/qagent/cli.py` 5、`src/qagent/planning.py` 5、`src/qagent/memory.py` 3、`src/qagent/backtest.py` 2、`src/qagent/paper_runner.py` 1。
- export（15）：`src/qagent/agent.py` 5、`src/qagent/data.py` 4、`src/qagent/memory.py` 2、`src/qagent/store.py` 2、`src/qagent/episode.py` 1、`src/qagent/materials.py` 1。
- env（1）：`ENV` 1。
- export 15 清单同 §10.5（agent 5、data 4、store 2、memory 2、materials 1、episode 1）；error 238 减少自 243（第四批新增 error 绑定 5 条：agent.validate unknown-properties 同时关 2 个 case 的同一 obligation；data.get_history 3 条；strategy.validate_frame 1 条），剩余主因仍是 expert 26 无可匹配 unit 文案、其余未录负向输入/内部候选未纳入 36、以及 export 15 的 case 缺口/内部项。
### 结论与建议

- 若用户批准当前 176 bindings + 248 waive + 6 attest：真实 684 block → **254 block**（254 uncovered、0 family、248 waived、6 attested）；仍不可 lift，剩余 254 = error 238 + export 15 + env 1。若同时批准新 env 的 out-of-scope waive → **253**；再关闭 export 15 与 error 238 才能到 0。
- 下一步优先：① 批准 `env:QAGENT_KNOWLEDGE_DIR` waive（1 条，录制脚本项）；② 补 expert knowledge fixture 触发 26 条 error；③ 录剩余负向输入（episode/paper/agent/data/materials/store）；④ 对 export 15：补 overflow/tool_call/action_mode/memory_reject case 或 waive `get_snapshot`/`set_episode_opportunity`，并决定 `definition`/`text_schema` 是否接受 import 期证明；⑤ 每次 ledger 变更后刷新 evidence/check，attest 放最后。
- 风险：recorder 仍可能加 case/源码；`episode-run-*` tool error 在 `.effects` DB events（非 stderr）；export 为静态调用链证明；unit 行号随 cases.jsonl 变化；attest 指纹随 ledger 变化；真实仓库无 active decisions，未执行任何 waive/attest。
## 第四次全批准模拟（2026-12-23；170 cases；188 bindings；第五批后）

仅在 `%TEMP%\oblig-full-sim4\repo`（170-case 仓库副本，排除 target）执行；真实仓库未激活 bindings/decisions、未 waive/attest。沿用 §1–§5 的 248 条 waive + 6 family attest，纳入第五批 12 条 expert bindings（176→188）。

### 结果总览
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（188 bindings，未 waive） | **490** | 6 | **496** | 0 | 0 | 含 env 漂移；env 9 中 QAGENT_KNOWLEDGE_DIR 留待 waiver |
| ① 248 条 waive 后 | **242** | 6 | **248** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **242** | **0** | **242** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `obligations --check --json`：**uncovered 242**（error-path **226** / export **15** / env **1**=`env:QAGENT_KNOWLEDGE_DIR`）、families []、**waived 248**、**attested 6**、wildcards 0、fallbacks 0、notes []；`--check` **exit 1**，文本 `Standing …: 242 block app lift`。CLI 无 `clear` 字段；按 blocking 非空判断 clear=false。
- 账目：**744 = matched 66 + bound 188 + waived 248 + uncovered 242**。
- 相对第三次模拟（158 快照、176 bindings、最终 254）：**254 → 242（−12）** = 第五批 12 条 expert bindings；若用户批准 `env:QAGENT_KNOWLEDGE_DIR` 的 out-of-scope waiver，则最终 **241**。
### 执行命令与结果

```powershell
# 1) 副本激活 188 条 proposed bindings
Copy-Item "<repo>\rust\obligations-bindings.proposed.toml" "%TEMP%\oblig-full-sim4\repo\rust\obligations-bindings.toml"
& $ra obligations "%TEMP%\oblig-full-sim4\repo" --check --json   # 490 uncovered + 6 = 496 block
# 2) 39 组/248 ids waive（exact ids/reason 同第一次模拟附录 A）
& $ra obligations waive '<组内 exact ids…>' --reason '<组 reason>' --repo "%TEMP%\oblig-full-sim4\repo"
# 3) 6 family attest
& $ra obligations attest <export|command|flag|route|env|error-path> --reason '<理由>' --repo "%TEMP%\oblig-full-sim4\repo"
& $ra obligations "%TEMP%\oblig-full-sim4\repo" --check --json   # exit 1；242 / 0 / 242；waived 248；attested 6
```

- **探针**：`command:runs`（已绑定关闭）与 `#ask`（自动 matched）waive → 均 exit 2，`error: nothing to waive: \`<id>\` has a recorded case`；状态不变（490 uncovered/waived 0）。
- **过滤/跳过**：248 个提案 waive id 与 188 bindings 后的 blocking（490）求交：**全部仍 blocking → skipped 0**；39 组 exit 0、被拒 0；ADRs 009–047。
- **attest**：6/6 exit 0（ADRs 048–053）；state listed/unlisted 同前（export 266/2、command 23/14、flag 66/14、route 0/8、env 14/21、error-path 374/2）；无 fingerprint 错误。
### 最终仍 blocking 的 242 条（分组）

- error-path（226）：`src/qagent/episode.py` 62、`src/qagent/agent.py` 34、`src/qagent/paper.py` 22、`src/qagent/materials.py` 21、`src/qagent/data.py` 20、`src/qagent/store.py` 15、`src/qagent/expert.py` 14、`src/qagent/episode_runtime.py` 9、`src/qagent/paper_data.py` 7、`src/qagent/strategy.py` 6、`src/qagent/cli.py` 5、`src/qagent/planning.py` 5、`src/qagent/memory.py` 3、`src/qagent/backtest.py` 2、`src/qagent/paper_runner.py` 1。
- export（15）：`src/qagent/agent.py` 5、`src/qagent/data.py` 4、`src/qagent/memory.py` 2、`src/qagent/store.py` 2、`src/qagent/episode.py` 1、`src/qagent/materials.py` 1。
- env（1）：`ENV` 1。
- error 226 中 expert 14 条：`证据与来源 URL 不一致`、`证据与来源发布时间不一致`、`证据记录无效`、`案例或来源 ID 无效`、`来源记录数量无效`、`来源记录无效`×2、`研究资料文本无效`、`研究资料列表无效`、`_time label+无效`×2、`_url 第一个`、`案例数量无效`、`案例记录无效`（未触发分支/重复 raise；不绑）。export 15 同 §10.5；env 1=`env:QAGENT_KNOWLEDGE_DIR`（录制 harness seam；建议按 out-of-scope waive）。
### 结论与建议

- 若用户批准当前 188 bindings + 248 waive + 6 attest：真实 684 block → **242 block**（242 uncovered、0 family、248 waived、6 attested）；仍不可 lift，剩余 242 = error 226 + export 15 + env 1；另批准 env waiver → **241**。
- 下一步：① 批准 `env:QAGENT_KNOWLEDGE_DIR` waive（1 条）；② 继续补 expert 14 的 knowledge fixture 输入（注意重复/未触发 raise 的区分）与其余 error 226 的负向输入；③ export 15：补 overflow/tool_call/action_mode/memory_reject case 或对无调用者项/接受 import 期证明做决定；④ 每次 ledger 变化后刷新 evidence/check，attest 放最后。
- 风险：recorder 仍可能增 case/改 seam；12 条新绑定依赖 `ask-knowledge-*` 的 exit1、stdout 未完成事项/effects tool event 与坏 fixture；`episode-run-*` 工具错误在 `.effects` DB events；export 静态证明；unit 行号脆弱；真实仓库无 active decisions。
## 第五次全批准模拟（2026-12-23；184 cases；207 bindings；第六批后）

仅在 `%TEMP%\oblig-full-sim5\repo`（184-case 仓库副本，排除 target）执行；真实仓库未激活 bindings/decisions、未 waive/attest、未改源码/case。沿用 §1–§5 的 248 条 waive + 6 family attest（exact ids/组不变），纳入第六批 19 条（188→207）。

### 结果总览
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（207 bindings，未 waive） | **471** | 6 | **477** | 0 | 0 | error 274 + export 172 + flag 16 + env 9；较 sim4 −19 |
| ① 248 条 waive 后 | **223** | 6 | **229** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **223** | **0** | **223** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `obligations --check --json`：**uncovered 223**（error-path **208** / export **14** / env **1**=`env:QAGENT_KNOWLEDGE_DIR`）、families []、**waived 248**、**attested 6**、wildcards 0、fallbacks 0、notes []；`--check` **exit 1**，文本 `Standing …: 223 block app lift`；CLI 无 `clear` 字段，按 blocking 非空 clear=false。
- 账目：**744 = matched 66 + bound 207 + waived 248 + uncovered 223**；相对第四次（242）**−19**（14 expert + 2 materials + paper initial_cash + agent whitelist + export read_material），与 §14 新增绑定一致；若用户批准 `env:QAGENT_KNOWLEDGE_DIR` out-of-scope waiver，最终 **222**。
### 执行命令与结果

```powershell
# 1) 副本激活 207 条 proposed bindings
Copy-Item "<repo>\rust\obligations-bindings.proposed.toml" "%TEMP%\oblig-full-sim5\repo\rust\obligations-bindings.toml"
& $ra obligations "%TEMP%\oblig-full-sim5\repo" --check --json   # 471 uncovered + 6 = 477 block
# 2) 39 组/248 ids waive（exact ids/reason 同第一次模拟附录 A）
& $ra obligations waive '<组内 exact ids…>' --reason '<组 reason>' --repo "%TEMP%\oblig-full-sim5\repo"
# 3) 6 family attest
& $ra obligations attest <export|command|flag|route|env|error-path> --reason '<理由>' --repo "%TEMP%\oblig-full-sim5\repo"
& $ra obligations "%TEMP%\oblig-full-sim5\repo" --check --json   # exit 1；223 / 0 / 223；waived 248；attested 6
```

- **探针**：`command:runs`（已绑定关闭）与 `#ask`（自动 matched）waive → 均 exit 2，`error: nothing to waive: \`<id>\` has a recorded case`；状态不变（471 uncovered/waived 0）。
- **过滤/跳过**：248 个提案 waive id 与 207 bindings 后 blocking（471）求交：**全部仍 blocking → skipped 0**；39 组 exit 0、被拒 0；ADRs 009–047；attest 6/6 exit 0（ADRs 048–053），listed/unlisted 同前。
### 最终仍 blocking 的 223 条（分组）

- error-path（208）：`src/qagent/episode.py` 62、`src/qagent/agent.py` 33、`src/qagent/paper.py` 21、`src/qagent/data.py` 20、`src/qagent/materials.py` 19、`src/qagent/store.py` 15、`src/qagent/episode_runtime.py` 9、`src/qagent/paper_data.py` 7、`src/qagent/strategy.py` 6、`src/qagent/cli.py` 5、`src/qagent/planning.py` 5、`src/qagent/memory.py` 3、`src/qagent/backtest.py` 2、`src/qagent/paper_runner.py` 1。
- export（14）：`src/qagent/agent.py` 5、`src/qagent/data.py` 4、`src/qagent/memory.py` 2、`src/qagent/store.py` 2、`src/qagent/episode.py` 1。
- env（1）：`ENV` 1。
- export 14 清单：`compress_memory`、`definition`、`framework_section`、`render_action_report`、`text_schema`、`get_disclosures`、`get_news`、`get_research_reports`、`screen_etfs`、`set_episode_opportunity`、`apply_summary`、`fallback_summary`、`Store.get_snapshot`、`Store.memory_reject`。
- error 208 中 expert=0（26 条全关）；其余主因为内部/不可达（约 83 候选）、未录负向输入与 schema/seed 边界（见 `OBLIGATIONS-REACHABILITY.md`）。
### 结论与建议

- 若用户批准 207 bindings + 248 waive + 6 attest：真实 684 block → **223 block**（223 uncovered、0 family、248 waived、6 attested）；仍不可 lift，剩余 223 = error 208 + export 14 + env 1；另批准 env waiver → **222**。
- 第六批只用现有 184 cases（0 新录）；下一步按可达性报告执行第 7/8 批（materials 本地/参数/seed、agent validate/stream、data/paper_data、episode 决策、export render_action_report/framework_section/memory_reject + 新闻/公告/研报/筛选 seam）；`get_snapshot`/`set_episode_opportunity`、overflow 3 条、import 期 2 条建议 waive/决策。
- 风险：`ask-knowledge-*` Rust replay 收尾中；14 条绑定依赖其 stdout/effects 文案与 fixture 输入；`paper-create-bad-cash`/`ask-file-*`/`episode-run-*` 依赖现有录制证据；`env:QAGENT_KNOWLEDGE_DIR` 仍建议 waive；attest 指纹随 ledger 变化须最后执行；真实仓库无 active decisions，未执行 waive/attest。
## 第六次全批准模拟（2026-12-23；203 cases；227 bindings；第七批后）

仅在 `%TEMP%\oblig-full-sim6\repo`（203-case 仓库副本，排除 target）执行；真实仓库未激活 bindings/decisions、未 waive/attest、未改源码/case、未 `--evidence --write`。沿用 §1–§5 的 248 条 waive + 6 family attest（exact ids/组不变），纳入第七批 20 条（207→227；其中 1 条 `read_material:result["error"]` 为 Python worker 包装层边界项，两 URL case refs）。

### 结果总览
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（227 bindings，未 waive） | **451** | 6 | **457** | 0 | 0 | error 255 + export 171 + flag 16 + env 9；较 sim5 −20 |
| ① 248 条 waive 后 | **203** | 6 | **209** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **203** | **0** | **203** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `obligations --check --json`：**uncovered 203**（error-path **189** / export **13** / env **1**=`env:QAGENT_KNOWLEDGE_DIR`）、families []、**waived 248**、**attested 6**、wildcards 0、fallbacks 0、notes []；`--check` **exit 1**，文本 `Standing …: 203 block app lift`；CLI 无 `clear` 字段，按 blocking 非空 clear=false。
- 账目：**744 = matched 66 + bound 227 + waived 248 + uncovered 203**；相对第五次（223）**−20**（19 error + 1 export），与 §15 新增绑定一致；若用户批准 `env:QAGENT_KNOWLEDGE_DIR` out-of-scope waiver，最终 **202**。
### 执行命令与结果

```powershell
# 1) 副本激活 227 条 proposed bindings
Copy-Item "<repo>\rust\obligations-bindings.proposed.toml" "%TEMP%\oblig-full-sim6\repo\rust\obligations-bindings.toml"
& $ra obligations "%TEMP%\oblig-full-sim6\repo" --check --json   # 451 uncovered + 6 = 457 block
# 2) 39 组/248 ids waive（exact ids/reason 同第一次模拟附录 A）
& $ra obligations waive '<组内 exact ids…>' --reason '<组 reason>' --repo "%TEMP%\oblig-full-sim6\repo"
# 3) 6 family attest
& $ra obligations attest <export|command|flag|route|env|error-path> --reason '<理由>' --repo "%TEMP%\oblig-full-sim6\repo"
& $ra obligations "%TEMP%\oblig-full-sim6\repo" --check --json   # exit 1；203 / 0 / 203；waived 248；attested 6
```

- **探针**：`command:runs`（已绑定关闭）与 `#ask`（自动 matched）waive → 均 exit 2，`error: nothing to waive: \`<id>\` has a recorded case`；状态不变（451 uncovered/waived 0）。
- **过滤/跳过**：248 个提案 waive id 与 227 bindings 后 blocking（451）求交：**全部仍 blocking → skipped 0**；39 组 exit 0、被拒 0；ADRs 009–047；attest 6/6 exit 0（ADRs 048–053），listed/unlisted 同前。
### 最终仍 blocking 的 203 条（分组）

- error-path（189）：`src/qagent/episode.py` 55、`src/qagent/agent.py` 33、`src/qagent/data.py` 20、`src/qagent/paper.py` 20、`src/qagent/store.py` 13、`src/qagent/materials.py` 12、`src/qagent/episode_runtime.py` 9、`src/qagent/paper_data.py` 7、`src/qagent/strategy.py` 6、`src/qagent/cli.py` 5、`src/qagent/planning.py` 4、`src/qagent/memory.py` 3、`src/qagent/backtest.py` 2。
- export（13）：`src/qagent/agent.py` 5、`src/qagent/data.py` 4、`src/qagent/memory.py` 2、`src/qagent/episode.py` 1、`src/qagent/store.py` 1。
- env（1）：`ENV` 1。
- export 13 清单：`compress_memory`、`definition`、`framework_section`、`render_action_report`、`text_schema`、`get_disclosures`、`get_news`、`get_research_reports`、`screen_etfs`、`set_episode_opportunity`、`apply_summary`、`fallback_summary`、`Store.get_snapshot`。
- 边界项：`materials.read_material:raise ValueError(result["error"])`（两 URL case）为 Python worker 子进程包装层；Rust 进程内无该层；按“源码 raise 执行”已并入，若审阅剔除则 227→226、最终 203→204、verify 452/458，其余不变。
### 结论与建议

- 若用户批准 227 bindings + 248 waive + 6 attest：真实 684 block → **203 block**（203 uncovered、0 family、248 waived、6 attested）；仍不可 lift，剩余 203 = error 189 + export 13 + env 1；另批准 env waiver → **202**。
- 下一步按可达性报告第 8 批：materials 远端 `_fetch`/HTML 与剩余 12（需 materials urlopen seam/边界决策）、episode `_validate_decision`/机会/decide 等 55 条、agent validate/stream/dispatch 33 条、data/paper_data 27 条（news/reports/disclosures/screen 需新 `fake_call` 分支 + Rust fixture）、paper 20、store 13、export 13（render_action_report/framework_section 可新 case；news×4 需 seam；overflow 3；import 期 2；无调用者 2 建议 waive）；预计第 8 批后再 −20～30 到约 170–180，残余地板约 85–95（waive/attest/决策）。
- 风险：materials worker seam 与 `result["error"]` 边界；Rust replay 203/203 稳定性；`QAGENT_KNOWLEDGE_DIR` waiver；attest 指纹/ledger 变化；真实仓库无 active decisions，未执行 waive/attest。
## 第七次全批准模拟（2026-12-23；220 cases；240 bindings；第八批后）

仅在 `%TEMP%\oblig-full-sim7\repo`（220-case 仓库副本，排除 target）执行；真实仓库未激活 bindings/decisions、未 waive/attest、未改源码/case、未 `--evidence --write`（真实证据保持 lead 的 203 状态；220 证据只在 `verify8` 副本内刷新）。沿用 §1–§5 的 248 条 waive + 6 family attest（exact ids/组不变），纳入第八批 13 条（227→240；另 2 条既有 binding 强化 cases，不新增 id）。

### 结果总览
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，203 证据） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（240 bindings，未 waive） | **438** | 6 | **444** | 0 | 0 | error 244 + export 169 + flag 16 + env 9；较 sim6 −13 |
| ① 248 条 waive 后 | **190** | 6 | **196** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **190** | **0** | **190** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `obligations --check --json`：**uncovered 190**（error-path **178** / export **11** / env **1**=`env:QAGENT_KNOWLEDGE_DIR`）、families []、**waived 248**、**attested 6**、wildcards 0、fallbacks 0、notes []；`--check` **exit 1**，文本 `Standing …: 190 block app lift`；CLI 无 `clear` 字段，按 blocking 非空 clear=false。
- 账目：**744 = matched 66 + bound 240 + waived 248 + uncovered 190**；相对第六次（203）**−13**（11 error + 2 export），与 §16 新增绑定一致；若批准 `env:QAGENT_KNOWLEDGE_DIR` out-of-scope waiver 则 **189**；若另采纳 disclosures export 宽口径（本批不采纳）则 **188**。
### 执行命令与结果

```powershell
# 1) 副本（220 cases）激活 240 条 proposed bindings
Copy-Item "<repo>\rust\obligations-bindings.proposed.toml" "%TEMP%\oblig-full-sim7\repo\rust\obligations-bindings.toml"
& $ra obligations "%TEMP%\oblig-full-sim7\repo" --check --json   # 438 uncovered + 6 = 444 block
# 2) 39 组/248 ids waive（exact ids/reason 同第一次模拟附录 A）
& $ra obligations waive '<组内 exact ids…>' --reason '<组 reason>' --repo "%TEMP%\oblig-full-sim7\repo"
# 3) 6 family attest
& $ra obligations attest <export|command|flag|route|env|error-path> --reason '<理由>' --repo "%TEMP%\oblig-full-sim7\repo"
& $ra obligations "%TEMP%\oblig-full-sim7\repo" --check --json   # exit 1；190 / 0 / 190；waived 248；attested 6
```

- **探针**：`command:runs`（已绑定关闭）与 `#ask`（自动 matched）waive → 均 exit 2，`error: nothing to waive: \`<id>\` has a recorded case`；状态不变（438 uncovered/waived 0）。
- **过滤/跳过**：248 个提案 waive id 与 240 bindings 后 blocking（438）求交：**全部仍 blocking → skipped 0**；39 组 exit 0、被拒 0；ADRs 009–047；attest 6/6 exit 0（ADRs 048–053），listed/unlisted 同前。
### 最终仍 blocking 的 190 条（分组）

- error-path（178）：`src/qagent/episode.py` 54、`src/qagent/agent.py` 24、`src/qagent/paper.py` 20、`src/qagent/data.py` 19、`src/qagent/store.py` 13、`src/qagent/materials.py` 12、`src/qagent/episode_runtime.py` 9、`src/qagent/paper_data.py` 7、`src/qagent/strategy.py` 6、`src/qagent/cli.py` 5、`src/qagent/planning.py` 4、`src/qagent/memory.py` 3、`src/qagent/backtest.py` 2。
- export（11）：`src/qagent/data.py` 4、`src/qagent/agent.py` 3、`src/qagent/memory.py` 2、`src/qagent/episode.py` 1、`src/qagent/store.py` 1。
- env（1）：`ENV` 1。
- export 11 清单：`compress_memory`、`definition`、`text_schema`、`get_disclosures`、`get_news`、`get_research_reports`、`screen_etfs`、`set_episode_opportunity`、`apply_summary`、`fallback_summary`、`Store.get_snapshot`。
### 结论与建议

- 若用户批准 240 bindings + 248 waive + 6 attest：真实 684 block → **190 block**（190 uncovered、0 family、248 waived、6 attested）；仍不可 lift，剩余 190 = error 178 + export 11 + env 1；另批准 env waiver → **189**。
- 下一步（第 9 批/后续）：materials 剩余 12（远端 `_fetch`/HTML 需 materials urlopen seam + 边界项）、episode 54（`_validate_decision`/机会/decide）、agent 24（streamed 4、dispatch/run、compress）、data 19 + paper_data 7（calendar/history/quotes fixture + 新闻/公告/研报/筛选 fake_call+成功 case）、paper 20、store 13、export 11（render_action_report/framework_section 已关；余 data 4 需 seam+成功 case、overflow 3、import 2、无调用者 2 建议 waive）；预计后续批次后再 −20～30 至约 160–170，地板约 85–95（waive/attest/决策）。
- 风险：220 cases 的 Rust 全量 replay 收尾；ask-tool schema 顺序；client env 形态；action-report partial/exit1 口径；disclosures export 边界；`QAGENT_KNOWLEDGE_DIR` waiver；attest 指纹/ledger 变化；真实仓库无 active decisions。
## 第八次全批准模拟（2026-12-23；238 cases；256 bindings；第九批后）

仅在 `%TEMP%\oblig-full-sim8\repo`（238-case 仓库副本，排除 target）执行；真实仓库未激活 bindings/decisions、未 waive/attest、未改源码/case、未 `--evidence --write`（真实证据由 lead 刷新为 238/744；副本 238 证据基线 438/444）。沿用 §1–§5 的 248 条 waive + 6 family attest（exact ids/组不变），纳入第九批 16 条 error（240→256；另 3 条既有 export 强化 cases：render_action_report、run_session、status_session，不新增 id）。

### 结果总览
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，238 证据） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（256 bindings，未 waive） | **422** | 6 | **428** | 0 | 0 | error 228 + export 169 + flag 16 + env 9；较 sim7 −16 |
| ① 248 条 waive 后 | **174** | 6 | **180** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **174** | **0** | **174** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `obligations --check --json`：**uncovered 174**（error-path **162** / export **11** / env **1**=`env:QAGENT_KNOWLEDGE_DIR`）、families []、**waived 248**、**attested 6**、wildcards 0、fallbacks 0、notes []；`--check` **exit 1**，文本 `Standing …: 174 block app lift`；CLI 无 `clear` 字段，按 blocking 非空 clear=false。
- 账目：**744 = matched 66 + bound 256 + waived 248 + uncovered 174**；相对第七次（190）**−16**；env waiver → **173**；disclosures 宽口径 → **172**；worker 边界剔除 → **175**。
### 执行命令与结果

```powershell
# 1) 副本（238 cases）激活 256 条 proposed bindings
Copy-Item "<repo>\rust\obligations-bindings.proposed.toml" "%TEMP%\oblig-full-sim8\repo\rust\obligations-bindings.toml"
& $ra obligations "%TEMP%\oblig-full-sim8\repo" --check --json   # 422 uncovered + 6 = 428 block
# 2) 39 组/248 ids waive（exact ids/reason 同第一次模拟附录 A）
& $ra obligations waive '<组内 exact ids…>' --reason '<组 reason>' --repo "%TEMP%\oblig-full-sim8\repo"
# 3) 6 family attest
& $ra obligations attest <export|command|flag|route|env|error-path> --reason '<理由>' --repo "%TEMP%\oblig-full-sim8\repo"
& $ra obligations "%TEMP%\oblig-full-sim8\repo" --check --json   # exit 1；174 / 0 / 174；waived 248；attested 6
```

- **探针**：`command:runs`（已绑定关闭）与 `#ask`（自动 matched）waive → 均 exit 2，`error: nothing to waive: \`<id>\` has a recorded case`；状态不变（422 uncovered/waived 0）。
- **过滤/跳过**：248 个提案 waive id 与 256 bindings 后 blocking（422）求交：全部仍 blocking → skipped 0；39 组 exit 0、被拒 0；ADRs 009–047；attest 6/6 exit 0（ADRs 048–053）。
### 最终仍 blocking 的 174 条（分组）

- error-path（162）：`src/qagent/episode.py` 50、`src/qagent/agent.py` 19、`src/qagent/data.py` 19、`src/qagent/paper.py` 14、`src/qagent/store.py` 13、`src/qagent/materials.py` 12、`src/qagent/episode_runtime.py` 9、`src/qagent/paper_data.py` 7、`src/qagent/strategy.py` 6、`src/qagent/cli.py` 5、`src/qagent/planning.py` 4、`src/qagent/memory.py` 3、`src/qagent/backtest.py` 1。
- export（11）：`src/qagent/data.py` 4、`src/qagent/agent.py` 3、`src/qagent/memory.py` 2、`src/qagent/episode.py` 1、`src/qagent/store.py` 1。
- env（1）：`ENV` 1。
- export 11 清单：`compress_memory`、`definition`、`text_schema`、`get_disclosures`、`get_news`、`get_research_reports`、`screen_etfs`、`set_episode_opportunity`、`apply_summary`、`fallback_summary`、`Store.get_snapshot`。
### 结论与建议

- 若用户批准 256 bindings + 248 waive + 6 attest：真实 684 block → **174 block**（174 uncovered、0 family、248 waived、6 attested）；仍不可 lift，剩余 174 = error 162 + export 11 + env 1；env waiver → **173**。
- 后续（第 10 批/决策）：A2 剩余 48 + A3 11（`OBLIGATIONS-RESIDUAL-DRAFT.md` 同步：基线 190→174，A1 14 + A2 2 已关；工具参数过长 B6→A1 更正）；重点 materials 远端/HTML（fetch seam）、episode `_validate_decision` 8、streamed 4、paper `_decimal` 3、paper_data、data calendar/history/quotes、paper invalid params（可达，A2）；C 决策 17（export 11、env、overflow、import、无调用者、chat）；地板估算 ~98–115（推荐处理；B 98 + C 13～17）。
- 风险：238 cases 的 Python 全量 replay 进行中、Rust 待跑；`45f531e` fixture now 注入为 `ask-action-report-plan`/`paper-run-*` 前置；边界项 disclosures/worker/import2；env waiver；attest 指纹；真实仓库无 active decisions。
## 第九次全批准模拟（2026-12-23；253 cases；271 bindings；第十批后）

仅在 `%TEMP%\oblig-full-sim9\repo`（253-case 仓库副本，排除 target）执行；真实仓库未激活 bindings/decisions、未 waive/attest、未改源码/case、未 `--evidence --write`（lead 已刷新真实证据 253/744；副本 253 基线 422/428）。沿用 §1–§5 的 248 条 waive + 6 family attest（exact ids/组不变），纳入第十批 15 条（256→271；4 export + 11 error；0 强化）。

### 结果总览
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，253 证据） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（271 bindings，未 waive） | **407** | 6 | **413** | 0 | 0 | error 217 + export 165 + flag 16 + env 9；较 sim8 −15 |
| ① 248 条 waive 后 | **159** | 6 | **165** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **159** | **0** | **159** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `obligations --check --json`：**uncovered 159**（error-path **151** / export **7** / env **1**=`env:QAGENT_KNOWLEDGE_DIR`）、families []、**waived 248**、**attested 6**、wildcards 0、fallbacks 0、notes []；`--check` **exit 1**，文本 `Standing …: 159 block app lift`。
- 账目：**744 = matched 66 + bound 271 + waived 248 + uncovered 159**；相对第八次（174）**−15**；env waiver → **158**；剔除 allocation warnings 两条边界 → **161**；worker 边界剔除 → **160**；import2 绑定 → **157**。
### 执行命令与结果

```powershell
# 1) 副本（253 cases）激活 271 条 proposed bindings
Copy-Item "<repo>\rust\obligations-bindings.proposed.toml" "%TEMP%\oblig-full-sim9\repo\rust\obligations-bindings.toml"
& $ra obligations "%TEMP%\oblig-full-sim9\repo" --check --json   # 407 uncovered + 6 = 413 block
# 2) 39 组/248 ids waive（exact ids/reason 同第一次模拟附录 A）
& $ra obligations waive '<组内 exact ids…>' --reason '<组 reason>' --repo "%TEMP%\oblig-full-sim9\repo"
# 3) 6 family attest
& $ra obligations attest <export|command|flag|route|env|error-path> --reason '<理由>' --repo "%TEMP%\oblig-full-sim9\repo"
& $ra obligations "%TEMP%\oblig-full-sim9\repo" --check --json   # exit 1；159 / 0 / 159；waived 248；attested 6
```

- **探针**：`command:runs`（已绑定关闭）与 `#ask`（自动 matched）waive → 均 exit 2，`error: nothing to waive: \`<id>\` has a recorded case`；状态不变（407 uncovered/waived 0）。
- **过滤/跳过**：248 个提案 waive id 与 271 bindings 后 blocking（407）求交：全部仍 blocking → skipped 0；39 组 exit 0、被拒 0；ADRs 009–047；attest 6/6 exit 0（ADRs 048–053）。
### 最终仍 blocking 的 159 条（分组）

- error-path（151）：`src/qagent/episode.py` 48、`src/qagent/agent.py` 19、`src/qagent/paper.py` 13、`src/qagent/store.py` 13、`src/qagent/data.py` 12、`src/qagent/materials.py` 12、`src/qagent/episode_runtime.py` 9、`src/qagent/paper_data.py` 7、`src/qagent/strategy.py` 6、`src/qagent/cli.py` 4、`src/qagent/planning.py` 4、`src/qagent/memory.py` 3、`src/qagent/backtest.py` 1。
- export（7）：`src/qagent/agent.py` 3、`src/qagent/memory.py` 2、`src/qagent/episode.py` 1、`src/qagent/store.py` 1。
- env（1）：`ENV` 1。
- export 7 清单：`compress_memory`、`definition`、`text_schema`、`set_episode_opportunity`、`apply_summary`、`fallback_summary`、`Store.get_snapshot`。
### 结论与建议

- 若用户批准 271 bindings + 248 waive + 6 attest：真实 684 block → **159 block**（159 uncovered、0 family、248 waived、6 attested）；仍不可 lift，剩余 159 = error 151 + export 7 + env 1；env waiver → **158**；allocation 两例若按严格口径剔除 → 161。
- 后续：A2 24（materials 11、episode `_validate_decision` 7、dispatch_episode 4、memory `_snapshot` 1 用现有 `run-mem-bad-summary` seed 新 case、read_material 1 + A3 10）+ B101 + C24（C1 overflow6、C2 import2、C3 无调用者2、C5 env1、C6 chat2、C7 streamed4、C8 invalid params1、C9 paper_data6）；第 11 批优先级：memory summary 1 条低成本 + materials 远端/HTML（fetch seam）/其它 A2；C7/C8/C9 需协议/fixture/宽口径决策或 waive；地板约 101–125（推荐处理）。
- 风险：253 cases 的 Python 全量 replay 进行中、Rust 待跑；allocation warnings 边界；paper_data wrapper/streamed 协议/Invalid params Rust fixture；worker 边界、import2、env waiver；attest 指纹；真实仓库无 active decisions。
## 第十次全批准模拟（2026-12-23；260 cases；278 bindings；第十一批后）

仅在 `%TEMP%\oblig-full-sim10\repo`（260-case 仓库副本，排除 target）执行；真实仓库未激活 bindings/decisions、未 waive/attest、未改源码/case、未 `--evidence --write`（lead 已刷新真实证据 260/744；副本 260 基线 407/413）。沿用 §1–§5 的 248 条 waive + 6 family attest（exact ids/组不变），纳入第十一批 7 条（271→278；全 error：memory summary、dispatch 先调查、交易指标、streamed 4）。

### 结果总览
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，260 证据） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（278 bindings，未 waive） | **400** | 6 | **406** | 0 | 0 | error 210 + export 165 + flag 16 + env 9；较 sim9 −7 |
| ① 248 条 waive 后 | **152** | 6 | **158** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **152** | **0** | **152** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `obligations --check --json`：**uncovered 152**（error-path **144** / export **7** / env **1**=`env:QAGENT_KNOWLEDGE_DIR`）、families []、**waived 248**、**attested 6**、wildcards 0、fallbacks 0、notes []；`--check` **exit 1**，文本 `Standing …: 152 block app lift`。
- 账目：**744 = matched 66 + bound 278 + waived 248 + uncovered 152**；相对第九次（159）**−7**；env waiver → **151**；worker 边界剔除 → **153**；allocation 严格剔除 → **154**；import2 绑定 → **150**。
### 执行命令与结果

```powershell
# 1) 副本（260 cases）激活 278 条 proposed bindings
Copy-Item "<repo>\rust\obligations-bindings.proposed.toml" "%TEMP%\oblig-full-sim10\repo\rust\obligations-bindings.toml"
& $ra obligations "%TEMP%\oblig-full-sim10\repo" --check --json   # 400 uncovered + 6 = 406 block
# 2) 39 组/248 ids waive（exact ids/reason 同第一次模拟附录 A）
& $ra obligations waive '<组内 exact ids…>' --reason '<组 reason>' --repo "%TEMP%\oblig-full-sim10\repo"
# 3) 6 family attest
& $ra obligations attest <export|command|flag|route|env|error-path> --reason '<理由>' --repo "%TEMP%\oblig-full-sim10\repo"
& $ra obligations "%TEMP%\oblig-full-sim10\repo" --check --json   # exit 1；152 / 0 / 152；waived 248；attested 6
```

- **探针**：`command:runs`（已绑定关闭）与 `#ask`（自动 matched）waive → exit 2，`error: nothing to waive: \`<id>\` has a recorded case`；状态不变（400 uncovered/waived 0）。
- **过滤/跳过**：248 个提案 waive id 与 278 bindings 后 blocking（400）求交：全部仍 blocking → skipped 0；39 组 exit 0、被拒 0；ADRs 009–047；attest 6/6 exit 0（ADRs 048–053）。
### 最终仍 blocking 的 152 条（分组）

- error-path（144）：`src/qagent/episode.py` 48、`src/qagent/agent.py` 15、`src/qagent/paper.py` 13、`src/qagent/store.py` 13、`src/qagent/data.py` 12、`src/qagent/materials.py` 12、`src/qagent/episode_runtime.py` 7、`src/qagent/paper_data.py` 7、`src/qagent/strategy.py` 6、`src/qagent/cli.py` 4、`src/qagent/planning.py` 4、`src/qagent/memory.py` 2、`src/qagent/backtest.py` 1。
- export（7）：`src/qagent/agent.py` 3、`src/qagent/memory.py` 2、`src/qagent/episode.py` 1、`src/qagent/store.py` 1。
- env（1）：`ENV` 1。
- export 7 清单：`compress_memory`、`definition`、`text_schema`、`set_episode_opportunity`、`apply_summary`、`fallback_summary`、`Store.get_snapshot`。
### 结论与建议

- 若用户批准 278 bindings + 248 waive + 6 attest：真实 684 block → **152 block**（152 uncovered、0 family、248 waived、6 attested）；仍不可 lift，剩余 152 = error 144 + export 7 + env 1；env waiver → **151**。
- 后续：A10（A3 only）、B112、C30（C1 6/C2 2/C3 2/C5 1/C6 2/C8 1/C9 6/C10 10）；地板：A 全关 → 142=B112+C30；B waive → C30；推荐下界≈112，保守 112–142（C8+C9+C10 暂缓 17 → 129–142）。第 12 批重点是 C 类决策（import2 绑定 −2、overflow 1 case −6、env waive −1、C3 无调用者 waive −2、C6 chat 2、C8/C9/C10 fixture/wrapper/seam）与 A3/地板确认。
- 风险：260 cases 的 Python 全量 replay 进行中、Rust 待跑；streamed 4 条依赖 `a77db5c` chunks 对齐（无 usage、证据在 run report）；C8/C9/C10 需 fixture/wrapper/宽口径/fetch seam；worker/allocation/import2/env 边界；attest 指纹；真实仓库无 active decisions。
## 第十一次全批准模拟（2026-12-23；264 cases；282 bindings；第十二批后）

仅在 `%TEMP%\oblig-full-sim11\repo`（264-case 仓库副本，排除 target）执行；真实仓库未激活 bindings/decisions、未 waive/attest、未改源码/case、未 `--evidence --write`（lead 已刷新真实证据 264/744；副本 264 基线 400/406）。沿用 §1–§5 的 248 条 waive + 6 family attest（exact ids/组不变），纳入第十二批 4 条 error（278→282；cli 来源包、opportunity 大 JSON、paper step attempt limit、paper `_target`）。

### 结果总览
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，264 证据） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（282 bindings，未 waive） | **396** | 6 | **402** | 0 | 0 | error 206 + export 165 + flag 16 + env 9；较 sim10 −4 |
| ① 248 条 waive 后 | **148** | 6 | **154** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **148** | **0** | **148** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `obligations --check --json`：**uncovered 148**（error-path **140** / export **7** / env **1**=`env:QAGENT_KNOWLEDGE_DIR`）、families []、**waived 248**、**attested 6**、wildcards 0、fallbacks 0、notes []；`--check` **exit 1**，文本 `Standing …: 148 block app lift`。
- 账目：**744 = matched 66 + bound 282 + waived 248 + uncovered 148**；相对第十次（152）**−4**；env waiver → **147**；worker 剔除 → **149**；allocation 严格剔除 → **150**；import2 绑定 → **146**；第 13 批关 attempt limit → **147**；若同批关 review_projection → **146**。
### 执行命令与结果

```powershell
# 1) 副本（264 cases）激活 282 条 proposed bindings
Copy-Item "<repo>\rust\obligations-bindings.proposed.toml" "%TEMP%\oblig-full-sim11\repo\rust\obligations-bindings.toml"
& $ra obligations "%TEMP%\oblig-full-sim11\repo" --check --json   # 396 uncovered + 6 = 402 block
# 2) 39 组/248 ids waive（exact ids/reason 同第一次模拟附录 A）
& $ra obligations waive '<组内 exact ids…>' --reason '<组 reason>' --repo "%TEMP%\oblig-full-sim11\repo"
# 3) 6 family attest
& $ra obligations attest <export|command|flag|route|env|error-path> --reason '<理由>' --repo "%TEMP%\oblig-full-sim11\repo"
& $ra obligations "%TEMP%\oblig-full-sim11\repo" --check --json   # exit 1；148 / 0 / 148；waived 248；attested 6
```

- **探针**：`command:runs`（已绑定关闭）与 `#ask`（自动 matched）waive → exit 2，`error: nothing to waive: \`<id>\` has a recorded case`；状态不变（396 uncovered/waived 0）。
- **过滤/跳过**：248 个提案 waive id 与 282 bindings 后 blocking（396）求交：全部仍 blocking → skipped 0；39 组 exit 0、被拒 0；ADRs 009–047；attest 6/6 exit 0（ADRs 048–053）。
### 最终仍 blocking 的 148 条（分组）

- error-path（140）：`src/qagent/episode.py` 47、`src/qagent/agent.py` 15、`src/qagent/store.py` 13、`src/qagent/data.py` 12、`src/qagent/materials.py` 12、`src/qagent/paper.py` 11、`src/qagent/episode_runtime.py` 7、`src/qagent/paper_data.py` 7、`src/qagent/strategy.py` 6、`src/qagent/planning.py` 4、`src/qagent/cli.py` 3、`src/qagent/memory.py` 2、`src/qagent/backtest.py` 1。
- export（7）：`src/qagent/agent.py` 3、`src/qagent/memory.py` 2、`src/qagent/episode.py` 1、`src/qagent/store.py` 1。
- env（1）：`ENV` 1。
- export 7 清单：`compress_memory`、`definition`、`text_schema`、`set_episode_opportunity`、`apply_summary`、`fallback_summary`、`Store.get_snapshot`。
### 结论与建议

- 若用户批准 282 bindings + 248 waive + 6 attest：真实 684 block → **148 block**（148 uncovered、0 family、248 waived、6 attested）；仍不可 lift，剩余 148 = error 140 + export 7 + env 1；env waiver → **147**。
- 后续：A3（A2 1：attempt limit；A3 2：review_projection + run_research budget）、B115、C30；第 13 批：attempt limit（1，低成本）→ 147；可选 review_projection（1，seed 膨胀）→ 146；地板：A 全关 3 → 145=B115+C30；B waive → C30；推荐下界≈115，保守 115–145（C8+C9+C10 暂缓 17 → 132–145）。
- 风险：264 cases 的 Python 全量 replay 进行中、Rust 待跑；opportunity 大 JSON 用约 30k `--event`（实测可录制）；C8/C9/C10 需 fixture/wrapper/宽口径/fetch seam；review_projection seed 膨胀约束；worker/allocation/import2/env 边界；attest 指纹；真实仓库无 active decisions。
## 第十二次全批准模拟（2026-12-23；266 cases；284 bindings；第十三批后）

仅在 `%TEMP%\oblig-full-sim12\repo`（266-case 仓库副本，排除 target）执行；真实仓库未激活 bindings/decisions、未 waive/attest、未改源码/case、未 `--evidence --write`（lead 已刷新真实证据 266/744；副本 266 基线 396/402）。沿用 §1–§5 的 248 条 waive + 6 family attest（exact ids/组不变），纳入第十三批 2 条 error（282→284；episode attempt limit、review_projection over budget）。

### 结果总览
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，266 证据） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（284 bindings，未 waive） | **394** | 6 | **400** | 0 | 0 | error 204 + export 165 + flag 16 + env 9；较 sim11 −2 |
| ① 248 条 waive 后 | **146** | 6 | **152** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **146** | **0** | **146** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `obligations --check --json`：**uncovered 146**（error-path **138** / export **7** / env **1**=`env:QAGENT_KNOWLEDGE_DIR`）、families []、**waived 248**、**attested 6**、wildcards 0、fallbacks 0、notes []；`--check` **exit 1**，文本 `Standing …: 146 block app lift`。
- 账目：**744 = matched 66 + bound 284 + waived 248 + uncovered 146**；相对第十一次（148）**−2**；env waiver → **145**；worker 剔除 → **147**；allocation 严格剔除 → **148**；import2 绑定 → **144**。
### 执行命令与结果

```powershell
# 1) 副本（266 cases）激活 284 条 proposed bindings
Copy-Item "<repo>\rust\obligations-bindings.proposed.toml" "%TEMP%\oblig-full-sim12\repo\rust\obligations-bindings.toml"
& $ra obligations "%TEMP%\oblig-full-sim12\repo" --check --json   # 394 uncovered + 6 = 400 block
# 2) 39 组/248 ids waive（exact ids/reason 同第一次模拟附录 A）
& $ra obligations waive '<组内 exact ids…>' --reason '<组 reason>' --repo "%TEMP%\oblig-full-sim12\repo"
# 3) 6 family attest
& $ra obligations attest <export|command|flag|route|env|error-path> --reason '<理由>' --repo "%TEMP%\oblig-full-sim12\repo"
& $ra obligations "%TEMP%\oblig-full-sim12\repo" --check --json   # exit 1；146 / 0 / 146；waived 248；attested 6
```

- **探针**：`command:runs`（已绑定关闭）与 `#ask`（自动 matched）waive → exit 2，`error: nothing to waive: \`<id>\` has a recorded case`；状态不变（394 uncovered/waived 0）。
- **过滤/跳过**：248 个提案 waive id 与 284 bindings 后 blocking（394）求交：全部仍 blocking → skipped 0；39 组 exit 0、被拒 0；ADRs 009–047；attest 6/6 exit 0（ADRs 048–053）。
### 最终仍 blocking 的 146 条（分组）

- error-path（138）：`src/qagent/episode.py` 46、`src/qagent/agent.py` 15、`src/qagent/store.py` 13、`src/qagent/data.py` 12、`src/qagent/materials.py` 12、`src/qagent/paper.py` 11、`src/qagent/paper_data.py` 7、`src/qagent/episode_runtime.py` 6、`src/qagent/strategy.py` 6、`src/qagent/planning.py` 4、`src/qagent/cli.py` 3、`src/qagent/memory.py` 2、`src/qagent/backtest.py` 1。
- export（7）：`src/qagent/agent.py` 3、`src/qagent/memory.py` 2、`src/qagent/episode.py` 1、`src/qagent/store.py` 1。
- env（1）：`ENV` 1。
- export 7 清单：`compress_memory`、`definition`、`text_schema`、`set_episode_opportunity`、`apply_summary`、`fallback_summary`、`Store.get_snapshot`。
### 结论与建议

- 若用户批准 284 bindings + 248 waive + 6 attest：真实 684 block → **146 block**（146 uncovered、0 family、248 waived、6 attested）；仍不可 lift，剩余 146 = error 138 + export 7 + env 1；env waiver → **145**。
- 后续：残余 146 = A1（run_research 实验预算耗尽）+ B115 + C30；A2/A3 归零；第 14 批无低成本可达项（A1 需 13 次 backtest、effects 大 → 保留 A/转 C/waive；其余为 C30 决策/waive 与 B115 waive）；地板：A 全关 1 → 145=B115+C30；B waive → C30；推荐下界≈115，保守 115–145（C8+C9+C10 暂缓 17 → 132–145）。
- 风险：266 cases 的 Python 全量 replay 进行中、Rust 待跑；review_projection 依赖 big-ev 110,000 字符 seed；C8/C9/C10 需 fixture/wrapper/宽口径/fetch seam；worker/allocation/import2/env 边界；attest 指纹；真实仓库无 active decisions。
## 第十三次全批准模拟（2026-12-23；268 cases；286 bindings；第十四批后）

仅在 `%TEMP%\oblig-full-sim13\repo`（268-case 仓库副本，排除 target）执行；真实仓库未激活 bindings/decisions、未 waive/attest、未改源码/case、未 `--evidence --write`（lead 已刷新真实证据 268/744；副本 268 基线 394/400）。沿用 §1–§5 的 248 条 waive + 6 family attest（exact ids/组不变），纳入第十四批 2 条 error（284→286；chat `_chat_run`、`main` pending memory）；另 `Too many redirects` 复核 C10→B10（死代码，不影响 bindings）。

### 结果总览
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，268 证据） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（286 bindings，未 waive） | **392** | 6 | **398** | 0 | 0 | error 202 + export 165 + flag 16 + env 9；较 sim12 −2 |
| ① 248 条 waive 后 | **144** | 6 | **150** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **144** | **0** | **144** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `obligations --check --json`：**uncovered 144**（error-path **136** / export **7** / env **1**=`env:QAGENT_KNOWLEDGE_DIR`）、families []、**waived 248**、**attested 6**、wildcards 0、fallbacks 0、notes []；`--check` **exit 1**，文本 `Standing …: 144 block app lift`。
- 账目：**744 = matched 66 + bound 286 + waived 248 + uncovered 144**；相对第十二次（146）**−2**；env waiver → **143**；worker 剔除 → **145**；allocation 严格剔除 → **146**；import2 绑定 → **142**。
### 执行命令与结果

```powershell
# 1) 副本（268 cases）激活 286 条 proposed bindings
Copy-Item "<repo>\rust\obligations-bindings.proposed.toml" "%TEMP%\oblig-full-sim13\repo\rust\obligations-bindings.toml"
& $ra obligations "%TEMP%\oblig-full-sim13\repo" --check --json   # 392 uncovered + 6 = 398 block
# 2) 39 组/248 ids waive（exact ids/reason 同第一次模拟附录 A）
& $ra obligations waive '<组内 exact ids…>' --reason '<组 reason>' --repo "%TEMP%\oblig-full-sim13\repo"
# 3) 6 family attest
& $ra obligations attest <export|command|flag|route|env|error-path> --reason '<理由>' --repo "%TEMP%\oblig-full-sim13\repo"
& $ra obligations "%TEMP%\oblig-full-sim13\repo" --check --json   # exit 1；144 / 0 / 144；waived 248；attested 6
```

- **探针**：`command:runs`（已绑定关闭）与 `#ask`（自动 matched）waive → exit 2，`error: nothing to waive: \`<id>\` has a recorded case`；状态不变（392 uncovered/waived 0）。
- **过滤/跳过**：248 个提案 waive id 与 286 bindings 后 blocking（392）求交：全部仍 blocking → skipped 0；39 组 exit 0、被拒 0；ADRs 009–047；attest 6/6 exit 0（ADRs 048–053）。
### 最终仍 blocking 的 144 条（分组）

- error-path（136）：`src/qagent/episode.py` 46、`src/qagent/agent.py` 15、`src/qagent/store.py` 13、`src/qagent/data.py` 12、`src/qagent/materials.py` 12、`src/qagent/paper.py` 11、`src/qagent/paper_data.py` 7、`src/qagent/episode_runtime.py` 6、`src/qagent/strategy.py` 6、`src/qagent/planning.py` 4、`src/qagent/memory.py` 2、`src/qagent/backtest.py` 1、`src/qagent/cli.py` 1。
- export（7）：`src/qagent/agent.py` 3、`src/qagent/memory.py` 2、`src/qagent/episode.py` 1、`src/qagent/store.py` 1。
- env（1）：`ENV` 1。
- export 7 清单：`compress_memory`、`definition`、`text_schema`、`set_episode_opportunity`、`apply_summary`、`fallback_summary`、`Store.get_snapshot`。
### 结论与建议（最终）

- 若用户批准 286 bindings + 248 waive + 6 attest：真实 684 block → **144 block**（144 uncovered、0 family、248 waived、6 attested）；仍不可 lift，剩余 144 = error 136 + export 7 + env 1；env waiver → **143**。
- 最终 A/B/C：**144 = A1（1：run_research 实验预算耗尽）+ B116（B1 18、B2 11、B3 9、B4 8、B5 6、B6 12、B7 13、B8 10、B9 13、B10 16）+ C27（C1 6、C2 2、C3 2、C5 1、C8 1、C9 6、C10 9）**；A2/A3 归零；C4/C6/C7 已关闭；`Too many redirects` C10→B10（死代码）。
- 第 15 批：无低成本可达项；C10 需远端 fetch seam（9）、C9/C8 需宽口径/fixture（7）、C1 overflow（6）、C2/C3/C5 决策（5）、A1 高成本（1）；建议收尾进入 waive/决策审批。地板：A 全关 1 → 143=B116+C27；B waive → C27；推荐下界≈116；保守 116–143（C8+C9+C10 暂缓 16 → 132–143）。
- 风险：268 cases 的 Python 全量 replay 进行中、Rust 待跑；chat 2 条依赖 `.stdin`/qa-seed；Too many redirects 死代码判定依赖 range(4)/:67（改 redirect 逻辑需复核）；C8/C9/C10 需 fixture/wrapper/fetch seam；worker/allocation/import2/env 边界；attest 指纹；真实仓库无 active decisions。
## 第十四次全批准模拟（2026-12-23；270 cases；288 bindings；第十五批后）

仅在 `%TEMP%\oblig-full-sim14\repo`（270-case 仓库副本，排除 target）执行；真实仓库未激活 bindings/decisions、未 waive/attest、未改源码/case、未 `--evidence --write`（lead 已刷新真实证据 270/744；副本 270 基线 392/398）。沿用 §1–§5 的 248 条 waive + 6 family attest（exact ids/组不变），纳入第十五批 2 条 error（286→288；`ask-experiment-budget` 实验预算耗尽、`paper-create-invalid-calendar-params` Invalid paper session parameters）；A1/C8 归零。

### 结果总览
| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，270 证据） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（288 bindings，未 waive） | **390** | 6 | **396** | 0 | 0 | error 200 + export 165 + flag 16 + env 9；较 sim13 −2 |
| ① 248 条 waive 后 | **142** | 6 | **148** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **142** | **0** | **142** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `obligations --check --json`：**uncovered 142**（error-path **134** / export **7** / env **1**=`env:QAGENT_KNOWLEDGE_DIR`）、families []、**waived 248**、**attested 6**、wildcards 0、fallbacks 0、notes []；`--check` **exit 1**，文本 `Standing …: 142 block app lift`。
- 账目：**744 = matched 66 + bound 288 + waived 248 + uncovered 142**；相对第十三次（144）**−2**；env waiver → **141**；worker 剔除 → **143**；allocation 严格剔除 → **144**；import2 绑定 → **140**。
### 执行命令与结果

```powershell
# 1) 副本（270 cases）激活 288 条 proposed bindings
Copy-Item "<repo>\rust\obligations-bindings.proposed.toml" "%TEMP%\oblig-full-sim14\repo\rust\obligations-bindings.toml"
& $ra obligations "%TEMP%\oblig-full-sim14\repo" --check --json   # 390 uncovered + 6 = 396 block
# 2) 39 组/248 ids waive（exact ids/reason 同第一次模拟附录 A）
& $ra obligations waive '<组内 exact ids…>' --reason '<组 reason>' --repo "%TEMP%\oblig-full-sim14\repo"
# 3) 6 family attest
& $ra obligations attest <export|command|flag|route|env|error-path> --reason '<理由>' --repo "%TEMP%\oblig-full-sim14\repo"
& $ra obligations "%TEMP%\oblig-full-sim14\repo" --check --json   # exit 1；142 / 0 / 142；waived 248；attested 6
```

- **探针**：`command:runs`（已绑定关闭）与 `#ask`（自动 matched）waive → exit 2，`error: nothing to waive: \`<id>\` has a recorded case`；状态不变（390 uncovered/waived 0）。
- **过滤/跳过**：248 个提案 waive id 与 288 bindings 后 blocking（390）求交：全部仍 blocking → skipped 0；39 组 exit 0、被拒 0；ADRs 009–047；attest 6/6 exit 0（ADRs 048–053）。
### 最终仍 blocking 的 142 条（分组）

- error-path（134）：`src/qagent/episode.py` 46、`src/qagent/agent.py` 14、`src/qagent/store.py` 13、`src/qagent/data.py` 12、`src/qagent/materials.py` 12、`src/qagent/paper.py` 10、`src/qagent/paper_data.py` 7、`src/qagent/episode_runtime.py` 6、`src/qagent/strategy.py` 6、`src/qagent/planning.py` 4、`src/qagent/memory.py` 2、`src/qagent/backtest.py` 1、`src/qagent/cli.py` 1。
- export（7）：`src/qagent/agent.py` 3、`src/qagent/memory.py` 2、`src/qagent/episode.py` 1、`src/qagent/store.py` 1。
- env（1）：`ENV` 1。
- export 7 清单：`compress_memory`、`definition`、`text_schema`、`set_episode_opportunity`、`apply_summary`、`fallback_summary`、`Store.get_snapshot`。
### 结论与建议（最终）

- 若用户批准 288 bindings + 248 waive + 6 attest：真实 684 block → **142 block**（142 uncovered、0 family、248 waived、6 attested）；仍不可 lift，剩余 142 = error 134 + export 7 + env 1；env waiver → **141**。
- 最终 A/B/C：**142 = A0 + B116（B1 18、B2 11、B3 9、B4 8、B5 6、B6 12、B7 13、B8 10、B9 13、B10 16）+ C26（C1 6、C2 2、C3 2、C5 1、C9 6、C10 9）**；A1/A2/A3 归零；C4/C6/C7/C8 已关闭；Too many redirects 在 B10。
- 第 16 批：无低成本可达项；B116 批量 waive 审批 + C26 决策/豁免（C10 app 级 fetch seam 9、C9 wrapper 6、C1 overflow 6、C2 import 2、C3 无调用者 2、C5 env 1）；地板：B 全 waive → C26；推荐下界≈116；保守 116–142（C9+C10 暂缓 15 → 131–142）。
- 风险：270 cases Python/Rust replay 收尾；Rust 工作树改动（fixture/data client/data test）未提交；C10 模块级覆盖但 app 级需夹具/豁免；C9 三处覆盖缺口；C1 摘要为空可达但无场景、apply_summary 字符数 error 仅直接 API；B116 人工 waive；attest 指纹；真实仓库无 active decisions。


## 第十五次全批准模拟（2026-12-24；348 cases；297 bindings；第十八批 C10 后）

在 `%TEMP%` 副本（`oblig-full-sim20` / verify19 同源）执行 297 bindings + 248 waive + 6 attest。唯一账本：**evidence cli_cases=348、entries=744**。

| 阶段 | uncovered | family blockers | block | waived | attested | 说明 |
|---|---:|---:|---:|---:|---:|---|
| 真实仓库（当前，348 证据，未激活） | 678 | 6 | 684 | 0 | 0 | 744 ledger；未动真实仓库 |
| 副本 baseline（297 bindings，未 waive） | **381** | 6 | **387** | 0 | 0 | error 191 + export 165 + flag 16 + env 9；较 sim14 −9 |
| ① 248 条 waive 后 | **133** | 6 | **139** | **248** | 0 | 39 组 exit 0；跳过 0；被拒 0；ADRs 009–047 |
| ② 6 family attest 后（最终） | **133** | **0** | **133** | **248** | **6** | ADRs 048–053；exit 1；仍非 lift-ready |

- 最终 `--check --json`：**uncovered 133（error-path 125 + export 7 + env 1）**、families []、waived 248、attested 6、wildcards 0、fallbacks 0、notes []；exit 1，文本 `Standing …: 133 block app lift`。
- 账目：**744 = matched 66 + bound 297 + waived 248 + uncovered 133**；较 sim14（142）**−9**（C10 9 条关闭）；env waiver → **132**；worker 边界剔除 → **134**；allocation 严格剔除 → **135**；import2 绑定 → **131**。
- 残余 **133 = A0 + B116 + C17**：B116 = B1 18、B2 11、B3 9、B4 8、B5 6、B6 12、B7 13、B8 10、B9 13、B10 16；C17 = C1 6、C2 2、C3 2、C5 1、C9 6（C4/C6/C7/C8/C10 已关闭；`Too many redirects`/`Invalid material location`/`Material worker failed` 在 B10）。error 125 分模块：episode 46、agent 14、store 13、data 12、paper 10、paper_data 7、episode_runtime 6、strategy 6、planning 4、materials 3（C10 9 关闭后由 12 减至 3）、memory 2、backtest 1、cli 1；export 7 = agent 3（compress_memory/definition/text_schema）+ memory 2（apply_summary/fallback_summary）+ episode 1（set_episode_opportunity）+ store 1（Store.get_snapshot）；env 1=`QAGENT_KNOWLEDGE_DIR`。
- **C10 0**：9 条 C10 由 9 个新 material case 关闭（映射见 §26）；`ask-material-remote-text-ok`/`html-ok` exit0 成功路径无 C10 error 行。
- **verify 差集**：390 → 381，closed=9 C10；new-only=0；无 validation error、exit 1。297 bindings 中前 288 条逐条一致。
- **337/348 复核**：337-case 时 288/390/396/142 不变（§25）；348-case + 9 C10 → 297/381/387/133。
- **Replay**：`final-replay-348a/b.log`（重构前）均 Python 348/348、Rust 348/348、fallback 0.0%（0/348）；最终树 `348c` 由 case-recorder 重跑（报告恢复 348/348）。
- **实现备注**：材料 fixture 辅助最初在 `scripts/record_original.py` 曾产生 30 条 recorder-harness 扫描项，已移至 `rust/app/tests/material_fixture_recorder.py`（tests 不扫描），账本恢复 744；以上均为唯一 744 账本口径。
