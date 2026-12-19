# qagent 模型调用层 Rust 重写依赖调研

- 调研日期：2026-12-19；仓库：`E:\Users\Desktop\qa\量化agent-旧仓归档-20261208-005022`，分支 `feat/rust-port`，HEAD `77100c4`。只读调研，未改源码、未提交。
- 证据标签：**【源码】**＝本仓源码、本机安装的 Python SDK（openai 2.54.0 / httpx 0.28.1）或从 crates.io 下载解包的 crate 源码；**【文档】**＝官方文档/站点；**【推断】**＝由已核实事实推出、尚未在 Rust 实测；**【未验证】**＝本次未查到一手依据。
- 版本口径：crate 版本取 crates.io 2026-12-19 的 `max_stable_version`；不引用任何性能数据。
- 关联基线：`pyproject.toml` 声明 `openai>=1.0,<3`、`httpx>=0.27,<1`；本机 `.venv` 实装 `openai 2.54.0`、`httpx 0.28.1`。

## 1. 结论

**推荐：直接使用 `reqwest 0.13.5` + `serde`/`serde_json` + `tokio`，SSE 解析自写薄层（约一个纯函数模块）或复用 `eventsource-stream 0.2.3`；不使用 `async-openai` 或 `openai-api-rs` 作为模型调用封装。**

理由（按重要性）：

1. **`reasoning_content` 必须原样回传，且是非标准扩展字段。** DeepSeek 文档明确：请求携带 `tools` 时，后续所有轮次必须把此前轮次的 `reasoning_content` 完整传回，否则返回 400；本仓在工具调用轮的 assistant 消息里做同样回传（`src/qagent/agent.py:860-865`），测试断言了回传（`tests/test_agent.py:192`、`tests/test_tui.py:66`），并且推理内容只在内存轮转、不落盘（`tests/test_agent.py:107`、`tests/test_tui.py:70`）。`async-openai 0.43.0` 的请求/响应类型与流式 delta 类型都没有 `reasoning_content` 字段；`openai-api-rs 10.0.2` 的**请求**消息类型也没有该字段（只有响应类型有），无法原样回传。
2. **“无自动重试”是硬要求。** 当前客户端以 `max_retries=0` 构造（`src/qagent/agent.py:102-103`），测试断言该参数（`tests/test_expert_agent.py:147-150`）。`async-openai 0.43.0` 默认内置重试层：`OpenAIRetryLayer::default()` 为 3 次重试，覆盖 429、5xx 与连接错误；要关掉需启用 `middleware` feature 并自行组装 tower 栈（详见 §3.2）。直接 reqwest 没有应用层自动重试，只有 0.13 文档写明的协议层 NACK 重试默认策略。
3. **流式超时语义是“读空闲超时”，不是整条流的总超时。** 当前 `timeout=45.0` 在 openai SDK 内转成 `httpx.Timeout(45.0)`（connect/read/write/pool 各 45s，无总截止时间；本机 SDK 与 httpx 已核实）；流式读取期间只要每次读在 45s 内返回即可继续。`scripts/run_episode_pilot.py:161-163` 的注释直接写明本地网关可能超过 45s、并改为 `httpx.Timeout(180.0, connect=10.0)`。`reqwest 0.13.5` 区分 `timeout`（整请求总截止）与 `read_timeout`（单次读重置），能精确表达这一语义；`openai-api-rs` 的 `with_timeout` 只有 `reqwest::ClientBuilder::timeout` 一个总超时（秒级 `u64`），流式下会与现状不同。
4. **工具调用分片与增量状态机需要完全可控。** `async-openai` 的流式 chunk 提供 `index`、可选 `id`/`type`/`function.name`/`function.arguments`，但 `create_stream` 只返回原始 chunk，不负责按 `index` 拼接；`openai-api-rs` 的流式 `ToolCall` 结构要求 `id: String`、`type: String` 且**没有 `index`**，后续只带 `arguments` 的分片会被 `filter_map(...ok())` 丢弃，也无法合并同名工具分片（详见 §3.3）。自持该状态机是本层核心行为，复用封装反而要绕过或重写。
5. **配置与 URL 安全校验是本仓自定义规则，不交给 SDK。** 只允许无内嵌凭据、无 query/fragment 的 HTTPS，或字面回环 IP 的 HTTP（`127.0.0.1`、`::1`；拒绝 `localhost`、`127.0.0.2`、`::ffff:127.0.0.1` 等），端口非法报错（`src/qagent/agent.py:92-100`；测试 `tests/test_expert_agent.py:144-160`）。自持客户端可直接复用同一份校验结果并精确控制 URL 拼接。
6. **错误面与脱敏面需要自己掌控。** 业务层只允许两类错误文本进入报告：`ValueError` 原文，或非 `ValueError` 的异常类名（`src/qagent/agent.py:956-961`）；供应商响应体不得进入报告/落盘；预览层还要处理跨分片密钥（`stream_preview`，`agent.py:371-382`）。自持错误枚举能把 HTTP 状态、`error.code/type`、`Retry-After` 留在内部诊断，而只向报告投影安全文本。
7. **依赖面与体量。** `async-openai 0.43.0` 约 2.6 万行 Rust、261 个文件、127 个已发布版本；`openai-api-rs 10.0.2` 约 4.6 千行。直接 reqwest 方案只需 HTTP/TLS/JSON/SSE 与状态机，接口面小，测试替身可直接对齐现有 `FakeClient`。

**不推荐的场景说明**：若团队希望复用 OpenAI 类型并接受“自定义 serde 类型 + 自带状态机”，`async-openai` 的 `byot`（`create_byot`/`create_stream_byot`，可传 `serde_json::Value`）是一条中间路线，但仍需处理默认重试、默认无超时、非标准字段与流式拼接，且必须自己读取 SSE；相比直接 reqwest 没有明显净收益。

## 2. 现状行为核实（源码 + 测试）

### 2.1 配置解析与客户端构造

| 行为 | 依据 |
| --- | --- |
| 环境变量 `LLM_BASE_URL`、`LLM_MODEL`、`LLM_API_KEY` 优先；三者不全时读 `QAGENT_CONFIG` 或 `~/.reasonix/config.json`，键为 `apiKey`、`model`、`baseUrl`/`base_url`；显式环境变量优先于文件 | `agent.py:61-83`；`tests/test_cli.py:164-172` |
| 默认 `base_url=https://api.deepseek.com`、`model=deepseek-flash`；别名 `deepseek-v4-flash`、`deepseek-v4-flash-vision-exp` → `deepseek-flash` | `agent.py:17,77-79` |
| `source` 记录配置来源（`environment` 或配置文件路径），供 `doctor` 输出 | `agent.py:65,73-74,82`；`cli.py:113-127` |
| 文件里的 key 会 `os.environ.setdefault("LLM_API_KEY", ...)`，影响后续 `stream_preview`/`clean` 的脱敏 | `agent.py:80-81,26-30,373` |
| 缺配置抛 `ValueError("缺少模型配置: " + 英文变量名列表)`；`LLM_MODEL` 为空另有 `ValueError("缺少 LLM_MODEL")` | `agent.py:88-91,748-749` |
| URL 规则：scheme 为 `https`，或 `http` 且 hostname 为字面 `127.0.0.1`/`::1`；必须有 hostname；不得有 username/password/query/fragment；端口非法单独报错；错误消息 `LLM_BASE_URL 须为无内嵌凭据的 HTTPS 或字面回环 IP HTTP 地址` / `LLM_BASE_URL 端口无效` | `agent.py:92-100`；`tests/test_expert_agent.py:144-160` |
| SDK 构造：`OpenAI(base_url=..., api_key=..., timeout=45.0, max_retries=0)` | `agent.py:101-103`；测试断言 `base_url` 与 `max_retries` |
| 路径拼接：SDK 先给 `base_url` 补尾斜杠，再把相对路径 `chat/completions` 拼到其 raw path 后。因此 `https://api.deepseek.com` → `https://api.deepseek.com/chat/completions`；`http://127.0.0.1:18789/v1` → `.../v1/chat/completions`；`.../v1/` 同样得到 `.../v1/chat/completions` | 【源码】openai 2.54.0 `_base_client.py:496-507` 与 `_enforce_trailing_slash`；**注意不能直接对无尾斜杠的 `/v1` 做 `Url::join`** |
| 请求头：`Authorization: Bearer <key>`；SDK 额外发送 `X-Stainless-*` 等头；默认 `follow_redirects=True` | 【源码】openai SDK `_base_client.py:468-494,869-875`；`X-Stainless-*` 是否被网关检查【未验证】，不要求 Rust 侧逐个复刻 |

### 2.2 非流式调用

| 调用点 | 参数与行为 |
| --- | --- |
| `probe_tools`（`agent.py:106-114`） | `chat.completions.create(model, messages, tools=[capability_probe], tool_choice="auto", max_tokens=4096)`；只接受恰好 1 个 `capability_probe` 且 `arguments` 解析为 `{"token":"ok"}`，否则 `ValueError("模型未通过工具调用能力检查")`；测试 `tests/test_agent.py:172-178` |
| `run_research` 非流式（`agent.py:849-855`） | `create(model, messages, tools=available_tools, max_tokens=8192)`；读取 `response.usage`（有则 `model_dump(exclude_none=True)` 后 emit `tokens`）、`choices[0].message` 的 `content`、`reasoning_content`、`tool_calls`；测试用 `FakeClient` 注入 |
| 记忆压缩（`agent.py:631-648`） | `create(model, messages, response_format={"type":"json_object"}, max_tokens=4096)`；要求 `finish_reason == "stop"` 且无 `tool_calls`，否则 `ValueError("摘要输出未完整结束或请求了工具")`；`content` 解析 JSON 后校验 `summary` 非空；失败降级为 extractive 摘要，只把异常类名写入 warning |
| 响应取值 | `choices[0].message`：`content` 可为 `None`；`reasoning_content` 为 SDK 额外字段（Pydantic `extra="allow"`，`getattr` 可读，缺失为 `None`）；`tool_calls[]` 含 `id`、`function.name`、`function.arguments`（原始字符串）。【源码】openai SDK `_models.py` 的 `ConfigDict(extra="allow")`；`chat_completion.py` 类型字段 |

### 2.3 流式调用与 tool_calls 累积（`agent.py:385-434`）

请求：`create(model, messages, tools=available_tools, max_tokens=8192, stream=True, stream_options={"include_usage": True})`；测试 `tests/test_tui.py:53-70` 覆写了流式返回的请求断言。

逐 chunk 处理（顺序即约束）：

1. `cancelled()` 为真 → 抛 `KeyboardInterrupt`（在任何 chunk 处理之前）。
2. `chunk.usage` 非空 → 记录 `usage`（`model_dump(exclude_none=True)`）；usage 块可以 `choices` 为空（`tests/test_tui.py:59`）。
3. `chunk.choices` 为空 → 跳过。
4. `choice = choices[0]`；`delta = choice.delta`。
5. `content += delta.content or ""`；`reasoning += getattr(delta, "reasoning_content", None) or ""`。
6. `delta.tool_calls or []`：按 `part.index` 建条目 `{id:"", name:"", arguments:""}`，把 `part.id or ""` 拼到 `id`，`part.function.name or ""` 拼到 `name`，`part.function.arguments or ""` 拼到 `arguments`（`part.function` 缺失则只拼 id）。
7. 预算检查（每次增量后）：单条目 `arguments` 长度 > 16000，或条目数 > `MAX_TOOL_CALLS`(24) → `ValueError("模型工具请求超过预算")`；`content` 与 `reasoning` 总长 > `MAX_CONTEXT`(160000) → `ValueError("模型输出超过上下文预算")`。
8. 预览：`time.monotonic() - last_update >= 0.05` 时 emit `("stream", {"content": preview, "reasoning": preview, "pending_tools": [name...]})`；`stream_preview` 做密钥/`sk-` 脱敏、去掉控制字符（保留 `\t\n` 等），非 final 时还会截掉可能处于密钥前缀末尾的片段。
9. `finish = choice.finish_reason or finish`（保留最后一个非空值）。
10. `finally: stream.close()`（正常、抛错、取消都关闭；测试 `tests/test_tui.py:65,81`）。
11. 循环后若已取消 → 再抛 `KeyboardInterrupt`。
12. `finish` 必须为 `"stop"` 或 `"tool_calls"`，否则 `ValueError("模型输出未完整结束（截断或连接中断），草稿未发布")`（`finish="length"` 或缺失都算；`tests/test_tui.py:83-85`）。
13. 最后一次 emit `stream`（`final=True`），再 emit `tokens`（usage）。
14. 组装工具调用：每个条目的 `id`、`name` 都非空，否则 `ValueError("模型工具调用缺少 ID 或名称")`；返回 `SimpleNamespace(content, reasoning_content=reasoning or None, tool_calls)`。`reasoning` 为空串时返回 `None`；`content` 始终是字符串。
15. `tests/test_agent.py:268-275`：方案工具已在早前轮成功执行、后续流失败时，`action_plans` 保留、状态 `partial`、不发布草稿。

### 2.4 消息构造与 `reasoning_content` 回传（`agent.py:855-947`）

- 无 `tool_calls`：`answer = message.content or ""`，状态 `completed`，循环结束；该最终 assistant 消息不追加到 `messages`。
- 有 `tool_calls`：追加 assistant 消息：
  - `role: "assistant"`；
  - `content`：`message.content if message.content is not None else ""`（**空字符串也要保留**；`tests/test_expert_paper_e2e.py:39-42` 的 FixtureClient 明确要求所有消息 `content` 为字符串）；
  - `tool_calls`：`[{id, type:"function", function:{name, arguments}}]`，`arguments` 原样保留字符串；
  - `reasoning_content`：仅当取到的值 `is not None` 时写入（流式为空时是 `None`；非流式空串也会写入，属边角差异）。
- 每个工具结果追加 `{"role":"tool","tool_call_id":tool.id,"content":encoded(model_tool_payload(...))}`；工具调用失败也写入 `{"error": ..., "retryable": false, "retry_policy": "same arguments already failed; choose different inputs or stop"}`，同参重试不发第二次（`tests/test_agent.py:85-93`）。
- 推理内容只用于本轮流式预览与回传；不进入 `store.finished`、报告与上下文快照（`tests/test_agent.py:107`、`tests/test_expert_agent.py:123-124`、`tests/test_tui.py:70`、`tests/test_expert_paper_e2e.py:21,28`）。
- **外部依据**：DeepSeek Thinking Mode 文档（https://api-docs.deepseek.com/guides/thinking_mode ）明确：请求带 `tools` 时，此前所有轮次的 `reasoning_content` 都要传回并拼入上下文，即使该轮没有工具调用；不传会 400。不带 `tools` 时可不传，传了也被忽略。这解释了为何 `compress_memory`（无 tools）不需要回传，而主循环必须回传。

### 2.5 取消、超时与错误文本

- 取消：`cancel_event`（`threading.Event`）→ `cancelled` 闭包（`agent.py:692`）；请求前、每个工具前、流内每 chunk、流循环后都检查；请求开始前已置位时 0 次模型调用（`tests/test_memory_agent.py:127-134`）；取消时状态 `cancelled`、失败项 `"用户取消，保留已完成工作。"`、不发布流式草稿（`tests/test_tui.py:72-82`）；`stream.close()` 必须调用；压缩阶段取消则保留 extractive 摘要（`agent.py:649-652`）。
- 超时：45s 来自 `OpenAI(timeout=45.0)`；httpx `Timeout(45.0)` 四阶段各 45s，无整请求总截止（本机核实）。流式下等价于读空闲 45s；非流式下一次响应读取也以单次读计。**pilot 例外**：`scripts/run_episode_pilot.py:161-163` 用 `client_from_env().with_options(timeout=httpx.Timeout(180.0, connect=10.0), max_retries=0)`，仅该脚本；并支持 `extra_body` 注入 `enable_thinking`/`thinking_budget`（169-171）与请求间最小间隔限速（172-176）。
- 错误投影：`run_research` 捕 `KeyboardInterrupt` → `cancelled`；其余异常：`ValueError` 取 `str(exc)`，其他只取 `type(exc).__name__`；之后 `clean()` 脱敏（`agent.py:956-961`）。真实 SDK 错误类名包括 `APITimeoutError`、`APIConnectionError`、`BadRequestError`、`AuthenticationError`、`RateLimitError`、`InternalServerError` 等（【源码】openai `_exceptions.py`）；测试用 `TimeoutError("secret")` 验证“不泄露 secret、不标 completed”（`tests/test_agent.py:211-216`）。
- pilot 的诊断投影 `safe_model_error`（`run_episode_pilot.py:250-266`）：只记录异常类名、`http_status`、白名单 `error_code`/`error_type`、`Retry-After` 秒数、关键词命中；绝不返回 provider 正文；`audited_create`/`audited_stream`（167-187,269-283）记录响应里的 `model`、`model_errors`，并在正常/失败/提前取消时关闭流。
- 脱敏：`clean` 将 `LLM_API_KEY`、`FEISHU_APP_SECRET` 原值与 `sk-[A-Za-z0-9_-]{12,}` 替换为 `[REDACTED]`，再用 `json.dumps(... allow_nan=False)` 往返（`agent.py:23-31`）；`stream_preview` 处理跨 chunk 密钥与 `sk-...`（`agent.py:371-382`；测试 `tests/test_tui.py:87-91`）。
- 模型预算：最多 12 次模型调用、24 次工具调用、12 次实验（`agent.py:14,838-953`）；`reasoning` 事件在无内容时发 `"本轮接口未返回推理内容。"`（`agent.py:854`）。

### 2.6 测试替身与脚本耦合

- `FakeClient` 只实现 `client.chat.completions.create(**kwargs)`（记录 kwargs）与可选 `close()`（`tests/test_agent.py:44-55`）；测试直接注入 `run_research(..., client=...)`（`agent.py:745-747`）。
- `scripts/run_episode_pilot.py` 通过 `client.chat.completions.create = audited_create` 猴子补丁拦截；Rust 需要显式钩子/装饰器接口，或让 pilot 自己包一层 trait 实现，不要假设能改方法。
- TUI/CLI 的流式测试全部使用合成 chunk（`tests/test_tui.py:18-31,52-91`），不验证真实 API；迁移验证也应保持离线。

## 3. 候选方案对比

| 能力 | 直接 reqwest 0.13.5 + 自写状态机 | async-openai 0.43.0 | openai-api-rs 10.0.2 |
| --- | --- | --- | --- |
| 工具调用（非流式） | 完全可控（JSON 直传直收） | 有 `tools`/`tool_choice`/`ChatCompletionMessageToolCalls`；构造消息需齐全字段 | 有 `tools`/`tool_choice`/`ToolCall`；但流式分片结构有缺陷（见下） |
| 流式 tool_calls 累积 | 自己按 `index` 拼；完全匹配现状 | chunk 类型含 `index`(u32)、可选 `id`/`type`/`function`；**不提供拼接助手**，需自己拼；`ChatCompletionMessageToolCallChunk.index` 为必填 | **不支持正确累积**：流式复用的 `ToolCall` 要求 `id`、`type` 必填且无 `index`，后续只带 `arguments` 的分片会被丢弃；`name`/`arguments` 分片无法可靠合并 |
| 流式 content / 结束/用量 | 完全可控 | 有 `content`/`finish_reason`/`usage`；`create_stream` 只给原始 chunk | 流式枚举一次事件只返回一个 `Content`/`Reasoning`/`ToolCall`/`Done`；**无 `finish_reason`、无 usage、无 model、无 chunk id**；未提供 `stream_options.include_usage`；同一 chunk 同时含 content 与 reasoning 时只取一个 |
| `reasoning_content` 读取 | 直接读 JSON 字段 | delta 类型无该字段，会被 serde 忽略（未 deny unknown）；需 `byot` 或自建类型 | 非流式响应有 `reasoning_content`（且有 `reasoning` alias）；流式能解析 delta 的 `reasoning` 或 `reasoning_content`，但会把字符串里的字面 `\\n` 替换为换行（`replace("\\n", "\n")`），改变原文 |
| `reasoning_content` 回传 | 自己在 assistant 消息里写 | 请求 assistant 消息类型无该字段，无法直传；`byot` 可用 `Value` 绕过 | **请求消息类型无该字段**，无法回传；`ChatCompletionMessage` 仅 role/content/name/tool_calls/tool_call_id |
| 自定义 base URL | 完全可控（含路径拼接/校验） | `OpenAIConfig::with_api_base`；`url()` 直接 `format!("{}{}", api_base, path)`，path 为 `/chat/completions`；不补斜杠、不做安全校验 | `with_endpoint` 或 `OPENAI_API_BASE`；有 URL 拼接处理；不做本仓安全校验 |
| 超时 | `connect_timeout` + `read_timeout` 可分别设；`timeout` 为整请求截止；默认无超时 | 默认 `reqwest::Client::new()`，无超时；可用 `Client::build(http_client, config)`/`with_http_client` 注入带超时的 reqwest client；无“读空闲超时 vs 总超时”封装 | 仅 builder `with_timeout(u64 秒)` → `ClientBuilder::timeout`（整请求总截止）；流式下不等价于 45s 读空闲；connect 无单独配置 |
| 取消/中断 | `tokio::select!` + 丢弃响应流即取消底层连接；可显式关闭 | async；丢弃 stream 取消；`Stream::close` 由 `StreamResponse` Drop 处理（是否发 HTTP/2 RST 取决于 reqwest，【未验证】） | async；丢弃 stream 取消；无显式取消 API |
| 代理 | 默认启用：`system-proxy` 默认 feature（Windows/macOS 系统代理）+ `HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY`（含小写）；`Proxy` 可显式配置；`no_proxy()` 关闭 | 复用注入的 reqwest client；默认 `Client::new()` 带 reqwest 默认配置（含 system-proxy） | 仅显式 `with_proxy`；未注入 reqwest client，无法用系统代理/TLS 自定义（reqwest 默认仍可能读 env，但 crate 无配置入口；【推断】） |
| 证书/自定义 CA | `tls_certs_merge`/`tls_certs_only`、`Certificate`、`Identity`、`tls_backend_rustls`/`native`；默认 `rustls` + platform verifier；`SSL_CERT_FILE` 兼容性【未验证】 | 复用注入 reqwest client，可配根证书；未注入时无入口 | 无自定义 CA/证书入口；仅 `default-tls` 或 `rustls` feature 二选一；`with_proxy` 外无客户端定制 |
| 自动重试 | 无应用层重试；0.13 的 `ClientBuilder::retry` 文档默认仅重试协议 NACK | **默认 3 次**（429、5xx、connect；`insufficient_quota` 视为永久）；可用 `middleware` feature + `with_http_service` 自行组栈移除 | 无重试循环（源码未见 retry） |
| 错误类型 | 自己定义枚举，可精确映射 Python 可见类名与安全投影 | `OpenAIError { Reqwest, ApiError(ApiErrorResponse{status_code, api_error}), JSONDeserialize, StreamError, InvalidArgument, ... }`；错误显示含 provider `message`/`type`/`param`/`code`，需在应用层过滤 | `APIError { ReqwestError, CustomError{message} }`；非 2xx 只给 `"<status>: <raw body>"`；流内解析错误在 `chat_completion_stream` 被 `eprintln!` 后吞掉，`try_chat_completion_stream` 也只透传传输错误 |
| 维护/体量 | reqwest 0.13.5（2026-09-08）；依赖面小 | 0.43.0（2026-11-01）；MSRV 1.75；约 26k 行、261 文件；默认 feature `rustls` | 10.0.2（2026-10-03）；约 4.6k 行；MIT |
| 结论 | **推荐** | 不建议作为主封装；`byot` 为唯一较可行折中 | 不推荐 |

### 3.1 async-openai 0.43.0（已解包源码核实）

- 链接：https://crates.io/crates/async-openai/0.43.0 、https://docs.rs/async-openai/0.43.0 、https://github.com/64bit/async-openai 。
- 版本与特性：latest 0.43.0（2026-11-01）；MSRV 1.75；默认 feature `rustls`；`chat-completion` 启用聊天接口；`byot` 启用 `*_byot` 泛型方法；`middleware` 启用 tower 扩展；依赖含 `reqwest`、`eventsource-stream`、`tokio`、`futures` 等。
- 支持的事实：
  - `CreateChatCompletionRequest` 有 `tools`、`tool_choice`、`stream`、`stream_options`（含 `include_usage`）、`max_tokens`、`response_format`、`parallel_tool_calls`、`reasoning_effort` 等（`src/types/chat/chat_.rs`）；**没有** `thinking`/`thinking_budget`/`enable_thinking`/`extra_body` 等自由字段，也未发现 `#[serde(flatten)]` 扩展位（全仓搜索 `extra_body|thinking_budget|enable_thinking|thinking` 无命中）。非标准参数需 `byot` 或自定义类型。
  - 流式：`Chat::create_stream` 强制 `stream=true`，返回 `StreamResponse<CreateChatCompletionStreamResponse>`；chunk 有 `id`、`model`（String）、`choices: Vec<ChatChoiceStream>`、`usage: Option<CompletionUsage>`；`ChatCompletionStreamResponseDelta` 有 `content`、`tool_calls: Option<Vec<ChatCompletionMessageToolCallChunk>>`、`role`、`refusal`、`audio`；`ChatCompletionMessageToolCallChunk` 有 `index: u32`、可选 `id`/`type`/`function{name,arguments}`。无 `reasoning_content`。
  - 消息：`ChatCompletionRequestAssistantMessage` 有 `content: Option<...>`、`tool_calls: Option<Vec<ChatCompletionMessageToolCalls>>`、`name/refusal/audio/function_call`；**无 `reasoning_content`**。`ChatCompletionMessageToolCalls` 是 `type` 标记枚举（`function`/`custom`）。`ChatCompletionResponseMessage` 也无 `reasoning_content`。
  - SSE：`Client::post_stream` 用 `eventsource_stream::EventStream` 解析；`event.data == "[DONE]"` 结束；`eventsource-stream` 负责多行 `data` 合并、注释/字段解析。
  - 重试：`ReqwestExecutor::new` 固定套 `OpenAIRetryLayer::default()`（3 次）；`retry_request` 对 429、5xx、`reqwest::Error::is_connect()` 重试，429 响应体会被读取以区分 `insufficient_quota`；退避 `100ms * 2^attempt`（源码 `src/executor.rs:138-150`、`src/middleware/retry/openai.rs`）。`Client::with_http_client`/`Client::build` 只替换 reqwest client，**不会移除**该重试层；要无重试/自定义策略需 `middleware` feature 并 `with_http_service` 自行构造无重试或 `SimpleRetryPolicy::new(0)` 的栈。
  - 超时：`Client::with_config`/`new` 用 `reqwest::Client::new()`，无超时；注入自定义 reqwest client 可设。代理/证书随注入的 client。
  - base URL：`OpenAIConfig::api_base`（默认 `OPENAI_BASE_URL` 或 `https://api.openai.com/v1`），`Config::url` = `format!("{}{}", api_base, "/chat/completions")`；尾斜杠需调用方保证。
  - 错误：`OpenAIError` 如上；`ApiErrorResponse` 保留 status 与 `ApiError{message,type,param,code}`；应用必须自行做“只输出类名/安全文本”的投影。
  - 结论：工具/流式/用量/自定义 base URL 都有；但 `reasoning_content` 往返、无重试默认、超时默认、非标准参数四处需要绕过或自建；作为“SDK 替代”并不省事。若选用，建议只借其传输/SSE 与 `byot` 通道，仍自建完整状态机。

### 3.2 openai-api-rs 10.0.2（已解包源码核实）

- 链接：https://crates.io/crates/openai-api-rs/10.0.2 、https://docs.rs/openai-api-rs/10.0.2 、https://github.com/dongri/openai-api-rs 。
- 版本：latest 10.0.2（2026-10-03）；MIT；默认 feature `default-tls`，可选 `rustls`。
- 支持/缺口：
  - 非流式：`OpenAIClient::chat_completion(ChatCompletionRequest)`；`ChatCompletionRequest` 有 `tools`、`tool_choice`、`response_format`、`max_tokens` 等；响应 `ChatCompletionResponse.usage` 为非可选 `common::Usage`（若网关省略 usage 会反序列化失败，风险高于 Python SDK 的可选 usage）。
  - 流式：`chat_completion_stream(ChatCompletionStreamRequest)` → `Stream<Item = ChatCompletionStreamResponse>`，枚举只有 `Content(String)`、`Reasoning(String)`、`ToolCall(Vec<ToolCall>)`、`Done`。没有 `finish_reason`、usage、`model`、chunk id；`ChatCompletionStreamRequest` 无 `stream_options`；解析器优先 `tool_calls`，其次 `reasoning`/`reasoning_content`，最后 `content`，因此同一 chunk 只能产出一种；`[DONE]` → `Done`。解析失败 `eprintln!` 后跳过；传输错误在 `chat_completion_stream` 中也被吞掉并结束流；`try_chat_completion_stream` 可透传输错误，但仍无 HTTP 语义错误。
  - 工具调用分片：`ToolCall { id: String, r#type: String, function: ToolCallFunction{name: Option, arguments: Option} }`，无 `index`；流式 `tool_calls` 分片用 `serde_json::from_value::<ToolCall>` + `filter_map(...ok())` 解析。OpenAI 兼容流中后续分片通常只含 `index`+`function.arguments`，缺 `id`/`type` → 被丢弃，无法累积；即使保留也无法按 index 合并。
  - `reasoning_content`：非流式 `ChatCompletionMessageForResponse.reasoning_content` 可读（`#[serde(alias="reasoning")]`）；请求 `ChatCompletionMessage` 无该字段 → **不能回传**。流式 `Reasoning` 把 `"\\n"` 字面替换成换行，可能破坏正文。
  - base URL：`OpenAIClient::builder().with_endpoint(...)` 或 `OPENAI_API_BASE`，默认 `https://api.openai.com/v1`；无本仓 URL 安全校验。
  - 超时/代理/证书：`with_timeout(u64 秒)` 只设置 reqwest 总超时；`with_proxy` 显式代理；无自定义 CA/客户端注入入口；无重试。
  - 错误：`APIError::CustomError { message }` 对非 2xx 给 `"<status>: <原始响应体>"`；会带出 provider 正文，需要应用层过滤。
  - 结论：仅适合“非流式 + 简单文本”场景；本仓的流式工具、推理回传、用量、结束原因、取消/错误投影都不满足。

### 3.3 直接 reqwest 0.13.5 + SSE 解析（已核实文档与源码）

- 链接：https://crates.io/crates/reqwest/0.13.5 、https://docs.rs/reqwest/0.13.5/reqwest/struct.ClientBuilder.html 、https://docs.rs/reqwest/0.13.5/reqwest/struct.Proxy.html 。
- 版本/特性：latest 0.13.5（2026-09-08）；默认 features = `["default-tls", "charset", "http2", "system-proxy"]`，其中 `default-tls = ["rustls"]`；`json` 开启 `.json()`，`stream` 开启 `Response::bytes_stream()`（`stream` 为可选 feature，需要流式读取时必须显式加，或改用 `Response::chunk()` 循环——`chunk()` 不依赖 `stream` feature）。
- 超时：`timeout(Duration)` = 整请求总截止（连接开始到响应体结束；默认无超时）；`read_timeout(Duration)` = 每次读操作单独计时、成功后重置（默认无）；`connect_timeout` 单独设连接超时（默认无）。因此可组合为 `connect_timeout(45s)` + `read_timeout(45s)` 且不设总 `timeout`，以匹配 `httpx.Timeout(45.0)` 的流式语义；非流式若也要更严格的总截止，可另外设 `timeout(45s)`，但需确认与 Python 行为差异（【推断】Python 的 httpx 无总截止，只有四阶段；是否加总截止应按验收测试决定）。
- 代理：默认启用系统代理（`system-proxy` 默认 feature：Windows/macOS 系统代理）并读取 `HTTP_PROXY`/`http_proxy`、`HTTPS_PROXY`/`https_proxy`、`ALL_PROXY`/`all_proxy`（同时设置时 HTTP/HTTPS 优先）；显式 `proxy(Proxy)` 会关闭自动系统代理；`no_proxy()` 清空并关闭。与 httpx `trust_env=True` 的差异点：httpx 是否读取 Windows 系统代理、忽略哪些变量，本次【未验证】；Rust 侧可用 `Proxy::custom` 或环境变量策略对齐。
- TLS：`use_rustls_tls`/`tls_backend_rustls` 默认 rustls + platform verifier；`tls_certs_merge`/`tls_certs_only` 添加或替换根证书；`Identity` 客户端证书；`tls_danger_accept_invalid_certs` 等明确存在但不建议；`SSL_CERT_FILE`/`SSL_CERT_DIR` 兼容性【未验证】。
- 重定向：默认跟随、最多 10 次（文档）；与 SDK `follow_redirects=True` 基本一致。
- 重试：0.13 `ClientBuilder::retry` 文档称默认仅重试协议 NACK（不是 HTTP 429/5xx 的应用重试）；不使用即可保证业务语义“一次请求、失败即止”。若要完全关闭协议层重试，可查 `reqwest::retry::Builder` 配置（本次未核实具体关闭 API，标【未验证】）。
- 取消：`tokio::select!` 对 `send().await` 或 `bytes_stream().next()` 与取消信号竞争；丢弃响应流会关闭连接；`read_timeout` 防止挂死。需要在取消/错误路径显式 drop 流并记录状态。
- SSE：reqwest 不提供 SSE 解码，需自写或引 `eventsource-stream`。
  - `eventsource-stream 0.2.3`（https://crates.io/crates/eventsource-stream/0.2.3 ，2022-02-17 最后更新；async-openai 也用它）：纯解析器，输入任意 `Stream<Item=Result<Bytes,E>>`；按 SSE ABNF 处理 BOM/注释/字段/CRLF/CR/LF；多行 `data:` 以 `"\n"` 连接（其测试用例：`data: Hello,\ndata: world!\n\n` → `Hello,\nworld!`）；`Event { event, data, id, retry }`。无重连/重试。维护活跃度低，但接口小；若不放心可自写 ~60–100 行解码器并复用其测试用例。
  - `reqwest-eventsource 0.6.0`（2024-03-29）：依赖 `reqwest ^0.12`，与 reqwest 0.13.5 不兼容；且依赖 `futures-retry` 带重试/重连逻辑。**不推荐**。
- `[DONE]`：OpenAI SDK 在 `data` 以 `[DONE]` 开头时终止流（且不处理后续）；错误事件：解析 JSON 后若为映射且含 `error` 字段，抛 `APIError`（`_streaming.py:61-99`）；`event: error` 的 chat 流处理没有单独分支，最终看 JSON 内容。Rust 应等价实现，并额外兼容 `event: error` 在非 JSON 时的错误报告方式（需对齐测试）。

### 3.4 其他候选（未深度核实）

- `genai 0.7.7`（crates.io，2026-12-11）、`openai 1.1.1`（crates.io，2025-06-02）：仅核实版本号与存在；工具调用、流式、`reasoning_content`、自定义 base URL、超时/取消/代理/证书均【未验证】，不在本次推荐内。本项目模型层需求窄而明确，引入多 provider 抽象没有收益。

## 4. 需要自己实现的行为清单与主要风险

### 4.1 必须实现/对齐的行为

1. **配置层**：env 优先 → `QAGENT_CONFIG`/`~/.reasonix/config.json` 回退；键 `apiKey`/`model`/`baseUrl`/`base_url`；默认值与别名；`source` 字段；缺项错误文本；把解析出的 key 传给脱敏层（建议显式传参，不依赖进程全局 `setdefault` 副作用）。
2. **URL 校验与拼接**：scheme/hostname 白名单、字面回环判定、username/password/query/fragment 拒绝、端口合法性、`localhost`/`127.0.0.2`/IPv4-mapped IPv6 拒绝；错误文案逐字一致（`LLM_BASE_URL 须为无内嵌凭据的 HTTPS 或字面回环 IP HTTP 地址`、`LLM_BASE_URL 端口无效`）。拼接：base 补一个尾斜杠（保留已有路径与尾部斜杠去重）后追加 `chat/completions`，不要用会丢弃最后一段路径的简单 `join`。
3. **请求构造**：模型、`messages`（按现状顺序：system/user/tool 与 assistant 回传消息）、`tools`（JSON schema 原样透传）、`max_tokens`（主循环 8192、摘要 4096、probe 4096）、`tool_choice: "auto"`（仅 probe）、`response_format: {"type":"json_object"}`（仅摘要）、`stream: true` + `stream_options: {"include_usage": true}`（仅流式）、可选 extra body（pilot：`enable_thinking`/`thinking_budget`）。
4. **非流式响应解析**：`choices[0].message`、`usage` 可选、`finish_reason`、`tool_calls`；`content` 与 `reasoning_content` 的 `null`/缺失处理；`content` 为空时按现状处理（无工具 → 空回答；有工具 → assistant `content: ""`）。
5. **流式状态机**：按 §2.3 的 15 步实现；含 `index` 累加、`id`/`name`/`arguments` 分片拼接、预算检查、`finish_reason` 白名单、`id`/`name` 非空检查、usage 块与 `choices: []`、`model` 透出（pilot 审计用）。
6. **`reasoning_content` 回传**：assistant 消息在非 `None` 时携带；与 `tools` 同轮的所有后续请求都必须带；若某网关不认该字段，需验证是否被忽略/报 400（DeepSeek 明确带 tools 必须回传）。
7. **取消与关闭**：请求前/每个工具前/流内/流后检查；取消时关闭/丢弃流；返回 `cancelled`、保留已完成工具结果、不发布草稿；压缩阶段取消走 extractive。
8. **超时**：45s 连接/读空闲（核心）；pilot 可覆盖为 180s/连接 10s；不自动重试（429/5xx 也不重试）。
9. **错误投影**：`ValueError` 文案原样（流式预算/截断/缺 ID、probe 失败、摘要失败、URL/配置错误）；其他异常只输出类名；HTTP 错误保留 status/error code/type/`Retry-After` 供 pilot 诊断，但不进入报告；所有待展示/待落盘文本经 `clean`/`stream_preview` 脱敏。
10. **流式预览与事件**：`stream` 事件 50ms 节流、`content`/`reasoning` 预览、`pending_tools`；最终 `stream`（final）；`tokens`；`request`/`reasoning`/`tool`/`tool_start`/`tool_end` 等事件保持字段名与时机（这些由更上层驱动，模型层需提供内容/工具名/usage/模型 ID 等输入）。
11. **测试替身**：提供 `ModelClient` 级 trait/接口（非流式、流式、close），Fake 可实现并记录请求；pilot 的 create 包装（限速、extra_body、捕获 model、审计流）通过装饰器/钩子完成，不依赖猴子补丁。

### 4.2 主要风险（JSON / SSE / 分片 / 错误）

- **JSON 字段差异**：
  - `reasoning_content` 是非标准字段；部分网关用 `reasoning`（openai-api-rs 响应即同时 alias），DeepSeek 用 `reasoning_content`。需明确以 `reasoning_content` 为主，是否兼容 `reasoning` 需验收决定（当前 Python 只读 `reasoning_content`）。
  - `delta.tool_calls[]`：`index` 必填（Python 直接用 `part.index`）；`id`/`type` 常仅首片有；`function.name` 可能仅首片有；`function.arguments` 为空串或缺失；`choices[].delta.content` 可为 `null`；中间 chunk 的 `finish_reason` 可为 `null`；`usage` 仅末块、且该块 `choices` 为空。反序列化时不要 `deny_unknown_fields`，可选字段用 `Option` 并 `default`。
  - `tools` 定义须逐字保留（`additionalProperties:false`、`enum`、`pattern`、中文描述），不要重排/裁剪；`arguments` 保留原始字符串，不在客户端预解析（`json.loads` 在业务层做，失败进入工具错误载荷）。
  - `usage` 字段随 provider 不同（如 `prompt_cache_hit_tokens` 等额外字段）；Python `model_dump(exclude_none=True)` 会保留已知与 extra；Rust 建议用 `serde_json::Map`/`Value` 透传，避免丢字段。
  - 非流式响应的 `usage` 可缺失；不要像 openai-api-rs 那样设为必填。
  - 请求消息 `content` 始终是字符串（含 `""`），不要序列化为 `null` 或省略；`reasoning_content` 仅在需要回传时出现。
- **SSE 多行与分块**：
  - socket 分块可切断 UTF-8 多字节字符与任意行中间；必须先按字节/行缓冲再解码（或使用成熟解析器），勿逐 chunk `from_utf8` 后直接切行。
  - SSE 行尾可为 `\r\n`、`\r`、`\n`；空行才派发事件；多行 `data:` 用 `\n` 连接（OpenAI 通常单行 JSON，但网关可能多行）；注释行 `:` 忽略；`event`/`id`/`retry` 可忽略但不破坏解析；`data:` 后可选一个空格。
  - `[DONE]` 前缀判断：Python SDK 用 `startswith("[DONE]")`；严格等于亦可，需决定容错。
  - JSON 解析失败：Python SDK 抛 `JSONDecodeError`（非 `ValueError` 子类？`json.JSONDecodeError` 是 `ValueError` 子类！**注意**：`JSONDecodeError` 继承 `ValueError`，因此在 `run_research` 会展示原始解析错误文案，而不仅是类名——迁移时须确认这一错误映射，避免把 JSON 错误当普通类名）。【推断/需测试】Python 中 `json.JSONDecodeError` 确为 `ValueError` 子类；当前 `streamed_message` 未捕获，故会走 `str(exc)`。
  - 非 2xx：先读响应体再报错；错误体可能是 `{"error":{"message","type","param","code"}}`，也可能为空/HTML；只把状态与安全字段用于诊断，报告只用类名/安全文案。
  - 流中途错误：事件 `{"error": {...}}`（SDK 会抛 `APIError`，其类名 `APIError` 进入报告）；传输错误为 `APIConnectionError`/`APITimeoutError`；Rust 错误枚举应能映射到对应“可见名称”，否则报告失败项文本与旧实现不同。
- **tool call 分片**：
  - 同一 `index` 的 `id`/`name` 可能是分片或只首片给；按现状一律拼接（`+=`），不要覆盖；但需防网关在每片重复给完整 `id`（会拼成重复串——现状如此，属兼容风险，需用真实网关样例验证；本次无线上验证）。
  - 新 `index` 乱序/跳号：用 map 而非 Vec 下标；`arguments` 单条 >16000、条目数 >24 在增量中即时失败（不能等流结束）。
  - 工具缺 `id`/`name` → 流结束后 `模型工具调用缺少 ID 或名称`；`finish_reason` 缺失/`length`/`content_filter` → `模型输出未完整结束（截断或连接中断），草稿未发布`；不能把已收到的草稿发布。
- **错误映射**：
  - 区分“业务校验错误”（`ValueError`，文案可见）与“供应商/网络错误”（仅类名可见）。Rust 若把网络错误也映射成 `ValueError`，报告会泄露 URL/请求细节；若把业务错误映射成普通错误，报告会只剩类名，破坏现有测试期望。
  - 45s 读超时 → 应映射为 `APITimeoutError` 类名（Python SDK 由 httpx Timeout 转出）；连接失败 → `APIConnectionError`；HTTP 4xx/5xx → `BadRequestError`/`AuthenticationError`/`RateLimitError`/`InternalServerError` 等，或统一 `APIStatusError`（取决于状态码映射，Python SDK 有固定映射表；若验收断言类名需逐一核对 `_exceptions.py` 的映射函数）。
  - 错误文本不能带 API key；`clean` 已覆盖 `LLM_API_KEY` 原值与 `sk-` 模式，但如果错误信息含其他形式的凭据/URL query，需额外确认。
  - `Retry-After` 仅 pilot 诊断使用，不影响重试（不重试）。
- **超时语义**：不要用单一总 `timeout(45s)` 实现流式，否则长回答/慢网关会被切断，与 `httpx.Timeout(45.0)` 语义不同；同时非流式下 httpx 也非严格总截止。请按验收测试确定 `read_timeout` + `connect_timeout` 组合，并覆盖“每 40s 一个 chunk 的长流应继续、空闲 >45s 应超时”的合成测试。
- **代理/证书差异**：Python httpx `trust_env=True` 读取环境代理；SDK 默认 `follow_redirects=True`。reqwest 0.13 默认同时启用系统代理与 env 代理；若目标环境依赖 `SSL_CERT_FILE`、自定义 CA、或无系统代理但有 env 代理，需逐项实测（本次【未验证】）。
- **重试差异**：reqwest 0.13 的协议 NACK 重试与 HTTP 重试不同；若验收要求“任何情况下只发一次请求”，需确认如何关闭 `ClientBuilder::retry` 或接受协议层重试（【未验证】）。
- **依赖维护风险**：`eventsource-stream 0.2.3` 自 2022 年未更新；若使用需锁定版本并保留自写回退；`async-openai` 重试默认值随版本可能变化（本次仅核实 0.43.0），锁定版本。

### 4.3 本次未验证事项

- 真实 DeepSeek/本地网关的 SSE 字段与分片顺序（未发在线请求；仓库要求验收离线进行）；`reasoning_content` 是否在部分网关以 `reasoning` 返回。
- openai SDK 是否对所有错误状态使用上述具体子类名（仅核实类定义存在，未逐状态核对 `_make_status_error` 映射表）。
- reqwest 0.13 的 `SSL_CERT_FILE`/`SSL_CERT_DIR` 支持、`ClientBuilder::retry` 完全关闭方式、HTTP/2 RST on drop 行为。
- `genai`/`openai` crate 的详细能力。
- `url`、`tokio-util`、`thiserror`、`wiremock`/`axum` 等辅助 crate 版本（本文不锁定未核实版本）。

## 5. 若直接用 reqwest：最小依赖与模块边界（不写代码）

### 5.1 最小依赖（版本为本次核实的最新稳定版；未验证的辅助项另注明）

```toml
[dependencies]
reqwest = { version = "0.13.5", features = ["json", "stream"] }   # 默认含 rustls/system-proxy/http2/charset；stream 用于 bytes_stream
tokio = { version = "1.54.2", features = ["rt-multi-thread", "macros", "sync", "time"] }  # 若主程序已启用可复用
serde = { version = "1.0.230", features = ["derive"] }
serde_json = "1.0.157"
bytes = "1.12.2"              # bytes_stream / SSE 缓冲
futures-util = "0.3.34"       # StreamExt（或手写 poll）
# 可选：eventsource-stream = "0.2.3"（SSE 解析器；否则自写解析模块）
# URL 校验可引 url（版本【未验证】），或自写等价校验；取消信号可用 tokio::sync::watch/AtomicBool，或 tokio-util CancellationToken（版本【未验证】）
```

- 不引入 `async-openai`、`openai-api-rs`、`reqwest-eventsource`。
- 说明：`reqwest` 的 `json` feature 用于 `.json()`；如全部用 `serde_json::to_vec` + `.body()` 可去掉 `json`（但保留更省事）；`stream` 用于 `bytes_stream()`，也可仅用 `Response::chunk()` 循环而省去该 feature。默认 feature 保留 `system-proxy` 与 `rustls`；若要求完全可复现的代理/证书策略，再按验收显式配置 `Proxy` 与 TLS 根证书。
- dev-dependencies：本地回环 mock HTTP/SSE 服务（如 `wiremock` 或 `axum`，版本【未验证】），用于离线测试分片、错误体、取消、超时；不得把真实 API 作为默认测试。

### 5.2 模块边界建议（只描述职责，不写代码）

1. **`config`**：解析 env/配置文件、别名、默认值、来源；产出 `ModelConfig { base_url, model, api_key (secret), source }`；不发起网络。负责 `LLM_API_KEY` 值向脱敏层的传递（不依赖进程环境副作用）。
2. **`endpoint`（URL 校验与拼接）**：纯函数；逐条实现 §2.1 的 URL 规则与错误文案；输出规范化后的完整 `chat/completions` URL。测试表直接复制 `LoopbackGatewayTests` 的接受/拒绝列表并扩展边界（IPv6、端口、尾斜杠、路径含 `/v1`）。
3. **`wire`（serde 类型）**：请求/响应/流 chunk/usage/错误体；`content`/`reasoning_content` 明确建模；工具定义用 `serde_json::Value` 原样透传；可选字段用 `Option`；usage 用 `Value`/`Map` 保留未知字段；不要 `deny_unknown_fields`。类型命名可对齐现状：`ChatMessage`、`ToolCall`、`Usage`、`Chunk`、`ChunkDelta`、`ToolCallDelta`、`ApiErrorBody`。
4. **`sse`**：把 `Stream<Item=Result<Bytes, E>>` 解码为事件（data/event/id），处理跨 chunk 行缓冲、UTF-8、CRLF/CR/LF、注释、多行 data、`[DONE]`、错误事件；纯函数/纯状态机，独立单测（输入按任意 1–3 字节切分）。
5. **`transport`**：构造并持有 `reqwest::Client`：TLS 后端、代理、`connect_timeout`、`read_timeout`（及可选总 `timeout`）、默认头（`Authorization: Bearer`、`Content-Type: application/json`、流式 `Accept: text/event-stream`）；`send(request_json) -> Response`、`send_stream(request_json) -> ByteStream`；不重试；错误分类为传输/超时/HTTP 状态。
6. **`stream`**：流式状态机与预算；输入 chunk 事件流 + 取消信号 + 进度回调；输出组装后的 `AssistantMessage { content, reasoning_content, tool_calls, usage, model, finish_reason }`；负责 50ms 预览节流与最终 preview、`pending_tools`；负责关闭/丢弃流；负责 `模型工具请求超过预算`、`模型输出超过上下文预算`、`模型输出未完整结束（截断或连接中断），草稿未发布`、`模型工具调用缺少 ID 或名称`。
7. **`client`（trait）**：`create`（非流式）、`create_stream`（流式）、`close`；业务层 `run_research`/`probe_tools`/`compress_memory` 只依赖该 trait；Fake 实现可直接对齐现有测试中的请求记录与断言。
8. **`messages`**：根据历史与工具结果构造 `messages`；assistant 回传结构（含 `reasoning_content` 条件）；`tool` 消息；最终回答不追加；推理内容不落盘；摘要/probe 的专用请求。
9. **`error`**：内部错误枚举（配置/URL、传输、超时、HTTP 状态+错误体、SSE/JSON 解析、预算/截断/缺字段、取消）；提供“报告可见文本”投影（ValueError 文案 vs 类名）与“pilot 安全诊断”投影（status、error.code/type 白名单、Retry-After、关键词命中）。
10. **`redact`**：`clean` 与 `stream_preview` 的等价实现；接收当前 key；处理跨 chunk 密钥前缀、`sk-` 模式、控制字符；所有 emit/落盘/事件值先经此层（由上层负责，但模型层需保证不把原始 provider 错误体/推理内容传给落盘路径）。
11. **`pilot` 适配（可选、独立）**：超时覆盖（180s/connect 10s）、`extra_body` 思考参数、请求最小间隔、模型 ID 观察、流关闭审计、`safe_model_error`。不要把这些塞进核心 `client`，保持 45s/无重试默认值纯净。
12. **测试建议**：a) SSE 解码表驱动（含多行 data、注释、CRLF、跨 chunk UTF-8、`[DONE]`、错误事件）；b) 本地 mock 服务测试 429/5xx 不重试、超时、中途断流、取消关闭；c) 状态机测试用 `tests/test_tui.py` 的 chunk 序列（推理+分片工具参数+usage-only 块+finish）及 `tests/test_agent.py` 的回传/预算/错误文案断言；d) pilot 诊断投影单测（provider 正文不出现在输出）。

## 6. 参考链接

- 本仓：`src/qagent/agent.py`、`tests/test_agent.py`、`tests/test_tui.py`、`tests/test_expert_agent.py`、`tests/test_memory_agent.py`、`tests/test_cli.py`、`tests/test_episode_integration.py`、`tests/test_expert_paper_e2e.py`、`scripts/run_episode_pilot.py`、`pyproject.toml`。
- openai Python SDK 2.54.0（本机 `.venv/Lib/site-packages/openai/`）：`_base_client.py`、`_streaming.py`、`_models.py`、`_exceptions.py`、`types/chat/chat_completion.py`、`types/chat/chat_completion_chunk.py`；httpx 0.28.1 `Timeout` 实测。
- OpenAI 流式文档：https://developers.openai.com/api/docs/guides/streaming-responses （已访问；页面导航内容为主，SSE 细节以本机 SDK 源码为准）。
- DeepSeek Thinking Mode：https://api-docs.deepseek.com/guides/thinking_mode （`reasoning_content` 回传规则，已访问）。
- reqwest 0.13.5：https://crates.io/crates/reqwest/0.13.5 、https://docs.rs/reqwest/0.13.5/reqwest/struct.ClientBuilder.html 、https://docs.rs/reqwest/0.13.5/reqwest/struct.Proxy.html （超时/代理/TLS/重定向；已访问）。
- eventsource-stream 0.2.3：https://crates.io/crates/eventsource-stream/0.2.3 、https://docs.rs/eventsource-stream/0.2.3 （源码已解包核实多行 data 与事件字段）。
- reqwest-eventsource 0.6.0：https://crates.io/crates/reqwest-eventsource/0.6.0 （依赖 `reqwest ^0.12`，crates.io 依赖接口已核实）。
- async-openai 0.43.0：https://crates.io/crates/async-openai/0.43.0 、https://docs.rs/async-openai/0.43.0 、https://github.com/64bit/async-openai （源码已解包核实）。
- openai-api-rs 10.0.2：https://crates.io/crates/openai-api-rs/10.0.2 、https://docs.rs/openai-api-rs/10.0.2 、https://github.com/dongri/openai-api-rs （源码已解包核实）。
- crates.io 版本信息：`genai 0.7.7`（2026-12-11）、`openai 1.1.1`（2025-06-02）、`tokio 1.54.2`、`serde 1.0.230`、`serde_json 1.0.157`、`bytes 1.12.2`、`futures-util 0.3.34`；仅版本号核实，能力未核实。
