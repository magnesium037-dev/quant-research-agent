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

- `qagent.exe` 17,563,648 字节，sha256 `e5ac7b19eb08c366624810f1a0a2eef11a5f06b9ef04397aeed87925bac14e94`；
- `OPPORTUNITY_FRAMEWORK.md` 60,442 字节（`6949f272…`）；`expert_protocol.json` 3,840 字节（`4d303b45…`）；
  `historical_cases.json` 259,864 字节（`ad68d7a7…`）；`episode_pilot_sources.json` 21,711 字节（`107b6a03…`）；
  完整哈希见 `dist/rust/qagent/MANIFEST.txt`（exe + 4 资产），包共 7 个文件、约 17.9 MB。
- `VERIFY.txt`：**ALL PASS**。验证把整包复制到仓库外临时安装目录（`%TEMP%\qagent-pkg-verify-*/install/qagent`），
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
- 安装态实测命令：`--help`、`doctor`（离线）、`ask`（fixture）、`episode run`（fixture）；其余命令
  `chat/paper/backtest/allocation/plan/review/memory/runs/episode create|status|export|assess`
  在仓库内测试覆盖，但未在本安装包中逐项复跑；`doctor --online` 与真实模型/行情网络未测试。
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
- 产物（本机）：`dist/rust/qagent/`（7 文件，约 17.9 MB，`MANIFEST.txt` + `VERIFY.txt`）。
- 本次执行：`pwsh -NoProfile -File scripts\package-rust.ps1` → release 构建成功、`RESULT: ALL PASS`、
  `PACKAGE OK`（exit 0）。
