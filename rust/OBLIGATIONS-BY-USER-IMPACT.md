# 剩余 obligations：按“对用户的影响”重分类（2026-12-24 00:30 更新：第 18 批 C10 关闭；133=0+116+17）

依据：`OBLIGATIONS-RESIDUAL-DRAFT.md`（2026-12-23 13:30 版 144 条）。本文件只做分类与记录，不改 bindings、不 waive、不 attest；触发激活/豁免/声明仍需要你另行批准。

**最新状态（2026-12-24 00:30；第 18 批 C10 关闭）**：

- 真实仓库 348 cases（+11 material cases）；`obligations-bindings.proposed.toml` 现 **297 条**（288 原样 + 9 条 C10 绑定）；**C10 9 条全部关闭、C10=0**；evidence `cli_cases=348`、entries=744；真实 `--check` = 678 uncovered / 684 block（未激活）。
- **唯一 744 账本**：verify **297 → 381 uncovered / 387 block**（390−9，差集恰 9 C10、new-only 0）；sim **133/0/133**（error 125 + export 7 + env 1；waived 248、attested 6；账目 **744 = 66 + 297 + 248 + 133**）；残余 **133 = 0 + 116 + 17**（B116 + C17：C1 6、C2 2、C3 2、C5 1、C9 6；C4/C6/C7/C8/C10 已关闭）。
- 边界：env waiver→**132**；worker 剔除→**134**；allocation 严格剔除→**135**；import2 绑定→**131**。
- 337-case 复核（§25）：288/390/396/142 不变；348a/b 全量 Python/Rust 348/348、fallback 0；最终树 348c 由 case-recorder 重跑（报告恢复 348/348）。
- 实现备注：材料 fixture 辅助最初在 `scripts/record_original.py` 曾产生 30 条 recorder-harness 扫描项，已移至 `rust/app/tests/material_fixture_recorder.py`（tests 不扫描），账本恢复 744；**以 744/133 口径为准**，无需 waive 任何 recorder 项。

| 新分类（第 18 批后） | 条数 | 建议 |
|---|---:|---|
| 1. 真正影响用户功能、必须修复 | **0** | 不需要修 |
| 2. 不影响功能、可以安全豁免 | **133**（B116 + C17） | 整批豁免 |
| 3. 证据不足、需要你决定 | **0** | 无（A1/C8 已关） |

旧 142 表与本节以下内容为历史记录；C10 9 条已由 11 个 material case（9 error + 2 exit0 成功）关闭。
**最新状态（16:30）**：原“证据不足、需要你决定”的 2 条已按你的要求打补丁（Rust 源码修复）并补录 app 用例关闭，未走 waive：

- A1 `run_research: 实验预算耗尽` → 新用例 `ask-experiment-budget`（单条模型回复里 13 个 `run_backtest` 调用；前 12 个参数校验失败，第 13 个触发预算报错 `run_backtest: 实验预算耗尽`；Python/Rust stdout 逐字节一致）。
- C8 `paper.create_session: Invalid paper session parameters` → Rust 补丁：fixture `calendar` 允许非字符串值直通（`rust/app/src/units/fixture.rs`）；`get_calendar_index` 对 pandas 不能转换的值抛 `TypeError`（`rust/qagent-data/src/client.rs`：`<class 'dict'|'list'|'bool'> is not convertible to datetime, at position N`；全 bool 列 `dtype bool cannot be converted to datetime64[ns]`）；`paper.create_session` 既有映射把 `TypeError` 包装为 `Invalid paper session parameters`；新用例 `paper-create-invalid-calendar-params`（fixture `calendar:[{"x":1}]`，Python/Rust 均 exit1 stderr `错误: Invalid paper session parameters`）。qagent-data 新增测试 `test_calendar_non_convertible_values_raise_pandas_type_errors`；app 58 unit + 11 integration、data 全绿。

（历史：第 15 批后）因此当时 **残余 142 条 = 原类别 2（不影响功能、可安全豁免）**：B116 + C26（C1 6、C2 2、C3 2、C5 1、C9 6、C10 9）；类别 1 = 0，类别 3 = 0。第 18 批关闭 C10 9 后现为 **133 = 0 + 116 + 17**（见顶部最新状态）。

## 结论一览（历史：13:30 首版；A1/C8 16:30 关闭；C10 00:30 关闭 → 现 133）

| 新分类 | 条数 | 建议 |
|---|---:|---|
| 1. 真正影响用户功能、必须修复 | **0** | 不需要修 |
| 2. 不影响功能、可以安全豁免 | **142** | 整批豁免 |
| 3. 证据不足、需要你决定 | **0**（原 2 条已打补丁+补录用例关闭） | 无 |

与旧 A/B/C 的对应（144 时）：A1（1 条）→ 类别 3（已关）；B1–B10（116 条）→ 类别 2；C1（6）、C2（2）、C3（2）、C5（1）、C9（6）、C10（9）→ 类别 2；C8（1 条）→ 类别 3（已关）。合计 144 → 关闭 2 → 142。

## 类别 1：真正影响用户功能、必须修复的（0 条）

逐条核对后，144 条里没有“用户正常使用会功能缺失或算错”的项。它们的共同点是：都是 Python 源码里的某条报错分支或某个导出函数没有被录成用户场景；其中用户真正会碰到的几组，Rust 都已实现，并且有模块级对比测试覆盖（见类别 2）。所以没有“必须修”的功能缺口。

## 类别 2：不影响功能、可以安全豁免的（历史 142 条 → 第 18 批后 133 条）

| 来源 | 条数 | 对用户意味着什么 | 建议 |
|---|---:|---|---|
| B1–B10（决策/episode/paper/store/planning/strategy/data 的内部校验、防御分支、无调用者；其中 7 条是远程会话/飞书配对，按之前决定不移植） | 116 | 正常操作走不到：要么被工具参数校验、命令行解析提前拦下，要么是状态文件损坏、并发改写、死代码等防御分支；Rust 已有对应实现，缺的只是“录成用户场景”这一步 | 豁免 |
| C1 长对话摘要压缩 | 6 | 长会话超出上下文时自动做摘要压缩；失败时会退回原文摘录并给出警告。相关场景（摘要失败回退、截断/缺 finish、取消）在 agent 模块的 185 个固定对比场景里已有覆盖（含 `摘要压缩失败（ValueError）`），只差 app 层录制 | 豁免 |
| C10 读网页/外部材料出错 | 9 | 读取 URL 时的 HTTP 错误、gzip 压缩、重定向、10MB 上限、无可读 HTML、不支持的文件类型、PDF 文本过大。materials 模块的 Python↔Rust 对比测试 140/140 通过（其中 HTTP 49 项、解析 73 项，覆盖重定向链、状态码、压缩、大小上限、HTML/PDF 错误）；app 层本地材料错误另有 8 个场景 | 历史：第 18 批已由 9 个 material case + 绑定关闭（C10→0） |
| C9 paper 腾讯行情内层报错 | 6 | 用户只会看到外层统一提示 `…: paper history unavailable, incomplete, or invalid; no session created`（已有 app 场景覆盖）；这 6 条内层文案被 Python 自己包装掉，用户看不到；data 模块测试覆盖解析报错类型 | 豁免 |
| C2 导入时执行的函数 | 2 | 模块加载时构造工具定义，任何命令都会执行；与用户功能无关 | 豁免 |
| C3 无调用者的导出函数 | 2 | `Store.get_snapshot`、`episode.set_episode_opportunity` 在源码里没有调用方 | 豁免 |
| C5 录制脚本环境变量 | 1 | `QAGENT_KNOWLEDGE_DIR` 只有录制脚本读取，程序运行时不读 | 豁免 |

小计（历史 142）：116 + 6 + 9 + 6 + 2 + 2 + 1 = 142；**第 18 批后（C10 9 移出）：116 + 6 + 6 + 2 + 2 + 1 + 0 = 133**。

## 类别 3：证据不足、需要你决定的（首版 2 条；16:30 已全部关闭）

| 项 | 条数 | 对用户意味着什么 | 建议 |
|---|---:|---|---|
| `run_research: 实验预算耗尽`（A1） | 1 | 只有“同一条模型回复里一次要求 13 次以上回测”才会出现；正常每轮 1 次回测的上限停止（`工具或实验预算达到上限`）已有对比场景。Rust 写了同一句报错，但没有录过这个极端分支 | **已关闭**：`ask-experiment-budget` 用例（fixture 仅约 3KB、effects 约 21KB；A1 实际成本低，非高成本） |
| `paper.create_session: Invalid paper session parameters`（C8） | 1 | 只有行情日历数据本身畸形（如日历里混入对象而不是日期串）时 Python 才会报这句；Rust 数据层此前会更早报别的错 | **已关闭**：fixture 直通 + data 层 pandas TypeError 兼容补丁 + `paper-create-invalid-calendar-params` 用例 |

小计 **2（已关闭 → 0）**。

## 16:30 独立复核更正与补充（verify-impact）

- C10 的 9 条在模块级均有 Python↔Rust 对比覆盖（重跑 140/140）：compressed→`content_encoding_gzip_rejected`；10MB→`size_content_length_over`/`size_streamed_over`/`size_chunked_over` + parse `limit_bytes_*`；redirect→`redirect_missing_location`/`redirect_chain_4_too_many`/`redirect_loop_too_many`；HTTP→`status_404/204/201/500`；parse→`limit_text_pdf_page_over`、`html_no_paragraphs`/`html_empty_document`/`html_script_style_only`、`unsupported_*` 等。“无远端 seam”只在 app 层成立（`/bad-cl` 未列入 read_cases、TLS/真实代理不在其中）。
- C1 精确化：`摘要输出未完整结束或请求了工具` 由 `compress_finish_null/length/tool_calls` 覆盖；`compress_progress_raise_tokens` 是 tokens 进度回调抛错路径；`compression_invalid_fallback` 是 JSON 解析失败；`摘要为空` 可达但无场景（临时探针 Python/Rust 一致，警告 `摘要压缩失败（ValueError）…`、extractive）；`apply_summary: 摘要须为1–4000字符` 在 run_research 路径不可达（validate 先拦，仅直接 API；Rust 有同文案单测）；3 个 export 已被 10 个压缩场景执行。
- C9：`Invalid Tencent hfq daily row` 无测试覆盖；`Invalid Tencent hfq OHLCV or date range` 仅断言 class；`Tencent history response exceeds the size limit` 被立即折叠，两边均不可观测（超限行为由 `unavailable or invalid` 覆盖）；其余已覆盖。
- 未认领回退形态更新：`paper` 的 `--` 形态实测至少 9 种（`status ID --`、`export ID --`、`export ID --limit N --`、`export --limit N ID --`、`step ID --action A --summary S --`、`run ID --`、`run --steps N -- ID`、`step --action A --summary S -- ID`、`run -- ID`；`status -- ID` 已认领）；argparse Unmodeled 实为 int 选项 >i64、非 Nd 数值字符（`²`）、需非平凡 Python repr 的错误值（引号/反斜杠/控制字符/非 ASCII）、非 UTF-8 argv；短选项簇/全部 Nd/34 屏 help 已认领（旧 HANDOFF 清单过时）。
- 新 known-diff：`COLUMNS`/TTY 宽度 ≠80 时 help 不重排（Python 会重排；非回退，用户可触发）。
- `app lift` 前置事实：obligations 是第一道硬门；app `units: []`、`.app-record` 空/未跟踪；4 个 bridge crate 均不在 app 依赖图（expert gate failed[size,runtime]、planning failed[size,literals]、strategy passed、trajectory passed），需决定归档/删除或补通过；lift 后未录形态不再有 Python 兜底。

## 证据说明（本次核对做了什么）

- 重新跑了 materials 的 Python↔Rust 对比：**140/140 通过**（解析 73、本地 17、HTTP 49、Python 1）。
- 查了 agent 的固定对比场景（185 个）：包含 `experiment_budget`、`compression_invalid_fallback`、`compression_model_ok`、`compress_finish_length/absent/null/tool_calls` 等；`摘要压缩失败（ValueError）` 出现 4 次；正常实验预算停止出现 2 次。
- 查了 data 模块测试：腾讯行情“不可用/无效”、无替代价格口径、超时/属性错误、超大小上限折叠等都有断言。
- app 268 个用户场景：Python/Rust 全部 268/268 一致，回退到 Python 0 次。

## 对“现在是否可替代 Python / 还有哪些问题 / 最短收尾 / 不建议批准什么”的简答

- **可替代程度**：日常使用可以。Rust 已是默认路径，268 个场景全一致、0 回退；InfoHub 后端与 MCP 已切 Rust；etflab 有 Rust 库/CLI。但“纯 Rust 正式版”（删掉 Python 兜底、`app lift`）还没做，见下。
- **可能让用户出错的地方**：
  1. 极端命令行写法仍回退 Python：`paper` 的 6 种 `--` 写法（如尾部 `--`、`paper step/run --`）、超过 64 位的整数、`-h` 以外的短选项组合、个别怪异输入的错误提示格式。机器上没装 Python 时这些写法会直接失败。
  2. `chat` 交互界面改为逐行简化模式（原 Textual 界面不移植）；飞书渠道不移植（按之前确认）。
  3. 真实网络/真实模型未在线实测（全部是离线夹具和本地假服务）；代理边界（`https://` 代理 + 特殊路径、仅支持 HTTP/2 的站点、SOCKS、`NO_PROXY=[::1]`、极深嵌套响应、多成员 gzip）可能与 Python 不同，普通直连不受影响。
  4. 数据层少数冷门格式（非标准日期串、数字平局输出、孤立代理字符文本）有细微差异；常见行情/财报数据不涉及。
  5. 按范围未做：InfoHub 视频/语音、DNS 超时细节、真实桌面窗口验收、etflab 的 SOCKS 等。
- **最快正式收尾的最短步骤**：
  1. 批准激活 286 条绑定（建议先剔除 1 条边界项 `materials.read_material:result["error"]`，变 285；allocation 2 条按严格口径可再减 2），执行 248 条豁免（+ 可选 `QAGENT_KNOWLEDGE_DIR` 1 条），6 项 family 声明最后做。
  2. 批准类别 2 的 142 条豁免；类别 3 两条按你选择（建议豁免；若想闭环：A1 补 13 次回测场景、C8 改夹具后补一条）。
  3. 收尾非 obligations 的 lift 前置：6 种 `paper --` 等回退形态补进 Rust；确定 `expert`（gate 未过）/`trajectory`（未接线）/`planning`/`strategy` 几个 bridge 的去留（补到通过/移除）；重新打包 + 全量复验。
  4. 执行 `app lift`（纯 Rust 包），再按你的安排合并主线/开 PR/打 tag。
  不需要新功能开发；顺利的话约 1–2 轮（当天）可完成。
- **不建议现在批准**：
  - 不建议直接激活含 `materials.read_material:result["error"]` 的整包（先剔边界项）；不建议把 C9 用“宽口径绑定”消数（直接豁免更干净）。
  - 不建议给 C1/C10 新做测试接缝或大夹具（已有模块级对比，收益低）。
  - 不建议现在批准 A1/C8 之外的其它“证据不足”项——没有其它证据不足项；A1/C8 可由你决定豁免或补测。
  - 不建议现在执行 `app lift`、删除 Python 回退或打开切换开关：回退形态和 bridge 尚未收口，现在做会让少数极端写法直接报错。
  - 不建议现在修改 `main`/合并 PR：等 lift 与最终复验完成再一次性处理。

## 下一步（只推进一步）

请你只决定一件事：**类别 2 的 133 条（第 18 批后；旧 142）是否同意按“不影响功能、可安全豁免”整批处理？**（同意/不同意/要剔除哪几条）。其余（绑定激活、边界项、bridge 去留、主线）等这一步定了再逐个推进。

## 第 18 批 C10 关闭说明（2026-12-24 00:30；唯一 744 口径）

- **C10 9 条全部关闭**（297 binds；9 个新 case）：`ask-material-remote-gzip`→`_fetch Compressed transfer unsupported`；`ask-material-remote-size-header`→`_fetch Document exceeds 10 MB limit`；`ask-material-remote-size-stream`→`_fetch …~2`；`ask-material-remote-redirect-missing`→`_fetch Missing redirect target or too many redirects`；`ask-material-remote-http-404`→`_fetch Document unavailable: HTTP 404`；`ask-material-local-size-limit`→`_parse Document exceeds 10 MB limit`（huge.txt 10,485,761B）；`ask-material-remote-pdf-text-limit`→`_parse Extracted PDF exceeds text limit`；`ask-material-remote-html-no-paragraphs`→`_parse No readable HTML paragraphs…`；`ask-material-remote-unsupported`→`_parse Unsupported document type…`。另 `ask-material-remote-text-ok`/`html-ok`（exit0）为远端成功路径，无 C10 error 行；`export:materials.read_material` 已 bound，不强化。
- C10 的模块级覆盖（verify-impact 140/140）与 app 级 9 error + 2 exit0 现同时具备；`Too many redirects`（死代码，B10）、`Invalid material location`（B10）、`Material worker failed`（B10）不在 C10。
- **实现备注**：材料 fixture 辅助最初在 `scripts/record_original.py` 曾产生 30 条 recorder-harness 扫描项，已移至 `rust/app/tests/material_fixture_recorder.py`（tests 不扫描），账本恢复 744；无需 waive，后续数字均为 744/133 口径。
- 验证/模拟：verify 390→**381/387**（差集恰 9 C10、new-only 0）；sim **133/0/133**（error 125 + export 7 + env 1；账目 744=66+297+248+133）；残余 **133 = 0 + 116 + 17**；边界 env→132、worker→134、allocation 严格→135、import2→131；地板 B 全 waive→C17、推荐下界≈116、保守 116–133、C9 暂缓→122–133。
- 全量 replay：348a/b 均 Python/Rust 348/348、fallback 0；最终树 348c 由 case-recorder 重跑。本文件仅做分类/记录，不改 bindings/源码/case；未 waive/attest/activate/commit。
