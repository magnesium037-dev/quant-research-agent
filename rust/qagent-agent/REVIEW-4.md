# 第四次独立复审：`rust/qagent-agent`（REVIEW-3 的 G8/G9/G10 修复后）

复审日期：2026-12-22 21:20–21:35。对象：`rust/qagent-agent` 提交 `a2082bd`（2026-12-22 21:19:10，含 G8–G10 修复；`git status -- rust/qagent-agent` 为空）。只读 `REVIEW-3.md`、`REVIEW-FIXES.md`、`src/loop_.rs`/`dispatch.rs`/`expert.rs`、`tests/differential.py`、`tests/golden/`、`tests/golden.rs`、`tests/llm_wiring_test.rs`、`src/bin/agent-driver.rs`、新 fixtures（`reasonix-bad-url.json`/`reasonix-bad-url-k.json`/`reasonix-ca-missing.json`）、`qagent-llm/REVIEW-4.md`、`qagent-integration/PORT-NOTES.md`、`rust/app/src/units/{ask,paper,episode}.rs`。离线真实 Python 3.12.10 + FakeClient/FakeStore + 真实 loopback HTTP（仅 `127.0.0.1`）对照；未联网、未调真实模型、未改源码/tests/录制/MAP/原 Python、未 commit/push。探针与原始输出在仓库外 `E:\Users\Desktop\qa\_review_agent_scratch4`（`harness4.py`、`probe_f.py`、`probe_g.py`、`probe_f_*`、`baseline_rust.jsonl`/`.err`）。仅新增本文件。

## 结论

**REVIEW-3 的 G8、G9、G10 三项修复均真实生效，且现有 175 例差分未见回归。** 独立复跑：**175/175 golden 逐字节一致、driver stderr 0 字节**；`cargo test --lib` **35 passed**、`llm_wiring_test` **5 passed**；新探针 `probe_f` **30/30 一致**（G8 7 形态、G9 12 形态、G10 11 种 kind/组合）且 stderr 为 0；`probe_g` 验证 G11/流式/资产边界。

**仍不建议宣称“等价完成”**；但当前可作为默认路径的条件比上一轮更充分：
- `ask`/`chat --plain`：G8（配置 key 在客户端构造失败时脱敏）、G10（progress panic 静默/无后续事件/压缩回退）已实测对齐；可继续默认，只需记录 H1–H3 与 qagent-llm REVIEW-4 已知差异。
- `paper run`：G9 已修（非字符串 model 在 `paper_step` 审计失败、不推进；200 字符边界/空串/假值回退与 Python 一致），可保留默认；仍受 qagent-paper 其他边界与 H1（URL）/H2（framework）影响。
- `episode run`：agent 侧 `EpisodeBridge` 接口无新改动；`qagent-integration` 自 `a5fbd03` 后未变、仍无 `REVIEW.md`，agent 差分仍无 episode 案例（175 例均为 research/paper），真实 bridge 只由 `qagent-integration` 自测覆盖；缺 `phase` 仍 `'phase'` vs Python `'home'`；建议补审后再宣称默认。
- **新差异**：H1（`expert._url` 的 `url::Url` vs Python `urlsplit`，4 形态）、H2（framework 章节边界的 Unicode `No/Nl`）、H3（G11 宿主 `NO_PROXY=[::1]`）、H4（残余/盲区）。均非正常路径阻断；H1 影响外部/编辑过的知识库，H3 影响宿主代理环境。

## 可信范围

- **基线**：重建 driver 后回放 `tests/golden/scenarios.json`：**175/175 与 `expected.jsonl` 逐字节一致、0 mismatch、stderr 0 字节**（`golden.rs` 已新增 stderr 为空断言；旧 168 字节 panic 噪声已消失）。本轮未重跑完整 `cargo test --test golden`（~3 分钟）与 3 个 integration 测试；35 lib + 5 llm_wiring 已独立跑。`REVIEW-FIXES` 宣称 44 passed = 35 lib + 1 golden + 3 integration + 5 llm_wiring，与已跑数字一致。
- **新探针**：`probe_f` 30 例（G8 7、G9 12、G10 11/12）→ **30/30 一致**，driver stderr **0 字节**。`probe_g`：G5 URL 5 例（4 差异）、framework 边界 5 例（2 差异）、G11 loopback 2 例（1 差异）、driver-only stream progress 2 例；另 4 例特殊字符 config key（`"`/`\`/换行/空格）**4/4 一致**。
- **环境**：本轮开始时 agent 工作树干净；无并发改动干扰（`keep_home` 已入提交）。loopback 只连 `127.0.0.1`；G11 用显式 `NO_PROXY=[::1]` 模拟宿主；隔离代理变量后 loopback `model:7` 两侧一致。真实 DNS/HTTPS/模型未用。

## G8/G9/G10 逐项验证

### G8 配置 key 脱敏（PASS）
`loop_.rs` 在 `resolve_client_config`/`client_from_config` 之前，若 `LLM_API_KEY` 不存在则用 `model_config` 的 `api_key_string()` 注入 `final_redactor`（`setdefault` 语义）。`probe_f` 7 例全部一致（`g8_*`）：

| 场景 | 结果 |
| --- | --- |
| `QAGENT_CONFIG` 坏 URL + `apiKey=cfg-secret-key-123456`，question 含 key | 两侧 `partial`；report `[REDACTED]`；`finished`/`working_memory`/`events` 无明文（`create_calls` 中 question 保留明文——Python 也在 `model_config` 之前 `clean(question)`，一致） |
| 坏端口（`https://api.example.test:abc/v1`）+ 配置 key | 同上，两侧一致 |
| CA 缺失（`SSL_CERT_FILE` 指向不存在文件）+ 配置 key | 两侧 `FileNotFoundError` + report 已脱敏、无明文 |
| 短 key `"k"`（`reasonix-bad-url-k.json`，question `k 是否泄露`） | 两侧 report 无 `k`、含 `[REDACTED]` |
| `LLM_API_KEY=""` + 配置 key | 两侧不脱敏（空 env 胜过 config key），明文一致 |
| `LLM_API_KEY="env-key-999"` + 配置 key | 两侧仅脱敏 env key，配置 key 明文一致 |
| 特殊字符 key（`a"b`/`a\\b`/`a\nb`/`a b`） | 4/4 一致（含引号/反斜杠/换行时两侧均不脱敏，空格 key 两侧均脱敏） |

残余：配置 key 会进入 `runs.question`（两侧都在 `model_config` 前执行 `clean(question)`，属原行为，非差异）；`dispatch` 里的 `Redactor::from_env()`（`update_working_state`/paper 缓存）仍不认 config key，但最终 `clean`/事件/落库已由 loop 的 `final_redactor` 兜住（REVIEW-2 已测 env 未设场景一致；本轮未再发现可见差异）。

### G9 paper 非字符串 model（PASS）
`PaperContext.model` 改为 `Value`，`paper_step` 在调用 `step_session` 前做与 Python `paper.step_session` 相同的 audit 校验（`run_id/model/protocol_id` 均须 1..=200 字符且无 `<32` 控制符，非字符串 model 报 `Invalid trusted paper audit context`）。`probe_f` 12 例全部一致（`g9_*`）：

- 失败且不推进：`7`、`true`、`["m"]`、`{"a":1}`、`1.5`、`"a"*201`、`"a\nb"` → 两侧 `partial`、`paper_steps=[]`、`paper_step: Invalid trusted paper audit context`、报告 `未推进…`、状态 cursor 0、2 次模型请求一致。
- 成功：`"a"*200`（长度上界含 200）→ 两侧 `completed`、推进 1 步；`0`/`[]`/`""`/`false` → 按 Python `model or model_config()` 回退默认字符串，两侧 `completed` 且推进一致。
- 残余：episode 的 `_generation.model` 同属 typed 边界（未单独探）；`paper.model` 现保留原始 Value，`paper_observe` 等不涉及 audit；`AuditContext.model` 仅接受 str（Rust typed），与 Python 的审核规则一致。

### G10 `on_progress` / 流式 / 压缩（PASS，含流式盲区）
- **panic 静默**：`install_quiet_progress_hook`（`loop_.rs:323-346`）用线程局部标志在回调执行期间抑制 panic hook；`probe_f` 全部 30 例 driver **stderr 0 字节**，175 基线 stderr 0 字节（旧 168 字节噪声消失）；`golden.rs` 新增 stderr 为空断言。独立探针的 `progress boom` 只进入 report/failures，不打印 panic 文本。
- **各 kind**：`context`/`request`/`reasoning`/`tokens`（主循环带 usage 响应）/`tool`/`tool_start`/`tool_end`/压缩 `request`/压缩 `tokens`/压缩 `tokens`+主 `tokens` 共 10–11 例全部一致：
  - `request`：回调抛错后 `requests=[]`（Rust 在 `request` emit 后立即 `check_progress!`，`loop_.rs:1482`），无模型调用，`model_calls=1`、partial；
  - 主 `tokens`：收到 1 次请求后抛错、partial、无后续事件；
  - `tool`/`tool_start`/`tool_end`：在对应 emit 后即停，不重复/不继续工具循环；
  - 压缩 `tokens`：两侧都走 extractive 回退 + `摘要压缩失败（ValueError）…` warning、`summary.method=extractive`、继续主循环并 `completed`（`probe_f:g10_compress_tokens`）；压缩+主 tokens 两次抛错时两侧均 `partial`、仍保留 extractive warning 与 2 次请求；正常压缩对照（model 摘要 + 无 warning）一致；
  - `stream`（driver-only）：`progress_raise.kind=stream` → `status=partial`、progress 仅 `[context, request]`、无后续事件、stderr 空；`kind=tokens`（stream 事件后）→ `[context, request, stream]` 后中止；Rust 单测 `stream_progress_panic_aborts_without_later_events_or_stderr` 通过（lib 35）。
- **残余**：175/175 差分仍**没有 agent 级流式场景**（`run_python` 的 FakeClient 无 stream 迭代；流式只由 `llm_wiring_test` 的取消/超时与 Rust 单测覆盖）。`streamed_message` 仍先收集事件、`client.streamed_message` 返回后逐条回放（现在每事件后检查 pending_error，能即时中止且不再有后续事件），但相对 Python 的逐 chunk 节流预览（50ms）与真实中途取消仍有时间差；无法在回调中取消流（REVIEW-FIXES 已声明）。全局 panic hook 由库永久安装（委托原 hook，仅回调期间抑制），对嵌入宿主属进程级副作用，建议在 API 文档注明。回调 panic payload 非 `String`/`&str` 时落为 `"progress callback failed"`（Python 的异常类/消息语义无法区分），低概率边界。

## 新发现

### H1 [P2] `expert._url` 仍比 Python `urlsplit` 严格（4 形态，知识库/外部 URL）

`expert.rs::url_field` 用 `url::Url::parse` 并要求 `scheme∈{http,https}`、`host_str` 非空、无用户名/密码；Python `expert._url` 用 `urlsplit`，**不访问 `.port`**，只检查 `scheme`/`hostname`/`username`/`password`。通过 `get_historical_cases`（含 1 个案例，source/evidence 同 URL）真实 Python vs driver 对照（`probe_g`）：

| 知识库 URL | Python | Rust |
| --- | --- | --- |
| `https://example.com:99999/x` | 接受并返回案例 | `get_historical_cases: 研究资料 URL 无效` |
| `https://example.com:abc/x` | 接受（不触发 `.port` 解析） | 同上拒绝 |
| `https://exa mple.com/a`（host 含空格） | 接受（hostname 非空） | 同上拒绝 |
| `http://[::1/x`（未配平 IPv6） | 工具失败 `Invalid IPv6 URL`（urlsplit 的 ValueError 原文） | 工具失败 `研究资料 URL 无效`（文案不同） |
| `https://example.com/a b` | 接受 | 接受（一致） |

官方 `src/qagent/knowledge` 内 URL 合法，故 175 例不触发；外部/编辑过的知识包或未来 case 会触发。**建议**：`_url` 按 `urlsplit` 语义实现（不解析 port；接受空格 host/非法端口；未配平 `[` 抛 `Invalid IPv6 URL`），或在知识发表前做严格校验并记录 known-diff；补 `ge_url_*` 差分。

### H2 [P3] framework 章节边界：`No/Nl` 数字被 Rust 当作边界

`expert.rs::numbered_heading` 用 `char::is_numeric`（Nd/Nl/No），Python `re` 的 `\d` 只匹配 Nd。`probe_g` 用合成 `docs/OPPORTUNITY_FRAMEWORK.md` 走 `get_opportunity_framework("需求")`：

- `## 1. 需求 ... ## ². 尾 ... ## 3. 场景`（上标 ²，No）：Python 不认 `²` 为章节边界，`需求` 内容包含 `## ². 尾 … 乙`；Rust 在 `## ².` 处截断，只到 `甲` → 内容不同。
- `## Ⅱ. 尾`（罗马数字 Ⅱ，Nl）：同样 Python 包含、Rust 截断。
- `## ２.`（全角 ２，Nd）/`## ٢.`（阿拉伯-印度 ٢，Nd）：两侧都截断，一致；`framework_core` 的 `\x1c` trim 已与 Python `strip` 一致。

仅影响手工/异常方法库文档；当前 `docs/OPPORTUNITY_FRAMEWORK.md` 不受影响。**建议**：边界数字改为 `char::is_ascii_digit` 之外仅接受 Nd（`unicode` Nd 类），与 Python `\d` 一致；补 `fw_superscript/roman` case。

### H3 [环境，P2/P3] G11：宿主 `NO_PROXY` 含 `[::1]` 时 Python 默认客户端构造失败、Rust 成功

`probe_g`（真实 loopback 默认客户端，`QAGENT_CONFIG` 含 `apiKey="loop-key-123"`、`model:7`、`baseUrl=http://127.0.0.1:<port>/v1`）：

- env 含 `NO_PROXY="[::1]"`（其余代理变量清空）：Python `partial`、report `- InvalidURL`（`client_from_env()` 构造期失败，未发请求）；Rust `completed`、report `loop-7`、实际请求体 `"model":7`。
- 清空代理 env：两侧 `completed`、report `loop-7`、请求体 `"model":7` 一致。

根因在 `qagent-llm`（`httpx` 的 `NO_PROXY` 解析，REVIEW-4 P2-4 仍未修）；agent 默认路径因此出现“Python 不可构造/Rust 可用”的状态差。175 例已清代理变量，不覆盖。建议在用户可见已知差异列明（或修 llm 的 bracketed IPv6 解析），不要在真实宿主环境上宣称状态等价。

### H4 [残余/盲区] 资产路径、episode bridge、paper 状态、取消/重试

- **G5 资产路径**：`ExpertPaths::repo_default` 仍保留编译期 manifest 回退；当前 `agent-driver.exe` 字节仍含仓库名 89 处、`OPPORTUNITY_FRAMEWORK` 3 处（`probe_g` 检出）。运行时可解析（env/祖先目录）已修，但安装态仍需随包携带 `docs/OPPORTUNITY_FRAMEWORK.md` + `src/qagent/knowledge`；缺文件错误类/`FileNotFoundError` 已对齐（G5 上轮 case）。`url::Url`/framework 边界见 H1/H2。
- **episode bridge**：a2082bd 未改 `qagent-integration`/`EpisodeBridge`；`qagent-integration` 仍无 `REVIEW.md`，其 `tests/e2e.rs` 本轮未跑；agent 175 差分无 episode 案例；缺 `phase` 仍 `KeyError 'phase'`（Python 真实 `render_run` 先抛 `KeyError 'home'`）；`render_run` 非字符串 answer 仍以 `&str` 传递。`episode create/run` 已接 app → 该缺口现在是 app 默认路径风险，建议单列复审。
- **paper 状态**：G9 失败不推进已验证（`paper_steps=[]`、cursor 0、partial）；成功/边界（200 字符）与已有 9 个 paper 差分 case 一致；`paper create` 真实数据源与 qagent-paper 其余边界（R2/R4/R7）仍依赖上游；`paper_model_*` 已入 175 golden。
- **取消/重试**：`llm_wiring_test` 5/5；非流式/流式错误分类仍只在 `error.is_cancelled()` 归取消（`ReadTimeout`/`APITimeoutError` 保持普通失败）；**默认 `cancel_after_chunk=false`（prompt 取消）仍非 Python**，`ask`/`chat` 无 cancel token 故无感，调用方需显式 `with_cancel_after_chunk(true)`（REVIEW-FIXES/llm REVIEW-4 已列）；无自动重试（`MAX_RETRIES=0`）沿用 llm 545 例；非流式“取消置位后超时/断连”与首块前取消的精确时序未做新对照；qagent-llm REVIEW-4 剩余（HTTPS raw-path、深嵌套阈值、`SSL_CERT_DIR` subject-hash、`NO_PROXY=[::1]`、SOCKS）不在本 crate。

## 建议补充的 case（按优先级）

1. **H1**：`ge_url_bad_port_99999`、`ge_url_bad_port_abc`、`ge_url_space_host`、`ge_url_unbalanced_ipv6`（用 `tests/fixtures/knowledge-*` 新增外部 URL 知识 fixture；断言 Python 接受/错误原文 vs Rust）。
2. **H2**：`framework_heading_superscript`（`## ².`）、`framework_heading_roman`（`## Ⅱ.`）；现有 `framework_heading_unicode` 只覆盖 Nd。
3. **G10 流式**：把 agent 级 stream（含 progress_raise kind=stream/tokens、无后续事件、stderr 空、节流/最终 preview 顺序）接入差分或独立 Rust/Python loopback 对拍；目前仅单测/driver-only。
4. **G9/G8**：把 `probe_f` 的 `g9_model_dict/float/long_201/ctrl/200/0/[]/""/false`、`g8_bad_port_secret`、`g8_missing_ca_empty_env`、`g8_bad_url_env_key` 固化为 golden（现有 9 例只覆盖 7/true/["m"]、坏 URL/短 k、CA、空 env）；另加 `LLM_API_KEY=""` + CA 失败 + 配置 key。
5. **H3/环境**：保留隔离代理的 175 例，同时增加显式 `NO_PROXY=[::1]` 专项 case（预期 Python `InvalidURL` vs Rust 完成）或按 llm 修复后再统一；`qagent-integration` 独立复审 + episode 级差分。

## 复现

```powershell
cd E:\Users\Desktop\qa\量化agent-旧仓归档-20261208-005022
rust\qagent-agent\target\debug\agent-driver.exe rust\qagent-agent\tests\golden\scenarios.json > E:\Users\Desktop\qa\_review_agent_scratch4\baseline_rust.jsonl 2> E:\Users\Desktop\qa\_review_agent_scratch4\baseline_rust.err   # 175 lines, stderr 0
F:\环境\rust\cargo\bin\cargo.exe test --manifest-path rust\qagent-agent\Cargo.toml --offline --lib              # 35 passed
F:\环境\rust\cargo\bin\cargo.exe test --manifest-path rust\qagent-agent\Cargo.toml --offline --test llm_wiring_test  # 5 passed
$env:PYTHONPATH='src'
E:\Users\Desktop\qa\.venv\Scripts\python.exe E:\Users\Desktop\qa\_review_agent_scratch4\probe_f.py   # 30/30 matched, stderr 0
E:\Users\Desktop\qa\.venv\Scripts\python.exe E:\Users\Desktop\qa\_review_agent_scratch4\probe_g.py   # H1/H2/H3 + stream driver-only
```

原始输出：`probe_f_{py,rust}.jsonl`、`probe_f_driver_stderr.txt`、`baseline_rust.{jsonl,err}`；`probe_g.py` 内联输出 G5/G11/stream（可重跑）。未写仓库 `tests/scenarios.json`/golden。
