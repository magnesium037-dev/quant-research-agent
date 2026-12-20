# `rust/qagent-llm` 独立复审（qagent 模型层）

日期：2026-12-20。范围：`rust/qagent-llm`（配置/URL/请求/SSE/流式组装/非流式/脱敏/`probe_tools`/超时取消/错误投影）。只读复审：未改源码、tests、fixtures、MAP、原 Python，未 commit/push；`git status -- rust/qagent-llm` 为空。全部实验离线（loopback `127.0.0.1` + 合成配置/密钥，无真实模型、无真实凭据）；临时探针脚本在 `%TEMP%\qa-review-llm`，未入仓。

## 结论

**不支持按现状直接接线为唯一模型层；建议先修 P1 后再接。** 常规路径已经相当接近：配置优先级/默认值/别名、常见 URL 校验与端点拼接、请求 body 字节级一致、`clean`/`encoded`/`stream_preview`、常规 SSE 解码与工具分片、45s 连接/读空闲、无重试、流关闭/取消、`probe_tools` 正常路径均经独立复现通过。但录制/现有 golden 没覆盖的边界里存在多处**报告可见文本不同、错误类不同，甚至 run_research 状态不同（完成 vs partial）**的真实差异；另有 TLS 私有 CA 不可用、重定向策略偏离原 SDK、非流式 BOM/UTF-16 拒收、畸形 JSON 文案大面积不一致等生产风险。

基线复现（独立执行）：
- `cargo test --offline`：**43 passed**（30 lib + 1 golden + 12 loopback）。
- `python tests/differential.py`：**114/114 matched**，golden 69,342 字节，工作树未变（未“改录制变绿”）。
- 新增只读探针：URL 88 例 28 差异、URL 补充 32 例 3 差异；配置 33 例 8 真实差异（2 例为写法产物，另有 1 例默认 home 文件未落盘产物）；SSE 解码 208 例 36 差异（仅 9 个基础输入）；流式 100 例 17 差异；非流式 78 例 28 差异；畸形 JSON 70 例 30 差异；脱敏 29 例 **0 差异**；`probe_tools` 36 例 7 差异（1 例探针 stdin 空串产物）；原始 SSE 5 例 2 差异；BOM/UTF-16 3 例全差异；TLS 私有 CA 1 例差异；HTTP 代理/body 对比一致。

## 可信范围（独立验证通过）

| 面 | 结论 | 证据 |
| --- | --- | --- |
| `model_config` 常规 | 环境优先、文件补缺、`QAGENT_CONFIG`、`~/.reasonix/config.json`、`baseUrl`/`base_url`、别名、默认值、`source`、缺配置文案、非对象根 `AttributeError`、坏 JSON 忽略、`Path.home()` 失败 `RuntimeError` | 差分 11 例 + 追加 33 例；标准 home 文件与默认路径 `source` 逐字节一致；无 `USERPROFILE/HOMEPATH` 时 Python 也抛 `RuntimeError`，与 Rust 一致 |
| URL 常规 | HTTPS 或字面 `127.0.0.1`/`::1` HTTP；拒 `localhost`/`127.0.0.2`/映射 IPv6/内嵌凭据/query/fragment；非法端口文案；`/v1`、尾斜杠、IDN、默认端口、字面 `/../` 归一化、常见 IPv6 端点与 SDK 一致 | 差分 27 例 + 88/32 例探针；见 P1-5 的例外 |
| 请求 body | 非流式（tools/max_tokens/response_format）、压缩摘要（`response_format`+4096）、流式（`stream`+`stream_options`+tools）、`extra_body` 追加顺序、`probe_tools`（`tool_choice=auto`/4096/工具 schema）与 SDK 逐字节一致；`tools:None` 省略 | 差分 + `body` 模式按 SDK loopback 抓包对比：`compress`/`extra` 均 `py == rs`；`probe` 请求体逐字节一致 |
| 脱敏 | `clean`/`encoded`/`stream_preview`：密钥替换、`sk-` 规则、跨分片 holdback、控制字符、浮点（`-0.0`/`1e-5`/`1e16` 等）、大整数、非 ASCII、转义字符、重叠密钥 | 追加 29 例 **0 mismatch** |
| SSE 解码 | CR/LF/CRLF、注释、多行 data、空行派发、`[DONE*`、`id`/`retry`/NUL、跨字节分片、1/2/3 字节切分、常见非法 UTF-8 文案 | 208 例中仅 `id:`/`event:` 空值、`retry` 下划线/溢出 9 个基础输入有差异（见 P1-6） |
| 流式组装常规 | content/reasoning 累加、按 index/`None` 分片、交错工具、16000/24/160000 预算、50ms 节流、finish 白名单、最终 preview→tokens→缺 ID/名称、错误事件 `APIError`、JSON 错误、取消后再检查、各路径关闭流 | 差分 10 例 + 流式探针 100 例（17 差异集中在畸形 shape/`thread.*`/空 SSE 字段/NaN，见 P1-6/P1-7） |
| 非流式常规 | `usage.model_dump(exclude_none=True)` 字段顺序与 extras、`choices[0].message`、常见缺字段/空 choices/非对象 body 的异常类、400/401/403/404/409/422/429/500/502/418/204 映射、`Retry-After` 保留在内部诊断 | 差分 28 例 + 追加 78 例；常规响应/错误类全部一致 |
| 超时/取消/关闭/重试 | 默认 45s 连接/读空闲、无总截止、常量 `MAX_RETRIES=0`；loopback 读超时→`APITimeoutError`/`ReadTimeout`；连接拒绝→`APIConnectionError`；不自动重试；正常/截断/取消均关闭流；取消后保留已发事件 | 代码审阅 + 现有 loopback 12 项 + 原始 SSE/取消探针 |
| 代理 | 环境 `HTTP_PROXY`/`NO_PROXY` 生效：两者都走代理/都绕过；`REQUEST_METHOD`（CGI）时两者都忽略环境代理；reqwest 虽 `default-features=false`，`auto_sys_proxy` 仍读环境代理 | 本地代理探针实测；HTTPS CONNECT/代理认证/系统代理未测 |
| 错误投影 | `ValueError` 原文 vs 非 `ValueError` 类名；provider 正文不进入 `visible_text`；`Debug` 不打印密钥/正文 | 代码审阅 + 差分错误用例 |

## 发现（按影响排序；均可复现）

### P1-1 HTTPS 私有 CA / `SSL_CERT_FILE`：Python 可连，Rust 必失败（部署阻断）

- 复现：本地自签证书（SAN `IP:127.0.0.1`）起 TLS 服务，`LLM_BASE_URL=https://127.0.0.1:<port>/v1`；Python `agent.client_from_env()` + `SSL_CERT_FILE=cert.pem` → 成功返回 `hi`；Rust `client_from_env().create()` 无论是否设 `SSL_CERT_FILE` 均 `APIConnectionError`。
- 原因：`Cargo.toml` 用 `reqwest 0.12.28` 的 `rustls-tls`（= `rustls-tls-webpki-roots`），不读 `SSL_CERT_FILE`/`SSL_CERT_DIR`、无系统/自定义根入口；Python httpx 信任环境 `SSL_CERT_FILE`。本地/企业 HTTPS 网关、自签推理网关是 qagent 的常见形态（`scripts/run_episode_pilot.py` 即本地网关）。
- 定位：`Cargo.toml:20`、`src/transport.rs:155-167`。
- 建议：改 `rustls-tls-native-roots` 或显式加载 `SSL_CERT_FILE`/`SSL_CERT_DIR`；补自签 CA 正向 case；若决定不支持，必须让 `doctor`/文档明说并作为已知差异经用户确认。现有测试“TLS 编译但从未实测”不足以放行 HTTPS 生产默认。

### P1-2 重定向策略与 SDK 相反，真实 3xx 网关下失败

- 复现：loopback 返回 `301/302/307/308` + `Location: http://127.0.0.1:1/other`：Python SDK `follow_redirects=True` 跟随 → `APIConnectionError`；Rust `Policy::none()` → `APIStatusError`；`300` 两边都是 `APIStatusError`。若 `Location` 可达，Python 会成功而 Rust 失败（http→https、路径补斜杠、网关迁移都会触发）。
- 定位：`src/transport.rs:156-158`；`PORT-NOTES.md:135-136` 记为“deliberate hardening”，但 `DECISIONS.md` ADR-002 要求等价、失败原文；这是行为偏离，不是等价。
- 建议：按 SDK 跟随（限制次数、跨源剥离 Authorization、仅 2xx/3xx 策略与 Python 对齐），或由用户明确接受“遇 3xx 即失败”并写进已知差异；补 301/302/303/307/308 流式+非流式 case。

### P1-3 `pyjson::loads` 畸形 JSON 文案/位置大面积不一致（报告可见）

- 探针 70 个畸形/边界 JSON，**30 个不一致**；`JSONDecodeError` 是 `ValueError`，其 `str` 会原文进入 failures/工具错误载荷/报告。
- 典型（py → rs）：
  - `{` → `Expecting property name enclosed in double quotes: line 1 column 2 (char 1)` vs `... column 1 (char 0)`；
  - `[1` → `Expecting ',' delimiter: line 1 column 3 (char 2)` vs `Expecting value: line 1 column 2 (char 1)`；
  - `{"a":1` → `Expecting ',' delimiter: line 1 column 8 (char 7)` vs `Expecting property name ... column 7 (char 6)`；
  - `  ` → column 3 (char 2) vs column 2 (char 1)；`tru` → column 1 vs column 3；
  - `01`/`1.`/`1e` → Python `Extra data: line 1 column 2 (char 1)`，Rust `Expecting value...`；
  - `{"a":"<换行>"}` → Python line 1 column 8，Rust line 2 column 1；`"\x"`/`"\u12"`/`"\u12g4"` 位置或消息种类不同（`Invalid \uXXXX escape` vs `Invalid \escape`）；
  - `NaN`/`Infinity`/`-Infinity`/`[NaN]`/`{"a":NaN}`：CPython 默认接受，Rust 报 `JSONDecodeError`（`{"a":NaN}` py 后续 `TypeError`，rs `JSONDecodeError`）；
  - 孤立代理 `"\ud800"`/`"\udc00"`：CPython 接受，Rust `JSONDecodeError`；
  - 深度 2000 的数组：CPython 接受后走到 `AttributeError`，serde_json 默认深度 128 报 `maximum recursion depth exceeded... column 128`；
  - UTF-8 BOM `\ufeff{...}`：CPython 接受，Rust `JSONDecodeError`（见 P1-4）。
- 定位：`src/pyjson.rs:278-411`；`PORT-NOTES.md:137-143` 只说“exotic 可能不同”，实际截断、空白、`01`/`1.`、控制字符都是常见网关返回形态，且 streaming 的 `data: {` 同样受影响。
- 建议：对 CPython `json` 的常见错误状态做表驱动补齐（至少截断对象/数组、尾逗号、非法字面量起点、控制字符、`\u` 转义、空白 EOF、`Extra data`）；或引入兼容解码器；把 `NaN`/`BOM`/深度策略明确为支撑或拒绝，并补 case：`{`、`[1`、`{"a":1`、`  `、`tru`、`01`、`1.`、`{"a":"\n"}`、`{"a":"\u12"}`、`NaN`、`\ufeff{...}`、2000 层嵌套。

### P1-4 非流式 200 响应只按 UTF-8 有损解码：BOM/UTF-16 与错误体字符集差异

- 复现：同一合法响应体分别加 UTF-8 BOM、UTF-16LE BOM、UTF-16BE BOM：Python `response.json()`（`json.loads(bytes)` 自动探测编码）全部成功 `hi`；Rust `String::from_utf8_lossy` → `JSONDecodeError: Expecting value: line 1 column 1 (char 0)`（UTF-8 BOM 也失败，`serde_json` 不剥 BOM）。部分网关/审计代理会给响应加 BOM/转 UTF-16。
- 定位：`src/client.rs:220-222`（200 路径）、`src/transport.rs:245-266`；错误体 `from_utf8_lossy` 也不按 `Content-Type` charset 解码（Python `response.text` 会按 charset），会影响 `safe_diagnostic` 的 provider message 关键词/错误码提取。
- 建议：按字节探测 BOM/UTF-16（或转调支持 encoding 的解码），错误体按 `Content-Type` charset 解码后再做字符串投影；补 BOM/UTF-16/GBK 错误体 case。

### P1-5 非数组 `tool_calls`/畸形 `choices` 造成**错误类或 run_research 状态**不同

- 非流式响应 `message.tool_calls` 为 truthy 非数组：
  - `{"a":1}` → Python 迭代键 → `AttributeError`；`"abc"` → `AttributeError`；`5`/`true` → `TypeError`；Rust `parse_message` 只认数组 → 当空数组。
  - 在 `run_research` 中这会从“partial + failures=[AttributeError/TypeError]”变成“按无工具调用→`completed`（用 content 作答）”，不是仅文案差异。`probe_tools` 同样：dict/`"a"`/`1`/`true` → Python `KeyError`/`AttributeError`/`TypeError`，Rust 一律 `ValueError("模型未通过工具调用能力检查")`。
- 流式：`choices` 为 `5`/`true` → Python `TypeError`，Rust `AttributeError`；`choices` 为 `{"0":...}`/`{"a":1}` → Python `KeyError`，Rust `AttributeError`；`delta.tool_calls` 为 `5`/`true` → Python `TypeError`，Rust `AttributeError`。
- 非流式 `choices` 为 `{"0":{...}}` → Python `KeyError`，Rust `AttributeError`（`wire.rs:461-468` 的 `"0"` 特判与真实 dict 行为不符；JSON 里键只能是字符串，`choices[0]` 永远是 `KeyError: 0`）。
- 非字符串字段：`message.content` 为 `5/true/[]/{}`、`reasoning_content` 为 `5/[]`、`tool_call.id=5`、`arguments=5`、顶层 `model=5/true/[]`：Python 保留原值（driver 输出 `content:5`、`model:5` 等；`emit("reasoning")`/assistant 回传也会带原值），Rust 置 `None`/`""`。`usage` 嵌套非整型（`{"completion_tokens_details":{"reasoning_tokens":"2"}}`）Python 经 Pydantic 序列化为 `2`，Rust 保留 `"2"`。
- 定位：`src/wire.rs:386-552`、`src/wire.rs:678-779`、`src/probe.rs:28-59`。
- 建议：至少让 loop 层显式处理“truthy 非数组 tool_calls / 非字符串 content/reasoning/id/arguments/model”，对非数组 tool_calls 产出与 Python 同类的失败而不是静默完成；`probe_tools` 按 `len()`/下标/属性访问顺序模拟；`choices` 非数组按“下标/属性”规则映射（dict→KeyError、number/bool→TypeError、非空 str→AttributeError）；补 case 到差分与 golden。

### P1-6 SSE 空 `id:`/`event:`、`retry` 解析、事件名与惰性解码

- 解码器（208 例，36 差异，均在这几类）：
  - `id:`（空值）`\n\n`：Python `not self._last_event_id` 为真→不派发；Rust `last_event_id=Some("")` → 派发空事件。流中后果：`id:\n\n` + 合法事件 + `[DONE]`：Python 成功；Rust `JSONDecodeError: Expecting value: line 1 column 1 (char 0)`。`event:\n\n` 同理（Rust 派发 `data=""`）。
  - `retry: 1_000`：Python `int("1_000")=1000` → 派发空事件→`JSONDecodeError`；Rust 解析失败不派发→忽略后成功。`retry: 99999999999999999999`：Python 任意精度→派发→`JSONDecodeError`；Rust i64 溢出→忽略→成功。
  - 其它 `retry`（`100`/`+5`/`-3`/空/`bad`）与 id、注释、CR/CRLF、多行、NEL/VT/FF 等全部一致。
- 流中 `event: thread.*`：Python SDK 对 `thread.` 事件走 Assistants 特判（把 data 包成 `{"data":...,"event":...}` 再构造 chunk；仅 `event == "error"` 时抛 `APIError`），Rust 完全忽略 event 名：
  - `event: thread.message` + 合法 stop chunk + `[DONE]`：Python 包装后无 `choices`→被跳过→最终 `ValueError("模型输出未完整结束…")`；Rust 正常处理→成功返回 `x`。
  - `event: thread.error` + `data: {"error":{...}}`：Python 不抛 `APIError`（最终 incomplete）；Rust 抛 `APIError`。
  - `event: thread.message` + error 数据：Python incomplete；Rust `APIError`。
- 惰性解码差异：Python 按“成组（到空行）→逐行惰性解码→逐事件消费”；Rust `feed` 先解码整块所有行再返回事件：
  - `valid event + [DONE] + b"\xff\n\n"`：Python 在 `[DONE]` 停止、不触碰后文→**成功**；Rust `UnicodeDecodeError` 失败。
  - `valid event + b"data: {\xff}\n\n"`：两边都 `UnicodeDecodeError`（文案相同），但 Python 已发 1 条 `stream` preview 事件，Rust **0 条事件**（先失败，不处理同块早先事件）。
  - `valid event + b"\xff"`（无换行 EOF）：两边都会先处理事件再 EOF 解码失败，一致。
- 定位：`src/sse.rs:37-72,100-142`；`src/client.rs:281-299`。
- 建议：派发条件按 Python 的真值语义（空 id/event 不派发）；`retry` 支持 Python `int` 语义（下划线、任意精度或明确忽略）；`thread.*` 至少对齐 `event == "thread.*"` 包装；`feed` 改为返回逐事件或遇错前保留已产生事件（返回 `(Vec<SseEvent>, Option<ModelError>)` 或回调），避免丢失已到达事件；补上述 5 条流式 case 与 `id:`/`event:`/`retry: 1_000` 解码 case。

### P1-7 URL 校验/端点拼接的确定性差异（`endpoint.rs`）

- **端口规则**：CPython 3.12 `SplitResult.port` 要求 `port.isdigit() and port.isascii()`。Rust `parse_port` 先 trim 空白并接受 `+`、`-0`，导致 Python 报 `LLM_BASE_URL 端口无效` 的输入被 Rust 接受并静默改写：`http://[::1]: 80/v1`、`:  `/`: 80`、`http://[::1]:+80/v1`、`http://[::1]:-0/v1`（Rust 变 `:0`）、`https://api.example.org: 443/v1`、`:443 /v1`、`:+443/v1`。（`1_0`、`08`、`-1`、`65536` 等两边一致。）
- **不配平 IPv6 括号**：`https://::1]/v1`、`http://::1]/v1`：Python `urlsplit` 抛 `ValueError("Invalid IPv6 URL")`（原文可见）；Rust 返回 `LLM_BASE_URL 须为…`。
- **空白/控制字符**：`urlsplit` 只去首部 C0/空格、去任意 `\t\r\n`，尾部空格保留；随后 OpenAI/httpx 对原始 `base_url` 里的 `\t\r\n`/控制字符抛 `InvalidURL`（非 ValueError，报告显示 `InvalidURL`），首/尾空格则被编码进 endpoint。Rust 两端 trim 全部 C0/空格并全局删 `\t\r\n`，静默成功并发送干净端点。例：`LLM_BASE_URL="https://x/v1\n"` → Python `InvalidURL`，Rust `https://x/v1/chat/completions`；`" https://x/v1"` → Python endpoint `%20https://x/v1/chat/completions`（实际不可用），Rust 正常。
- **空 `?`/`#`**（PORT-NOTES 已列）：`https://x/v1?` → Python endpoint `https://x/v1?/chat/completions`；`https://x/v1#` → `.../chat/completions#`；Rust 丢弃。`https://x?` 同理。
- **百分号编码点段**：`.../v1/%2e%2e/x`、`%2E%2E`、`.%2e`：Python 保留；Rust `url::Url` 归一化为 `/x` 或 `/v2`。字面 `/v1/../v2` 两边一致（httpx 也归一化）。
- **空 userinfo**：`http://:@127.0.0.1/v1` 两边校验通过，Python endpoint 保留 `:@`，Rust 丢掉。
- **反斜杠**：`https://x\v1` Python 保留为路径字符，Rust 当分隔符转 `/v1`。
- 定位：`src/endpoint.rs:36-162,190-218`。
- 建议：`validate_base_url` 独立实现 Python 端口规则（仅 ASCII 数字、非空、0..65535）；不配平括号先抛 `ValueError("Invalid IPv6 URL")`；对 `\t\r\n`/控制字符/首尾空格按 httpx 行为报 `InvalidURL` 或保留原样，不做静默清洗；端点拼接保留 raw path（不做 `url::Url` 归一化），或明确列出与 SDK 的 URL 归一化差异并让用户确认。补 case：`:81 `、`:+80`、`:-0`、`https://::1]/v1`、`"https://x/v1\n"`、`" https://x/v1"`、`.../%2e%2e/x`、`http://:@127.0.0.1/v1`。

### P2-1 配置：空 `baseUrl` 不回退 `base_url`；非字符串值；home 细节

- **空 `baseUrl` 别名**：文件 `{"apiKey":"k","baseUrl":"","base_url":"https://alias.example/v1"}`：Python `baseUrl or base_url` → `https://alias.example/v1`；Rust `config_string("baseUrl")` 得 `Some("")` 后不再取 `base_url` → 回落默认 `https://api.deepseek.com`。`null`/缺失时两边都回退。定位：`src/config.rs:225-231`。
- **非字符串配置**（PORT-NOTES 已列，但确认结果）：`baseUrl:123` → Python `config ok`（base_url 123），`client_from_env` 抛 `AttributeError`；Rust 视为缺失→默认 DeepSeek。`apiKey:123/true/["k"]` → Python OpenAI 得到 `"123"`/`"True"`/`"['k']"` 并通过；Rust 报 `缺少模型配置: LLM_API_KEY`。`model:7` → Python `model=7`；Rust 默认 `deepseek-flash`。建议对非字符串按 Python 真值/原值保留，或明确拒绝为同一文案。
- **默认 home 的 `source` 字符串**：`USERPROFILE` 含正斜杠（如 `C:/Users/x`）时，Python `Path.home()` 输出反斜杠规范化路径，Rust 保留原正斜杠前缀（`C:/Users/x\.reasonix\config.json`）；文件读取相同，但 `doctor` 的配置来源文本不同。`USERPROFILE=""`（存在但为空）且无 `HOMEPATH` 时：Python `Path.home()` 成功（相对 cwd 的 `.reasonix/config.json`，读不到则默认），Rust 返回 `RuntimeError`。未见文件时 `USERPROFILE/HOMEPATH` 均缺失：两边同为 `RuntimeError`。定位：`src/config.rs:57-79,204-213`。
- 建议 case：空 `baseUrl`+`base_url`、`baseUrl:123`/`apiKey:123`/`model:7`、`USERPROFILE="X:/home"` 默认文件、`USERPROFILE=""`。

### P2-2 `run_research` 接线层的约束（crate 本身不实现 loop）

- 调用顺序：Python 是 `usage` 先（`getattr(response,"usage",None)` 后 `model_dump`）再 `response.choices[0]`；Rust 必须同样先 `usage_dump()` 再 `first_choice()`，否则同一畸形响应会得到不同异常类/顺序。
- 非流式 `ToolCall.function_present=false`（`function` 缺失/null/非对象）与 `id/name/arguments=None`：Python 在构造 assistant 回传消息时 `t.function.name` 会抛 `AttributeError`；Rust 类型允许 `None` 且 `to_assistant_value` 会写 `null`。loop 必须显式检查并产生同类失败，不能把 `function:null` 写回 messages（DeepSeek 带 tools 的下一轮会 400）。
- 非流式 `ToolCall.arguments` 为 `None`/非字符串：Python 后续 `tool.function.arguments[:16000]` 抛 `TypeError`/`json.loads` 抛 `TypeError`/`JSONDecodeError`；Rust loop 若直接 `as_deref().unwrap_or("")` 会变成不同状态。
- `probe_tools`：正常请求体/响应完全匹配；异常响应见 P1-5 与 `{` 的 JSON 位置差异。
- `close()`：Rust 为 no-op，Python `client.close()` 失败时的 `"模型连接关闭失败；研究结果已保留。"` 分支在 Rust 不可达（reqwest 池随 drop 释放）；通常无感，但无法复现该失败文案。
- 脱敏接线：Python `model_config()` 会把文件里的 key `os.environ.setdefault("LLM_API_KEY", ...)`，之后 `clean`/`stream_preview` 自动脱敏；Rust 不改进程环境，调用方必须用 `ModelConfig::redactor()` 或 `ClientOptions.redactor` 注入文件 key，否则文件 key 不脱敏。注意反例：环境 `LLM_API_KEY=""` + 文件 key 时，Python 因 env 已存在空值而不脱敏文件 key；Rust `ModelConfig::redactor()` 会脱敏（更安全，但属行为差异）。
- 事件：`emit("reasoning", ...)` 空串回退“本轮接口未返回推理内容。”；流式空 reasoning 为 `None`、非流式空串若被工具轮回传会保留 `""`（`assistant_context_message` 已正确处理）；`tokens` 无 usage 时发 `{}`，loop 不要因空对象跳过 `on_progress`。

### P2-3 取消/超时/传输细节

- **取消时序**：Python 只在“拿到下一 chunk 后”检查 `cancelled()`；Rust 在 `tokio::select!` 中等待 chunk 时即响应取消。服务器发完响应头后停发数据时：用户取消后 Python 可继续阻塞至 45s 读超时并报 `ReadTimeout`（而非 `cancelled`），Rust 立即返回 `cancelled` 并关闭流；响应头到达后 Rust 会先检查取消再读首块，Python 先拿到首块再检查。结果是取消延迟/极端场景错误类不同；TUI 体验上 Rust 更好但不等价。定位：`src/client.rs:268-285`。建议补“响应头已到、首块延迟、中途 cancel”的 case，并由用户确认可接受“及时取消”偏离。
- **写超时/pool 超时**：Python `httpx.Timeout(45.0)` 含 write/pool 45s；Rust 仅 connect + read idle（+可选 total）。服务器不读请求体时 Python 45s 后 `APITimeoutError`，Rust 可能长时间挂起。无实测，代码审阅。
- **请求头**：Rust 只发 `Authorization`/`Content-Type`/`Accept`；Python 还发 `User-Agent: OpenAI/Python 2.54.0`、`X-Stainless-*`、`Accept-Encoding: gzip, deflate`、`Connection`。若网关强制 UA/压缩协商，Rust 可能被拒或收到压缩体；而 Rust 因 `default-features=false` 未启 `gzip/deflate` 解码，也无 `Accept-Encoding`，对“不论请求头都压缩”的代理会得到 `JSONDecodeError`。属未测风险；若接线，建议启用 `gzip`/`deflate` 或明确禁用并测试。
- **SSL/连接错误粒度**：非流式非超时传输错误一律 `APIConnectionError`（与 Python 主要一致）；流中非超时错误一律 `RemoteProtocolError`，Python 对连接重置可能报 `ReadError` 等（PORT-NOTES 已列），报告可见类名可能不同。
- **`safe_diagnostic`**：`error.rs:196-203` 用 `replace('.', "")` 去掉所有点，pilot 用 `replace(".", "", 1)` 只去第一个点：`Retry-After: 1..2` → Rust 保留 `"1..2"`，Python `None`；`provider_message` 只取字符串，Python `str(...)` 对数字也生成 mentions；流式 `APIError` 的 error code/type 提取规则未与 pilot 逐项差分。无差分覆盖 `safe_diagnostic`；建议补单测/对拍。
- 重试：`max_retries=0` 与无自动重试已验证；协议层 NACK 行为未触发/未验证。

### P2-4 测试/录制盲区

- `tests/differential.py:740` 用 `completed.stdout.splitlines()`；驱动输出的 canonical 字符串若含未转义的 U+0085/`\x0b`/`\x0c`/`\x1c` 等字符，`str.splitlines()` 会切断 JSON 行并崩溃（我探针中 `sse` 含 `\xc2\x85` 即触发；改用 `split("\n")`）。同理 `golden.rs` 用 Rust `lines()` 不受影响，但差分脚本/NEL 类 SSE 数据易假失败；不是库行为错误，属测试工具脆弱点。
- golden 的 114 例没有覆盖：`probe_tools`、`safe_diagnostic`、错误响应体 charset、BOM/UTF-16、畸形 JSON 截断、端口/URL 空白与控制字符、SSE 空 id/event、`retry` 下划线/溢出、原始 SSE 惰性解码、`thread.*`、非数组 choices/tool_calls、非字符串 message 字段、空 `baseUrl` 别名、非字符串配置、私有 CA/TLS、重定向（差分仅 loopback 下未跟随 3xx 的现有 loopback 测试，但无 Python 跟随对照）、HTTPS 代理/代理认证、写超时、真实 45s 长流/重连。
- 现有 loopback 测试只证明 Rust 自身行为（如 `redirects_are_not_followed`），没有与 Python 同场景对拍，因此“测试绿”不能证明等价。

## 未覆盖（诚实边界）

- 未移植/未测：`run_research` 工具循环、`TOOLS`/`PAPER_TOOLS`/`episode_tools` 全量 schema、提示词与消息拼装、`compress_memory`、工具 dispatch/缓存/预算/引用/报告/记忆/`route_intent`/`validate`、`Store`；无端到端 research 运行（与 PORT-NOTES 一致）。
- 无真实 DeepSeek/本地 27B 网关：真实 `reasoning_content`、`usage` 扩展、工具分片顺序、供应商 400/429/5xx 正文、流式取消/长回答（>45s 空闲、50ms 预览节流在真实时钟下的抖动）均未验证。
- TLS/代理：仅自签 CA 失败场景与本地 HTTP 代理/NO_PROXY/CGI 做了实测；公网 CA、HTTPS CONNECT 代理、代理认证、SOCKS、系统代理、证书吊销、HTTP/2/ALPN、压缩协商、IPv6 实际连接未测。Linux/macOS 构建与 `Path.home()` 差异未测。
- 大体积/极端输入（>4MiB 错误体、超长 content/工具参数边界）只有单测级验证；非 UTF-8 响应体 charset、UTF-16 SSE、嵌套深度/超大 JSON 的完整行为未穷举。
- 未对 `qagent-agent`/`rust/app` 的现有接线做运行级联调（MAP 显示 `ask/chat/doctor` 已由 app/agent 路径接入，是否使用本 crate 需接线方确认）；本复审只针对 `qagent-llm` 库行为及其 loop 接口需求。

## 建议接线结论与顺序

1. **先修 P1-1（CA/`SSL_CERT_FILE`）与 P1-2（重定向，或取得用户明确接受）**——这是本地/HTTPS 网关能否工作的分水岭。
2. **修 P1-4（BOM/UTF-16/错误体 charset）、P1-5（非数组 tool_calls/choices/非字符串字段，尤其非数组 tool_calls 在 loop 中不得静默变 completed）、P1-3（先补常见截断/空白/字面量/转义 JSON 文案）**；均为小到中等改动且可 table-driven 加 case。
3. **修 P2-1（空 `baseUrl` 回退别名、非字符串配置）与 P1-7 端口/空白/括号规则**；P1-6 SSE 的 `id:`/`event:` 派发与 `retry` 可先修，`thread.*`/惰性解码至少文档化。
4. **P2-2 写进接线契约**：loop 必须按 Python 顺序处理 usage→choices、显式处理 `function_present=false`/None 字段、使用 `ModelConfig::redactor()`、保留 `tokens {}` 事件；补 `qagent-agent` 与本 crate 的集成测试（FakeClient + loopback）。
5. 在以上完成前，若必须临时接线：只允许经用户同意的、带“已知差异清单”的灰度路径，**不要**把 `ask/chat/doctor` 的默认生产链路切到未修 P1 的 `qagent-llm`；`doctor --online`/本地 HTTPS 网关尤其先验证 CA 与重定向。

### 建议新增的差分/集成 case（优先级从高到低）

1. TLS 自签 CA：`SSL_CERT_FILE` 正向；`https://127.0.0.1:<port>/v1`（非流式+流式）。
2. 重定向：301/302/303/307/308（非流式+流式），`Location` 可达/不可达、同源/跨源（检查 Authorization 处理）。
3. 非流式响应体：UTF-8 BOM、UTF-16LE/BE BOM；错误体 GBK/带 charset。
4. 畸形 JSON：`{`、`[1`、`{"a":1`、`  `、`tru`、`01`、`1.`、`1e`、`{"a":"\n"}`、`{"a":"\u12"}`、`{"a":"\ud800"}`、`{"a":NaN}`、`\ufeff{...}`、2000 层嵌套（含非流式与 SSE `data:`）。
5. 非数组/畸形容器：`choices` 为 `5`/`true`/`{}`/`{"0":{...}}`/`"abc"`；`message.tool_calls` 为 `{}`/`"abc"`/`5`/`true`；`delta.tool_calls` 为 `5`/`true`；`probe_tools` 同样 4 类。
6. 非字符串 message 字段：`content`/`reasoning_content`/`id`/`arguments`/`model` 为 `5`/`true`/`[]`；`usage` 嵌套字符串数字。
7. SSE：`id:\n\n`、`event:\n\n`、`retry: 1_000`、`retry: 99999999999999999999`（解码与流式两层）；`event: thread.message`/`thread.error`+error+choices；`valid event + [DONE] + b"\xff\n\n"`；`valid event + b"data: {\xff}\n\n"`；`data: NaN`/chunk 含 `NaN`/`Infinity`。
8. URL/端口：`http://[::1]: 80/v1`、`:  `、`: 443`、`:443 `、`:+443`、`:1_0`、`:08`、`:0`、`:65536`；`https://::1]/v1`、`http://::1]/v1`；`"https://x/v1\n"`、`"https://x/v1 "`、`" https://x/v1"`、中间 `\t`；`https://x/v1?`、`#`、`?#`；`/v1/%2e%2e/x`、`/v1/../v2`；`http://:@127.0.0.1/v1`。
9. 配置：空 `baseUrl`+`base_url`、`baseUrl:null`、`baseUrl:123`、`apiKey:123/true/[]`、`model:7`；`USERPROFILE` 正斜杠默认 home 的 `source`；`USERPROFILE=""`。
10. 取消/超时：响应头已到但首块延迟（含 45s 级）中途 cancel；`Retry-After: 1..2` 的 `safe_diagnostic`；写超时/服务端不读 body（可先文档化）。
11. loop 集成：Fake/loopback 下“工具轮 assistant 回传 reasoning_content/content:""”、“缺 function 的 tool_call”、“非数组 tool_calls 状态必须 partial”、“usage 先于 choices 的异常顺序”、“空 tokens 事件”。
12. 测试工具：`differential.py` 输出按 `"\n"` 切行；给 `probe_tools`/`safe_diagnostic` 增加可直接对拍的 driver op。

## 复现入口

```powershell
cd rust\qagent-llm
cargo test --offline
cargo fmt --all -- --check
cargo clippy --offline --all-targets -- -D warnings

cd ..\..
$env:NO_PROXY = "127.0.0.1,localhost"
.venv\Scripts\python.exe rust\qagent-llm\tests\differential.py   # 本次复现 114/114
```

本次新增探针均为只读脚本（`%TEMP%\qa-review-llm\probe1.py`…`probe6.py`、`rprobe` 临时 crate），不写仓库、不改录制；其 case 输入与期望差异已在上文逐条列出。golden 未重写（工作树 `rust/qagent-llm` 无改动）。唯一落盘文件为本 `REVIEW.md`。
