# 纯 Rust `qagent` CLI 安装态打包（`scripts/package-rust.ps1`）

本文件说明如何把 `rust/app` 的纯 Rust CLI 构建成可独立运行的安装目录，并验证它在
**没有源码树 cwd、没有 `QAGENT_*`/`LLM_*` 环境变量**时只从包内 `resources/` 加载运行时资产。
Python 版/npm 包不在本打包范围内。

## 构建

前置：Windows x64、可用 Rust release 工具链与离线依赖缓存（脚本固定 `--offline`），仓库根目录
含 `docs/OPPORTUNITY_FRAMEWORK.md` 与 `src/qagent/knowledge/*` 资产。

```powershell
# 默认：release 构建 + 暂存 + 从包外副本做安装态验证
pwsh -NoProfile -File scripts\package-rust.ps1

# 复用已有 rust/app/target/release/qagent.exe，仅暂存并验证
pwsh -NoProfile -File scripts\package-rust.ps1 -SkipBuild

# 只暂存/清单，不运行 exe 验证
pwsh -NoProfile -File scripts\package-rust.ps1 -SkipBuild -NoVerify

# 自定义 cargo / 输出目录
pwsh -NoProfile -File scripts\package-rust.ps1 -CargoExe "F:\环境\rust\cargo\bin\cargo.exe" -OutputDir dist\rust\qagent
```

脚本实际执行：

- `cargo build --release --manifest-path rust\app\Cargo.toml --offline --bin qagent`（`CARGO_NET_OFFLINE=true`）；
- 清空并重建输出目录（默认 `dist/rust/qagent/`；`dist/.gitignore` 为 `*`，产物不入库）；
- 复制 release exe 与下列资产，写 `MANIFEST.txt`（sha256 / 字节数 / 相对路径）；
- 把包复制到仓库外的临时目录，在工作目录也位于仓库外的条件下逐项运行验证，写 `VERIFY.txt`。

`cargo` 解析顺序：`-CargoExe` → `%CARGO_HOME%\bin\cargo.exe` → `F:\环境\rust\cargo\bin\cargo.exe`
→ `%USERPROFILE%\.cargo\bin\cargo.exe` → PATH 上的 `cargo.exe`。PATH 中的 `cargo.cmd` shim
（例如本机 npm 的 `C:\npm-global\cargo.cmd` 会转发到 `rust-anything`）会被忽略；如遇异常 shim，
显式传 `-CargoExe`。

## 产物布局与资产清单

```text
dist/rust/qagent/
  qagent.exe                                              # rust/app release 二进制
  resources/qagent/OPPORTUNITY_FRAMEWORK.md               # 方法库（core + 8 章）
  resources/qagent/knowledge/expert_protocol.json         # 版本化研究协议
  resources/qagent/knowledge/historical_cases.json        # 版本化历史案例
  resources/qagent/knowledge/episode_pilot_sources.json   # episode 冻结证据档案
  MANIFEST.txt                                            # sha256 / bytes / path
  VERIFY.txt                                              # 安装态验证记录
```

| 包内相对路径 | 仓库源文件 | 消费者 / 查找方式 |
| --- | --- | --- |
| `resources/qagent/OPPORTUNITY_FRAMEWORK.md` | `docs/OPPORTUNITY_FRAMEWORK.md` | `qagent-agent::ExpertPaths::repo_default()`：exe 目录/cwd 上溯 5 层内先找 `<dir>/resources/qagent/`，再找 `<dir>/docs/`+`<dir>/src/qagent/knowledge/`；缺失为 `FileNotFoundError`，release 不再回退编译期路径 |
| `resources/qagent/knowledge/expert_protocol.json` | `src/qagent/knowledge/expert_protocol.json` | `ExpertPaths`（`get_trading_framework`）与 `qagent-episode::load_default_protocol()`（`episode run` make_context） |
| `resources/qagent/knowledge/historical_cases.json` | `src/qagent/knowledge/historical_cases.json` | `ExpertPaths`（`get_historical_cases`） |
| `resources/qagent/knowledge/episode_pilot_sources.json` | `src/qagent/knowledge/episode_pilot_sources.json` | `qagent-episode::load_default_sources()`（`SourcesInput::DefaultArchive` 默认区间证据；与协议共用 `resource_path` 查找） |

`qagent-episode::resource_path`（release）只在 exe 目录及其父目录的 `resources/qagent/knowledge/`、
`resources/knowledge/`、`knowledge/` 查找；debug 构建才附带源码树/cwd 回退。`ExpertPaths` 的
`QAGENT_FRAMEWORK_PATH`/`QAGENT_KNOWLEDGE_DIR` 环境覆盖仍然优先（验证时已清空）。

## 本次实测产物（2026-12-23）

在 `dist/rust/qagent/` 实跑 `pwsh -NoProfile -File scripts\package-rust.ps1`（release 构建 + 暂存 +
安装态验证）结果：

- `qagent.exe` 17,717,760 字节，sha256 `ac9c076ceb6603000cdee29be7eda790ffecb8a1acbcb9e69e310ac97fbea594`；
- `OPPORTUNITY_FRAMEWORK.md` 60,442 字节（`6949f272…`）；`expert_protocol.json` 3,840 字节（`4d303b45…`）；
  `historical_cases.json` 259,864 字节（`ad68d7a7…`）；`episode_pilot_sources.json` 21,711 字节（`107b6a03…`）；
  完整哈希见 `dist/rust/qagent/MANIFEST.txt`（exe + 4 资产）；包共 7 个文件、**18,069,520 字节**
  （含 `MANIFEST.txt` 668、`VERIFY.txt` 5235）。
- `VERIFY.txt`：**ALL PASS（45 个 PASS 项，0 FAIL）**。验证把整包复制到仓库外临时安装目录（`%TEMP%\qagent-pkg-verify-*/install/qagent`），
  cwd 为另一个临时空目录，清空 `QAGENT_HOME/QAGENT_CONFIG/QAGENT_APP_FIXTURE/QAGENT_FRAMEWORK_PATH/
  QAGENT_KNOWLEDGE_DIR/LLM_*/代理/SSL_CERT_*`，并设置 `RUST_ANYTHING_FALLBACK_LOG` 检查是否触发
  Python 回退（每个命令后日志均为 0 字节）。

| 安装态检查 | 结果 |
| --- | --- |
| `qagent.exe --help` | exit 0；stdout 含 `usage: qagent`；stderr 空；无 fallback |
| `doctor`（离线，env 配齐 `LLM_BASE_URL/LLM_MODEL/LLM_API_KEY`） | exit 0；`configuration_present` 三项 true、`configuration_source=environment`、`model=deepseek-flash`；API key 未出现在输出；stderr 空；无网络、无 `--online` 探针 |
| `ask "你可以做什么"` + `QAGENT_APP_FIXTURE=rust/app/tests/fixtures/agent-commands/ask-plain-reply.json` | exit 0；stdout 含离线回复与 `运行: run-ask-plain \| completed`；`<QAGENT_HOME>/reports/run-ask-plain.md` 生成；stderr 空；无 fallback（框架等内容由包内资源提供） |
| `episode run e2000000000000000000000000000002 --steps 1` + `rust/app-cases/episode-run-fixture.in`（`episode-seed.json` 预置到临时 `QAGENT_HOME/episodes/`） | exit 0；stdout JSON `status=completed`、`generated_steps=1`、`episode_status=active`、`errors=[]`；stderr 空；无 fallback；协议由包内 `resources/qagent/knowledge/expert_protocol.json` 加载 |
| 负例：复制包并删除 `resources/qagent/knowledge/expert_protocol.json` 后重跑同一 `episode run` | exit 1（非 0），错误文本含 `expert_protocol`，无成功输出；无源码树回退；无 Python fallback |
| `resources/qagent/knowledge/episode_pilot_sources.json` | 存在、合法 JSON、1 条档案；与协议共用 `resource_path` 查找 |

### 扩展：`rust/app-cases` 夹具重放（17 条原生命令场景：10 条 + R3-1 新增 4 条 + R3-1 续 3 条，2026-12-23）

脚本把下列 app-cases 的 `.in` 目录复制到仓库外临时 cwd，按对应 `.toml` 的 args/env 语义重放，
`QAGENT_APP_FIXTURE=app-fixture.json`（**release exe 中可用**）、`QAGENT_HOME` 指向每 case 独立的临时目录，
`QAGENT_CONFIG` 指向不存在的路径；带 seed 的 case 额外把 `.in` 内 seed 复制到 `QAGENT_HOME` 对应位置。
每个 case 断言 exit 0、stderr 空、fallback 日志 0 字节，并对输出做语义检查（不逐字节比 `.stdout`，
因为导出路径等随临时 cwd 变化）：

| app-cases case | 命令 | 安装态结果 / 语义断言 |
| --- | --- | --- |
| `alloc-rebalance-fixture` | `allocation` | exit 0；`## 建议：按策略调仓`、`allocation_ready`、信号/执行日 `2026-09-21` |
| `plan-rebalance-fixture` | `plan --cash 10000 --position 513100:5000:5000 --position 510300:200:200` | exit 0；`## 建议：按策略调仓`、`plan_ready`、`按清单先卖后买` |
| `backtest-default-fixture` | `backtest --symbols 510300 513100 512480 --start 2026-07-01 --end 2026-09-30` | exit 0；`# 组合实验`、`holdout_end=2026-09-30`、`holdout_start=2026-09-03` |
| `paper-create-default-fixture` | `paper create --start 2026-04-20 --end 2026-04-24` | exit 0；JSON `status=active`、`session_id=0d…0004`、state 文件写入 `QAGENT_HOME/paper/` |
| `paper-run-fixture` | `paper run 0a…0001 --steps 1`（seed `paper-seed.json` → `QAGENT_HOME/paper/0a…0001.json`） | exit 0；JSON `status=completed`、`generated_steps=1`、`runs[0].run_id=run-paper-run-1` |
| `paper-list-seeded` | `paper list`（`.in/rust/qa-seed/paper/*` 3 个 state，`QAGENT_HOME=…/rust/qa-seed`） | exit 0；JSON 数组 3 条，含 `0a…0001`/`0b…0002`/`0c…0003` |
| `episode-create-fixture` | `episode create --start 2026-04-13 --end 2026-04-17 --source akshare --event 合成事件线索 --hypothesis 合成待验证假设` | exit 0；JSON `episode_id=e100…0001`、`status=active`、`as_of=2026-04-10`、state 写入 `QAGENT_HOME/episodes/` |
| `episode-status-active` | `episode status a100…0001`（`.in/rust/qa-seed` seed） | exit 0；JSON `episode_id=a100…0001`、`status=active`、`as_of=2025-03-07` |
| `episode-export-active` | `episode export a100…0001`（seed 同上） | exit 0；JSON 导出路径中 ≥2 个文件实际存在（trajectory/report） |
| `episode-assess-active` | `episode assess a100…0001`（seed 同上） | exit 0；JSON `episode_id=a100…0001`、`sample_kind=incomplete_episode`、`structurally_complete=false` |
| `ask-file-fixture` | `ask 看看材料 --file evidence.md`（`.in/evidence.md` 随 cwd 复制；fixture 作答） | exit 0；stdout 含 `已读取授权材料（合成）。` 与 `运行: run-chat-file \| completed`；`QAGENT_HOME/reports/run-chat-file.md` 已生成；stderr 空；无 fallback |
| `ask-file-read-material` | `ask 看看材料 --file evidence.md`（fixture 的 `read_material` 参数含 `{WORKDIR}/evidence.md`，release 中由 fixture 层替换为进程 cwd；`.in/evidence.md` 在 cwd） | exit 0；stdout 含 `[调用工具] read_material`、`已通过 read_material 读取授权文件 [S1]：合成授权材料，仅用于离线验证。`、`运行: run-ask-read-material \| completed`；`QAGENT_HOME/reports/run-ask-read-material.md` 生成；stderr 空；无 fallback |
| `ask-file-unauthorized` | `ask 看看材料 --file evidence.md`（fixture 调用 `{WORKDIR}/secret.md`，该文件存在但未列入 `--file`） | **exit 1**；stderr 空；stdout 含 `未授权文件不在 --file 列表中，本次未读取该材料。`、`read_material: Local file was not explicitly authorized with --file`、`运行: run-ask-unauthorized \| partial`；报告生成；无 fallback |
| `ask-file-unsupported-type` | `ask 看看材料 --file data.csv`（fixture 调用 `{WORKDIR}/data.csv`） | **exit 1**；stderr 空；stdout 含 `该文件类型不受支持，本次未读取。`、`read_material: Only authorized TXT, Markdown and PDF files are supported`、`运行: run-ask-unsupported \| partial`；报告生成；无 fallback |
| `episode-create-default-sources` | `episode create --start 2026-04-13 --end 2026-04-17 --source akshare --symbols 510300 --event 合成事件线索 --hypothesis 合成待验证假设`（`.in` **无** `episode_sources`，走 `SourcesInput::DefaultArchive`） | exit 0；JSON `episode_id=e100…0001`、`status=active`、`as_of=2026-04-10`、**`snapshot_id=d76867cfc59b9df34cd5c45bf21d3e8a71b2bec7bf122fdfec48a8e7d7d9d002`**；state 写入 `QAGENT_HOME/episodes/`；证明包内 `resources/qagent/knowledge/episode_pilot_sources.json` 被真实 `load_default_sources()` 读取（REVIEW-5 R3-1） |
| `episode-run-forged-reference` | `episode run e200…0002 --steps 1`（`.in/episode-seed.json` → `QAGENT_HOME/episodes/`；fixture 含伪造引用模型响应） | **exit 1**（与 `.toml` 一致）；stderr 空；stdout JSON `status=partial`、`generated_steps=1`、`episode_status=active`、`runs[0].status=partial`/`phase=decision`、`errors` 含 `决策已执行并保存，但运行含缺口；已推进日不会重做。`；无 fallback |
| `episode-run-early-outcome` | `episode run e200…0002 --steps 1`（同 seed；fixture 在 decision 阶段提前调用 `episode_outcome`） | **exit 1**；stderr 空；stdout JSON `status=partial`、`generated_steps=1`、`episode_status=active`、`runs[0].status=partial`/`phase=decision`、同样缺口错误；无 fallback |

未纳入本次安装态重放的 app-cases（原因）：`review-success-fixture`、`memory-list/state-seeded-fixture`、
`runs-list/show-seeded-fixture` 的 `.in` 只有 `app-fixture.json`，没有它们输出所依赖的已归档 run / 记忆 / 运行
数据库，app-cases 回放框架另行预置了 `QAGENT_HOME`，无法仅从入库 `.in` 重建（不是 fallback 问题；这些命令
由仓库内 `cargo test -p qagent` 的 fixture 测试覆盖，未在本包逐项验证）；`paper status/step/export`、
`episode-run-*` 其他模型/流式变体、`chat`、argparse 错误形态等同样未逐条重放。`QAGENT_APP_FIXTURE` 在
release 包中确实可用（上述 17 个中 13 个走 `QAGENT_APP_FIXTURE`，另 4 个用 `.in/rust/qa-seed` 目录；
加既有 `ask`/`episode run`，全部成功且无 fallback）。`{WORKDIR}` 由 app 的 fixture 加载层替换为
**被测进程的当前目录**（工具参数 JSON 内做转义）；因此 `.in` 复制到临时 cwd 后，`{WORKDIR}/evidence.md`
等即指向该目录内的输入文件。注意 release exe 必须包含该 fixture 支持：本轮发现 05:14 之前的旧
release 二进制（提交 `076f21b` 之前构建）没有 `{WORKDIR}` 替换，导致 `ask-file-read-material` 出现
`Local file was not explicitly authorized with --file`；用完整 `pwsh -File scripts\package-rust.ps1`
重建 `rust/app` 后 3 条全部 PASS（`-SkipBuild` 仅在确认 release 已是最新源码时使用）。

另：`qagent-agent` 的 `tests/package_layout_test.rs`（2 例）用同样方式把 `agent-driver.exe` 复制到
临时安装目录，验证 `resources/qagent/OPPORTUNITY_FRAMEWORK.md` + `resources/qagent/knowledge/
{expert_protocol.json,historical_cases.json}` 的 marker 加载与缺资源 `FileNotFoundError`（无源码树回退）：

```powershell
cargo test --manifest-path rust\qagent-agent\Cargo.toml --offline --test package_layout_test
```

## 回归验证命令（打包改动不影响的行为基线）

```powershell
# qagent-agent 差分（185 例字节一致；需先构建 agent-driver）
cargo build --manifest-path rust\qagent-agent\Cargo.toml --offline --bin agent-driver
$env:PYTHONPATH = "src"
.venv\Scripts\python.exe rust\qagent-agent\tests\differential.py

# qagent-agent 测试（37 lib + golden 185 例 + 3 integration + 5 llm_wiring + 2 package_layout = 48）
cargo test --manifest-path rust\qagent-agent\Cargo.toml --offline

# app 全量测试（in-repo；需另行运行，不属于本打包脚本）
cargo test --manifest-path rust\app\Cargo.toml --offline
```

## 限制与未验证项

- 脚本仅面向 Windows x64 PowerShell；不做交叉编译、zip/msi 安装器、代码签名、自动更新；输出目录
  默认在 `dist/`（git 忽略）。发布时把整个 `dist/rust/qagent/` 目录一起分发，不能只拷 `qagent.exe`。
- 安装态实测命令（共 22 条命令形态/场景）：`--help`、`doctor`（离线）、`ask`（fixture）、`ask --file`（正向/未授权/不支持类型 3 条 + 旧 `ask-file-fixture`）、`episode run`（fixture）、
  `allocation`、`plan`、`backtest`、`paper create`、`paper run`、`paper list`、`episode create`、
  `episode create`（默认 `episode_pilot_sources.json` 归档，snapshot `d76867cf…`）、
  `episode status`、`episode export`、`episode assess`、`episode run` 的 forged-reference / early-outcome 失败场景（exit 1、partial），
  以及删除协议资产的 `episode run` 负例。
  未在安装包中逐项复跑：`review`、`memory`（list/state/approve/edit/delete/export/pending）、`runs`（list/show）、
  `paper status/step/export`、`chat`、部分 argparse/错误形态、`episode run` 的其它模型/流式变体；
  其中 review/memory/runs 的 app-cases `.in` 不含 seed 数据库，无法从入库夹具独立重放（见上节）；
  `doctor --online` 与真实模型/行情网络未测试。
- 安装包不包含 Python 源码/模块：未移植的 CLI 形态在开发树里可能回退到 Python，在本包内不可用
  （本次验证的命令均走原生 Rust，fallback 日志 0 字节）。
- `episode_pilot_sources.json` 在本次验证中只确认了包内存在、JSON 合法，且与协议共用已被负例证明
  的 `resource_path` 查找；`episode create` 的 `DefaultArchive` 端到端读取未在离线 fixture 中单独跑通
  （fixture 通常注入 `episode_sources`；去掉注入后的临时 `episode create` 在历史校验阶段失败，
  与来源档案读取不是同一路径）。
- `ask` 的 `QAGENT_APP_FIXTURE` 指向仓库内的测试 fixture 文件（这是输入数据，不是运行时资产）；
  cwd 与运行时资产查找均在仓库外的临时目录完成。
- `QAGENT_HOME` 数据库/paper/episode 状态/报告/记忆导出都在运行时生成，不随包分发；用户配置
  （`QAGENT_CONFIG`/`LLM_*`/代理/TLS 变量）由部署环境提供，包内不含任何密钥或凭据。
- 资产为原样复制（sha256 记录在 `MANIFEST.txt`），不做压缩/签名；知识文件更新后需重新运行打包脚本。
- `agent-driver` 只是 qagent-agent 的差分驱动，不随 CLI 包分发；其安装态布局由 `package_layout_test`
  单独验证。

## 复现记录

- 脚本：`scripts/package-rust.ps1`（构建 + 暂存 + 验证；`-SkipBuild` 可快速重验）。
- 产物（本机）：`dist/rust/qagent/`（7 文件，**18,232,848 字节**；`MANIFEST.txt` + `VERIFY.txt` 47 行 / 45 PASS / 0 FAIL）。
- 最近重建（2026-12-24 01:10，HEAD `f10d9da` + 未提交第 18 批 C10 材料接缝）：`qagent.exe` 17,881,088 字节（sha256 `c70885fb9d54da1b08ffdd2976189f7674b09ac59ab881c8a7b92553a26e7d99`）；`VERIFY.txt` 47 行 45 PASS / 0 FAIL；4 个资产哈希不变（`6949f272…`、`4d303b45…`、`ad68d7a7…`、`107b6a03…`）。**注意**：该包仍是“未应用手工 cutover”的构建（`main.rs` 的 Python 回退路径仍在；包内不含 Python，未认领形态在包内不可用）；正式纯 Rust 包应在应用 `rust/LIFT-CUTOVER.patch` 后重跑本脚本。已在临时副本验证 cutover 后打包：7 文件 18,059,280 字节、`qagent.exe` 17,707,520 字节（sha256 `467a68804c8f8669f6a4d7bcc333db16df9e222cb83f3c9bc6902b040554dbb2` 前缀 `467a6880…`）、`VERIFY` 47 行 45 PASS/0 FAIL、`RESULT: ALL PASS`（`LIFT-READINESS.md` §5.4；cutover 副本为 302/337 时点，应用前需按最终树重打包复验）。
- 历史重建（2026-12-23 22:55，源码 `f10d9da`）：`qagent.exe` 17,800,704 字节（sha256 `c68d63f4…`）；45 PASS。（2026-12-23 20:43，源码 `b677e48`）：`qagent.exe` 17,794,048 字节（sha256 `c3b11c91…`）；45 PASS。（2026-12-23 09:46，源码 `0466b2b`）：`qagent.exe` 17,737,216 字节（sha256 `b7d789eb…`）；45 PASS；含 `ask` 工具 `planning_now` fixture 时钟修复。
- 本次执行：`pwsh -NoProfile -File scripts\package-rust.ps1` → release 构建成功、`RESULT: ALL PASS`、`PACKAGE OK`（exit 0）。
