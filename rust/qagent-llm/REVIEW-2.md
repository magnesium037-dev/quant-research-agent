# `rust/qagent-llm` 第二轮独立复审（REVIEW-2）

日期：2026-12-21。范围：`rust/qagent-llm`（第一轮 REVIEW P1/P2 修复后的工作树，HEAD `3d6fc25`），核对 P1/P2 是否真修，并独立寻找新差异。只读复审：未改源码、tests、fixtures、golden、MAP、原 Python、`qagent-agent`/`rust/app`，未 commit/push；唯一写入文件为本 `REVIEW-2.md`。全部实验离线（loopback `127.0.0.1` + 合成配置/密钥/自签 CA，无真实模型、无真实凭据）；临时探针在 `%TEMP%\qa-review-llm`（`probe7.py`…`probe11.py`、扩展的 `rprobe`、`fuzz1/2.py`、`depth*.py`），未入仓。

## 结论

**第一轮 P1/P2 的主体已经真修，常规 DeepSeek/OpenAI 兼容网关路径与第一轮相比明显收敛；但仍不能按“与 Python 完全等价”放行，也不建议在未做守卫/已知差异确认前把它当作唯一生产模型层。**

- 基线独立复现：`cargo test --offline` **60 passed**（42 lib + 1 golden + 13 loopback + 4 TLS）；`cargo fmt -- --check`、`cargo clippy --offline --all-targets -- -D warnings` 干净；`tests/differential.py` **368/368 matched**，golden 260,829 字节，运行前后 SHA-256 均为 `8F7C9269…AB21FC7`（未改录制；差分脚本确实重写了同字节内容，工作树 `git status -- rust/qagent-llm` 为空）。
- 第一轮 P1-1（私有 CA/`SSL_CERT_FILE`）、P1-2（重定向跟随）、P1-3（常见畸形 JSON 文案）、P1-4（BOM/UTF-16/字符集）、P1-5（非数组 `tool_calls`/`choices`/非字符串字段）、P1-6（空 `id:`/`event:`、`retry` 下划线/大数、`thread.*`、惰性解码）、P1-7（端口/括号/空白/编码/点段）与 P2-1（空 `baseUrl` 回退、非字符串配置、home）在独立探针中均有实测通过项；查看 `REVIEW.md` 的 P1 与 P2-1 具体用例，除下文列出的残余外已不可复现。
- 但独立探针仍找到 **1 个进程级崩溃（N-P1-1）** 与一批新/残余差异：工具调用 `index` 键语义、SSE/JSON 多字节坏 UTF-8 与 UTF-16/32 截断文案、重定向 5 个边界、`NO_PROXY` 3 种语义、TLS `SSL_CERT_DIR` 哈希目录、raw deflate、usage 令牌类型、Unicode `retry`、IDN 主机、`close()` 后可复用、错误诊断嵌套结构、配置 `source` 归一化等。详见下文。
- 注意：`qagent-agent` 当前**已经接线**（`rust/qagent-agent/src/loop_.rs` 使用 `qagent_llm::{client_from_env, streamed_request, probe_tools, …}`），所以问题不是“要不要新接”，而是“是否保留当前默认接线”。本复审在接线点观察到 4 个需由 `qagent-agent` 复审/修复的集成差异（事件缓冲、`clean` 错误被吞、非字符串 `model` 被字符串化、`close()` 契约），见“接线契约”。

### 新差异摘要（按影响排序）

| ID | 级别 | 面 | 一句话 | 独立复现数 |
| --- | --- | --- | --- | --- |
| N-P1-1 | P1（崩溃） | JSON 深嵌套 | 深对象响应在 1 MiB 栈调用线程上 `stack overflow` abort（driver 约 1705 层起；2 MiB 线程可到 2997 层）；Python 正常返回 `TypeError`/`RecursionError` | 4 条路径（nonstream / stream / config / 额外字段） |
| N-P2-1 | P2（建议按 P1） | 流式工具分片 | `delta.tool_calls[].index` 的 Python 键语义未复现：非整数/字符串/布尔/浮点/大整数被折成 `None` 或反向拆开，合并出错误工具调用/参数 | 13 组流式对拍 |
| N-P2-2 | P2 | SSE/JSON 坏字节 | 多字节 UTF-8 非法续字节：Python `bytes in position 6-7`，Rust 只有单字节 `byte 0xe2 in position 6`；UTF-16/32 截断文案的 codec 名与位置也不同（均 `UnicodeDecodeError`，但 `visible` 原文进报告） | SSE fuzz 32/240；JSON fuzz 5/394 |
| N-P2-3 | P2 | 重定向 | 非 ASCII `Location`、`%2e%2e` 点段、`Location: http:/final`、带 userinfo 的 `Location`、反斜杠 `Location` 与 Python/httpx 不一致（含 Basic 认证头差异） | 30 个重定向场景中 5 个 |
| N-P2-4 | P2 | 代理 | `NO_PROXY` 的 `host:port`、CIDR、`*` 三种语义与 httpx 相反（其余 HTTP/HTTPS CONNECT/ALL_PROXY 一致） | 10 个代理场景中 3 个 |
| N-P2-5 | P2 | 流式/非流式 tokens | `usage` 的 `true/false/1.0/-0.0/"1.0"` 以及“整体校验失败回退”时 Python 的 Pydantic 强制/回退与 Rust 的逐字段 ASCII 解析不同；`tokens` 事件/usage 报告值不同 | 非流式 8、流式 6 |
| N-P2-6 | P2（P1-6 残余） | SSE `retry` | `retry: ١٢`、`１２`、`\u00a05` 等 Python `int()` 接受但 Rust 忽略；仅 `retry` 的事件会派发并导致流 `JSONDecodeError` vs Rust 成功 | 10 基础输入 × 3 分片 |
| N-P2-7 | P2 | 主机名/IDN | 全角 `ＡＢＣ.com`、`☃.net`、主机内 BOM/ZWSP、反斜杠+中文主机：Python `InvalidURL`，Rust 经 `url` crate 的 UTS-46/清洗后接受 | 528 URL 例中 5 + 配置 1 |
| N-P2-8 | P2（第一轮遗留） | TLS | `SSL_CERT_DIR=<有 OpenSSL 哈希的目录>`：Python 成功，Rust fail-closed；`SSL_CERT_FILE=<目录>` Python `PermissionError` vs Rust `FileNotFoundError` | 15 个 TLS 场景中 2 |
| N-P2-9 | P2/P3 | 压缩 | 服务端返回 raw deflate（RFC1951 无 zlib 头）：Python httpx 成功，Rust `APIConnectionError`；gzip/zlib/错误体 gzip 一致 | 1/5 压缩场景 |
| N-P2-10 | P2/P3 | 取消/关闭 | 响应头已到、无后续数据时取消：Python 阻塞到读超时 `ReadTimeout`，Rust 约 150 ms `KeyboardInterrupt`（已知设计偏离）；`close()` 后再次调用 Python `APIConnectionError`，Rust 仍成功 | 各 1 |
| N-P3-1 | P3 | 错误投影 | 嵌套 `{"error":{"error":{…}}}` 的 `safe_model_error` 下钻与 Rust 不同；`Retry-After: ²`（0xB2）Python `isdigit` 为真、Rust 为 null；`error.code/type` 为 list 时 Python pilot 的 `safe_model_error` 会抛 `TypeError` | 7 个非流式 + 6 个流式 |
| N-P3-2 | P3 | 配置 | `USERPROFILE`/home 含 `.` 或重复分隔符时 `source` 字符串不归一化；`baseUrl` 为 list/dict 时 Python `TypeError` vs Rust `AttributeError` | 49 个配置例中 5（含 N-P2-7） |
| N-P3-3 | P3（接线） | 非字符串 `model` | Python `streamed_message(client, 7)` 发 `"model":7`；Rust 请求类型是 `String`，`qagent-agent` 用 `py_str` 变成 `"7"` | 1 个真实 loopback body |

## 基线验证

```powershell
cd rust\qagent-llm
cargo test --offline        # 42 lib + 1 golden + 13 loopback + 4 TLS = 60 passed
cargo fmt --all -- --check  # clean
cargo clippy --offline --all-targets -- -D warnings  # clean
cd ..\..
.venv\Scripts\python.exe rust\qagent-llm\tests\differential.py  # 368/368 matched; golden 260829 bytes
```

差分脚本 `main()` 会删除 `HTTP_PROXY/HTTPS_PROXY/ALL_PROXY/NO_PROXY`（不区分大小写），且 loopback 的 `py_stream/py_nonstream/py_probe` 在 `patch.dict(..., clear=True)` 里显式放 `NO_PROXY=127.0.0.1,localhost`。本机还发现：仅删除环境变量后，Windows 注册表代理仍会被 `urllib.request.getproxies()` 返回 `http://127.0.0.1:7890`；纯 loopback 的 Python 探针必须同时显式设置安全的 `NO_PROXY/no_proxy`（或 `trust_env=False`），否则会出现“客户端构造 `InvalidURL`”或“loopback 请求被送去系统代理”的假失败。第一轮残留的 `[::1]` 问题属于这一类测试隔离，不是客户端行为。

## 第一轮 P1/P2 复核结果

| 第一轮项 | 复核结论 | 独立证据 |
| --- | --- | --- |
| P1-1 私有 CA / `SSL_CERT_FILE` | **已修**（常规正向/负向） | 自签 CA 的 TLS loopback：`SSL_CERT_FILE=<ca>` 时 `create` 与 `stream` 均成功；缺失 `FileNotFoundError`、非法/空 `SSLError`、空环境变量回退、无 CA `APIConnectionError` 均与 Python 同类；`SSL_CERT_DIR` 残余见 N-P2-8 |
| P1-2 重定向跟随 | **已修**（主语义） | 301/302/303/307/308 同源：方法/body/Authorization 与 Python 一致；302/307 跨源剥离 Authorization；各状态码的 GET 化、请求体丢弃/保留一致；20 跳循环两边都在第 21 个 3xx 报 `APIConnectionError`；流式 302 跟随一致；300/304/305/306、无 Location、非法 Location、相对/协议相对/仅 query/片段/空格/大写 scheme/末尾空格/带 query 均一致；边界 5 项见 N-P2-3 |
| P1-3 畸形 JSON 文案 | **已修（常见/ASCII）** | 新增 75 条截断/尾逗号/非法转义/控制字符/`01`/`1.`/`NaN`/`Infinity`/BOM/孤立代理/尾随数据等 + 394 条随机畸形 fuzz：除 N-P2-2 的编码错误外全部与原 Python 逐字节一致；`RecursionError` 深度数组边界 2000/3000 一致 |
| P1-4 BOM/UTF-16 与错误体字符集 | **已修（解码与字符集）** | UTF-8 BOM、UTF-16LE/BE BOM、UTF-32LE BOM、无 BOM UTF-16LE/BE 均成功；19 个错误体字符集用例（GBK/GB2312/GB18030/Big5/UTF-8/BOM/UTF-16LE/BE/无 BOM/latin-1/未知/大小写/引号/空格/双 charset/无 charset/text-plain/空）`safe` 诊断全部一致；截断与坏 UTF-8 文案残余见 N-P2-2 |
| P1-5 非数组 `tool_calls`/`choices`/非字符串字段 | **已修（访问语义）** | 非流式 20+ 种 `choices`/`message` 形状、`tool_calls` dict/str/int/bool/list、非字符串 `content`/`reasoning_content`/`id`/`name`/`arguments`/`model` 类与值均一致；流式 `delta`/`choices`/`tool_calls` 非数组、`part` 形状、`probe_tools` 49 例全部一致；残余的 `index` 键（N-P2-1）与 usage 类型（N-P2-5）是新增细节 |
| P1-6 SSE 空 id/event、`retry`、`thread.*`、惰性解码 | **已修（原列项）** | 旧 208 例 + 新 420 例：`id:`/`event:` 空值、`retry: 1_000`/大数/`+5`/`-3`/坏值、`id` 保留、CR/LF/CRLF、注释、多行 data、NEL/VT、`thread.message`/`thread.error`/`event: error`、`valid+[DONE]+坏字节`、`valid+坏行`、`valid+EOF 坏字节`、`retry` 大整数均一致；残余见 N-P2-6/N-P2-2 |
| P1-7 URL 端口/括号/空白/编码/点段 | **已修（原列项）** | 旧 88+32、新 213 URL 例：`: 80`/`:  ` /`: 443`/`: 80`/`:1_0`/`:08`/`:0`/`:65536`/`:  `、不配平括号、控制字符、首尾空格、空 `?`/`#`、`%2e%2e` 保留、`..` 归一化、`:@`、反斜杠、`host:port`、IPvFuture、用户信息等均一致；残余 IDN 见 N-P2-7 |
| P2-1 配置（空 `baseUrl`、非字符串、home） | **已修（主要）** | 空/`null` `baseUrl` 回退 `base_url`；`baseUrl:123/true` → `AttributeError`；`apiKey:123/true/["k"]/{"a":1}` → `"123"/"True"/"['k']"/"{'a': 1}"`；`model:7/true` 保留、list/dict `TypeError`；`USERPROFILE` 正斜杠/尾斜杠、`USERPROFILE=""`、`HOMEDRIVE+HOMEPATH`、无 home → `RuntimeError` 一致；残余 N-P3-2 |
| P2-2 `run_research` 接线契约 | **类型与辅助已补，但接线仍需注意事项** | `ToolCall`/`ResponseMessage` 保留 raw 值与 `function_present`；`loop_tool_calls`/`probe_call`/`assistant_context_message`/`first_choice` 类与值对拍一致；`qagent-agent` 已适配但存在事件缓冲/`clean` 吞错等接线差异（见下） |
| P2-3 取消/超时/传输 | **部分修复，部分残留** | `Retry-After: 1..2` 已修（`replacen('.', "", 1)`）；`safe` 嵌套/`²` 残余；写超时/pool 超时仍无；取消语义仍是“及时取消”偏离（实测见 N-P2-10）；请求头仍缺 UA/X-Stainless；raw deflate 残余 |
| P2-4 测试盲区 | **部分改善** | `differential.py` 改 `split("\n")`，368 例覆盖扩大；但仍无对象深度、无新差异中的大部分边界；现有 golden 全绿不能证明等价（见建议 case） |

## 新差异（按影响排序，均可复现）

### N-P1-1 深嵌套对象响应导致进程栈溢出（abort），Python 正常返回 `TypeError`/`RecursionError`

- 复现（driver = `llm-driver.exe`，主线程 1 MiB 栈）：

  ```python
  body = '{"a":' * 1705 + '1' + '}' * 1705
  # op=nonstream, status=200, body_text=body
  ```

  结果：Rust 进程退出码 `3221225725`（`0xC00000FD`），stderr `thread 'main' … has overflowed its stack`；Python `json.loads` 接受，`response.choices` 走 `TypeError`（1705–2997 层；2997 层 Python 已是 `RecursionError`）。同一输入在 `stream`（`data: <deep>\n\n`）、`config`（`QAGENT_CONFIG` 深对象文件）、以及合法非流式响应的额外顶层字段里都能触发 abort。
- 阈值与栈：`rprobe deep` 直接测量（`src/pyjson.rs` 的 16 MiB worker 内解析后，把 `Value` 交回调用线程再 drop）：1 MiB 线程在 1720 层仍可、2000 层起崩（driver 因调用栈更深约 1705 层起崩）；2 MiB 线程到 2997 层可正常完成；4/8 MiB 同样通过。`qagent-agent` 的 `run_research` 用 `std::thread::scope` 默认线程（Rust 默认 2 MiB）跑私有 runtime，可能躲过默认路径，但 `llm-driver`、任何主线程/小栈调用方、以及更深的调用链仍会崩；栈溢出是 abort，`catch_unwind` 也接不住。
- 原因：`src/pyjson.rs:683` 的 `MAX_JSON_DEPTH = 2997` 与 `:1047-1091` 的 16 MiB worker 只保护了**解析**；解析出的 `serde_json::Value` 是递归 drop 的，`op_nonstream`/`stream`/`model_config` 在调用线程释放（`ChatResponse`、`Value`、`Map`）时超栈。对象每层 drop 帧比数组大，所以数组 3000 层通过、对象 1705 层崩（现有差分只有 `'['*2000`/`'['*3000`，正好漏掉对象）。
- 建议：让深 `Value` 的释放也发生在 16 MiB worker 内（在 worker 里完成校验/转换/序列化并 drop，或给 `Value` 包一层迭代式 drop）；或显式把对象深度限制到调用线安全阈值并在文档/已知差异中声明（但那会与 Python 1000–2997 不一致）。必须补 `{"a":`×N 的 nonstream/stream/config case 到差分与 golden（`N=1700` 在司机上会直接 abort，需先修再入 golden，否则 CI 崩）。
- 证据：`%TEMP%\qa-review-llm\depth1.py`…`depth5.py`、`probe9.py depth`。

### N-P2-1 流式 `tool_calls[].index` 的键语义与 Python 不一致（会合并/拆错工具调用）

- 复现（一个 chunk 内两个 part，Python 与 Rust 的 `pending_tools`/最终工具列表不同）：

  | 输入 parts（`index` 省略/取值） | Python 结果 | Rust 结果 |
  | --- | --- | --- |
  | 无 `index` + `index:"0"` | 2 个工具 `a/fa`、`b/fb` | 1 个 `ab/fafb/{}{}` |
  | `index:0` + `index:"0"` | 1 个（Pydantic 把 `"0"` 校验成 `0`，同键） | 2 个 |
  | `index:1` + `index:true` | 1 个（`True == 1`） | 2 个 |
  | `index:1` + `index:1.0` | 1 个（`1.0 == 1`） | 2 个 |
  | 无 `index` + `index:0.5` | 2 个 | 1 个 |
  | `2**70` + 无 `index` | 2 个 | 1 个 |
  | `"0"` + 无 `index` | 2 个 | 1 个 |
  | `"01"` / `" 1 "` + `1` | 1 个（整列校验通过时被 Pydantic 转 int） | 2 个 |

  另：整列里若某一项校验失败（如 `id:5`），Pydantic 会放弃整列强转，`"0"` 保留为字符串键——Rust 仍是 `None` 键。预算 `len(tools)` 也随之不同（24/25 工具、Unicode 参数长度等边界受影响）。
- 原因：`src/wire.rs:1005-1028` 的 `parse_tool_delta` 只把 JSON number 的 `as_i64()` 当 index，其余（bool/float/str/大整数/NaN/缺失）一律 `None`；`src/stream.rs:182-189` 用 `Option<i64>` 做键。Python 是 `tools.setdefault(part.index, …)`：`part.index` 来自 Pydantic 强转（整列通过时 `"0"→0`、`true→1`、`1.0→1`，整列失败时保留原值），再按 Python 字典相等语义（`True==1`、`1.0==1`、大整数不等、字符串与整数不等）合并。
- 建议：把 index 解析成 Python 等价键（可枚举 `Int(i128/BigInt)/Bool/FloatBits/Str/Other/None` 并按 Python 相等规则归一），并模拟“整列校验成功/失败”两条路径；至少对 `index` 为非 int 的 part 走与 Python 相同的键。补上表 8 组 case 到流式差分/golden。真实网关正常发 int，影响主要在畸形/多模型代理输出；但一旦发生会让 loop 把两个工具的参数拼成一个、可能触发错误工具或错误 JSON。

### N-P2-2 多字节坏 UTF-8 与 UTF-16/32 截断的 `UnicodeDecodeError` 文案仍不同（报告可见）

- UTF-8 多字节非法续字节（SSE 与 JSON 响应体都会走 `decode_utf8_strict`）：

  ```text
  data: \xe2\x82(\n\n
  py: 'utf-8' codec can't decode bytes in position 6-7: invalid continuation byte
  rs: 'utf-8' codec can't decode byte 0xe2 in position 6: invalid continuation byte

  data: \xf0\x9f\x98\xe4\xb8\xad\n\n
  py: 'utf-8' codec can't decode bytes in position 6-8: invalid continuation byte
  rs: 'utf-8' codec can't decode byte 0xf0 in position 6: invalid continuation byte
  ```

  `data: \xe2\x82\n\n`（真正截断）两边一致；`\xed\xa0\x80`、`\xc0\xaf`、`\xf5...` 等单字节 invalid start/continuation 一致。SSE 坏字节 fuzz 240 例中 32 例不一致，集中在这个“有 1–2 个合法续字节后失败”的范围文案；JSON 响应体同理（`{"a":"\xe2\x82("}`）。
- UTF-16/32 截断时 codec 名与位置不同：

  ```text
  body bytes: 7b 00 7d 00 20 00 78     # 7 字节，检测为 utf-16-le
  py: 'utf-16-le' codec can't decode byte 0x78 in position 6: truncated data
  rs: 'utf-16' codec can't decode bytes in position 0: truncated data

  body bytes: 00 00 00 7b 00 00 00 7d 00 # utf-32-be 截断
  py: 'utf-32-be' codec can't decode byte 0x00 in position 8: truncated data
  rs: 'utf-32' codec can't decode bytes: truncated data
  ```

  随机 JSON fuzz 394 例中 5 例为此类；代码在 `src/pyjson.rs:584-648` 固定写 `utf-16`/`utf-32` 且位置固定 0。
- 原因：`src/pyjson.rs:513-543` 只在 `error_len()==None`（真截断）时输出范围，其余用单字节格式；Python `UnicodeDecodeError` 对“首字节+已匹配续字节”给 `bytes in position start-end`。可见原文会进入 failures/工具错误/报告（都是 `ValueError`）。
- 建议：按 CPython 的 `start/end/reason` 计算范围（`end = valid_up_to + error_len`），区分 invalid continuation/start；UTF-16/32 按检测到的编码名与真实字节位置生成文案（`utf-16-le/be`、`utf-32-le/be`，位置为 `raw.len()-剩余` 的 CPython 表述）。补上述最小 case 到 `sse`、`nonstream`（`body_hex`）差分。

### N-P2-3 重定向的 5 个边界与 httpx 不一致

30 个真实 loopback 重定向场景中，主语义全部通过（见上表）；以下 5 个不一致：

| 场景 | Python / httpx | Rust |
| --- | --- | --- |
| `Location: /café`（原始 UTF-8 字节） | 跟随 `GET /caf%C3%A9`，成功 | `reqwest` 的 `Location.to_str()` 失败 → 当作无 Location → 最终 `APIStatusError`（302） |
| `Location: /v1/%2e%2e/final` | 发 `GET /v1/%2e%2e/final`（保留百分号点段） | `url::Url::join` 归一化为 `GET /final` |
| `Location: http:/final`（有 scheme 无 host） | `_redirect_url` 补 host，默认 80 端口 → 连 `127.0.0.1:80` → `APIConnectionError` | `url::Url::join` 解析到当前服务器 `GET /final`，成功 |
| `Location: http://u:p@127.0.0.1:<B>/final` | 跨源剥离原 `Authorization`，不发 Basic | 发 `Authorization: Basic dTpw`（reqwest 使用 URL userinfo），原 Bearer 被替换 |
| `Location: /v1\final` | 发 `GET /v1\final`（反斜杠保留） | 发 `GET /v1/final`（WHATWG 反斜杠当 `/`） |

- 定位：`src/transport.rs:289-317`（`location` 用 `to_str()`；`url::Url::join`；未模拟 httpx `_redirect_url` 的 `scheme && !host` 特判）；`:282-288` 把原 headers 交给 reqwest，URL userinfo 会被 reqwest 转成 Basic 认证。另外 httpx 在跨源时重写 `Host`，reqwest 自动按新 URL 生成（本组实测未见差异）。
- 建议：读 Location 用原始字节按 httpx `URL(location)` 规则解码/百分号编码（非 ASCII 不要直接丢弃）；`join` 采用 httpx/WHATWG 中 `httpx` 的路径保留语义（尤其百分号点段不要归一化）；显式处理 `scheme && !host`（复制原 host、端口按 scheme 默认）与反斜杠保留；重定向到带 userinfo 的 URL 时按 httpx 行为不要用 URL userinfo 生成 Basic（或至少剥离后再按规则）。补这 5 条到 loopback 差分。

### N-P2-4 `NO_PROXY` 三种语义与 httpx 相反（代理下行为/可用性不同）

用本地 HTTP 代理 + 目标 `http://127.0.0.1:9/v1`（只有走代理才成功）实测：

| `NO_PROXY` | Python/httpx | Rust/reqwest |
| --- | --- | --- |
| `127.0.0.1:9`（host:port） | **绕过**代理 → `APIConnectionError` | **走代理** → 成功（proxy hit） |
| `127.0.0.0/8`（CIDR） | **不绕过** → 走代理成功 | **绕过** → `APIConnectionError` |
| `*` | **绕过** → `APIConnectionError` | **不绕过** → 走代理成功 |

其余：`HTTP_PROXY` 大小写、仅 host 的 `NO_PROXY=127.0.0.1`、带空格的 `" localhost , 127.0.0.1 "`、`ALL_PROXY`、`HTTPS_PROXY` 的 CONNECT 隧道（本地 TLS 服务端经本地 CONNECT 代理，两边都成功）均一致。`REQUEST_METHOD` 的 CGI 忽略行为沿用第一轮结论（未重复）。
- 定位：`src/transport.rs:238-247` 直接使用 reqwest 默认 `no_proxy` 匹配；`ClientOptions.use_proxy` 只有全开/全关。httpx 用 `URLPattern`（host:port 与 CIDR 的规则不同，`*` 匹配全部）。
- 建议：若要求等价，需要接管 `NO_PROXY` 解析与匹配（把 `http::NoProxy`/reqwest 的 matcher 按 httpx 规则重写，或显式列出差异并让用户确认）；至少补这三条测试。部署在带 CIDR/host:port 例外列表的企业网络里会直接走错路。

### N-P2-5 usage 令牌值的 Pydantic 强转/回退语义不同（tokens 事件与 usage 报告值不同）

Python 的 `CompletionUsage` 是 `Optional[...]` 字段，经 `construct_type` 时先尝试 Pydantic 校验：整块校验成功则 `true→1`、`false→0`、`1.0→1`、`-0.0→0`、`"1.0"→1`、`"1"→1`、`" 2 "→2`、`"1_0"→10`；整块失败（如 `total_tokens:"x"`、`prompt_tokens:1.5`）则回退 loose construct，此时顶层原始值（如 `"1"`）保留字符串，但嵌套 `completion_tokens_details` 仍单独先校验。Rust `src/wire.rs:548-555` 的 `coerce_int_field` 只做 ASCII int-string 转换，且逐字段独立：

| usage 输入（valid choices） | Python `usage.model_dump` / tokens 事件 | Rust |
| --- | --- | --- |
| `{"prompt_tokens":true,"completion_tokens":2,"total_tokens":3}` | `prompt_tokens:1` | `true` |
| `{"prompt_tokens":false,…}` | `0` | `false` |
| `{"prompt_tokens":1.0,…}` | `1` | `1.0` |
| `{"prompt_tokens":-0.0,…}` | `0` | `-0.0` |
| `{"prompt_tokens":"1.0",…}` | `1` | `"1.0"` |
| `{"prompt_tokens":"1","total_tokens":"x"}` | `"1"`（整块回退） | `1` |
| `completion_tokens_details.reasoning_tokens: true` | `1` | `true` |
| `completion_tokens_details.reasoning_tokens: 1.0` | `1` | `1.0` |

非流式 8 例、流式 6 例，事件/`usage_json` 不同（`tokens` 报告值可见）。`NaN`/`Infinity` 的 `usage` 另有 N-P2-10 的 sink 问题。
- 建议：把 usage 的“可选模型先校验、失败整块回退”逻辑在 `usage_dump` 里显式实现（bool→int、整值 float→int、字符串按 Pydantic 规则；整块有非法值时不强转顶层但嵌套仍强转）；补上表 case 到非流式/流式差分。

### N-P2-6 `retry:` 的 Unicode 数字/空白仍不兼容（第一轮 P1-6 残余，流式状态不同）

Python `int(value)` 接受 Unicode Nd 数字与 Unicode 空白；Rust `parse_python_int`（`src/pyjson.rs:367-407`）只做 ASCII trim/ASCII 数字。实测不一致的基础输入：

`retry: ١٢`（12）、`retry: １２`（12）、`retry: ５`（5）、`retry: ٠`（0）、`retry: १२`（12）、`retry: \u00a05`、`retry: 5\u00a0`、`retry: 5\u3000`、`retry: \u30005`。
Rust 忽略该 `retry`，不发空事件；Python 设置 `retry` 后在空行派发一个 `data:""` 事件。SSE 解码 30/180 不一致；流式后果：

```text
retry: ١٢\n\n
data: {"id":"c","choices":[{"index":0,"delta":{"content":"x"},"finish_reason":"stop"}]}\n\n
data: [DONE]\n\n
py: JSONDecodeError: Expecting value: line 1 column 1 (char 0)
rs: 成功，3 个事件（stream,final,tokens）
```

`retry: 1_0` 已一致（两边 JSONDecodeError），`retry: + 5`/`- 5`/`1e2`/`0x10`/`²` 两边都忽略，`retry: 0`/`+0`/`-0`/`000` 等 ASCII 变体正常。
- 建议：`parse_python_int` 按 Python `int()` 语义（`str.strip()` 的 Unicode 空白、Unicode 十进制数字映射、`+/-`、下划线仅数字间）；或明确把该差异列入已知差异（但会改变流式状态）。

### N-P2-7 主机名的 UTS-46/清洗与 httpx 的严格 IDNA 不同（非法主机被接受/改写）

Python httpx 对非 ASCII host 用 `idna.encode(host.lower())`（严格 IDNA2008），失败即 `InvalidURL`；Rust `src/endpoint.rs:493-500` 走 `url::Url::parse`（UTS-46 映射/忽略符）。实测 Python `InvalidURL`、Rust 成功并改写 endpoint：

- `https://ＡＢＣ.com/v1` → Rust `https://abc.com/v1/chat/completions`
- `https://☃.net/v1` → Rust `https://xn--n3h.net/v1/chat/completions`
- `https://ai.eample\u200borg/v1`（ZWSP）→ Rust 去掉 ZWSP 后 `https://ai.eampleorg/...`
- `https://a\ufeffi.example.org/v1`（BOM）→ Rust `https://ai.example.org/...`
- `https://\例子试/v1` → Python `InvalidURL`，Rust `https://xn--fsqu00axl3b/...`
- 配置中 `baseUrl` 为 `https://x\uFEFF/v1` 同理。

`例子.测试`、`例え.テスト`、`faß.de`、`xn--…`、普通大写 host 两边一致。建议：按 httpx 规则对非 ASCII host 先做严格 IDNA2008（或至少拒绝 BOM/ZWSP/全角/符号等被 UTS-46 映射的字符）并保留 `InvalidURL`；补上述 6 例。该差异下 Rust 可能把请求发往与用户配置不同的主机（BOM/反斜杠剥离），属安全相关。

### N-P2-8 TLS `SSL_CERT_DIR` 哈希目录不被支持（第一轮遗留）；`SSL_CERT_FILE=<目录>` 错误类不同

- `SSL_CERT_DIR=<dir>` 且 `<dir>/2bf68920.0` 为自签 CA 的 OpenSSL subject hash 文件：Python `ssl.create_default_context(capath=dir)` **成功** `hi`；Rust `src/transport.rs:257-261` 只关闭 built-in roots、不解析目录 → `APIConnectionError`。第一轮 P1-1 的修法明确“fail-closed”，但这仍是真实部署（企业 CA 目录）的差异，需要用户明确接受或实现 hashed 目录查找（`<hash>.0` 读取）。
- `SSL_CERT_FILE=<目录>`：Python `PermissionError`（Windows 打开目录）；Rust `std::fs::read_to_string` 失败统一映射 `FileNotFoundError`（`src/transport.rs:249-251`）。类不同，建议按 OS 错误类型映射（或明确只接受文件并文档化）。
- 其余 13 个 TLS 场景（`SSL_CERT_FILE` 正/缺/坏/空/空环境变量、无 CA、`SSL_CERT_DIR` 普通/空/缺失/文件、file+dir 优先级、TLS 流式）全部一致。

### N-P2-9 raw deflate（RFC1951）响应：Python 可解码，Rust `APIConnectionError`

`Content-Encoding: deflate` + 无 zlib 头的 raw deflate body：Python httpx 的 `DeflateDecoder` 自动回退尝试 raw deflate → 200 成功；Rust reqwest `deflate` 只解 zlib 包装 → `APIConnectionError`（`src/transport.rs:19-21` / Cargo `deflate` feature）。gzip、zlib deflate、identity、gzip 错误体均一致。建议：自定义 `ByteStream`/Response 解压或明确禁用 raw deflate 场景；补 raw deflate 响应与错误体 case。另 `Accept-Encoding` 头两边都是 `gzip, deflate`（仅空格不同：Python `gzip, deflate`，Rust `gzip,deflate`）。

### N-P2-10 取消/关闭语义（第一轮 P2-3 残留，量化）

- 响应头已到、无后续数据，读超时 1200 ms、150 ms 时取消：Python `ReadTimeout`（约 1375 ms；取消只在拿到下一 chunk 后检查）；Rust `KeyboardInterrupt`（约 163 ms；`tokio::select!` 等待 chunk 时即响应）。`mid_stall_timeout`（不取消）两边都是 `ReadTimeout`（≈800–970 ms）；`delayed_chunk_cancel` 两边 `KeyboardInterrupt`，但 Python 等到首块（≈672 ms）、Rust 立即（≈110 ms）；响应头前取消两边都不响应，等头或读超时（均 `APITimeoutError`）。这是已知设计偏离，TUI 体验更好但不等价；需用户确认。
- `client.close()` 是 no-op（`src/client.rs:373-376`）：关闭后再次 `create`，Python `APIConnectionError`（HTTPX client 已关），Rust 仍成功。`qagent-agent` 只在最后关闭、不复用，实际影响小，但 API 契约不同。`close` 失败的分支（`模型连接关闭失败；研究结果已保留。`）在 Rust 不可达。
- 写超时/pool 超时：`ClientOptions` 只有 connect/read(可选 total)，Python `httpx.Timeout(45.0)` 含 write/pool 45s；代码层面仍未对齐。我用 16 MiB body + 不读请求体的 loopback 服务器探测时，两边都在约 1.3–6.7 s 内因读超时/服务器关闭结束，未能稳定复现“Rust 无限挂起”；该项仍标为**未实测**，建议用更大 body 或受控 socket 缓冲单独验证。

### N-P3-1 错误投影：嵌套 error 结构、`Retry-After: ²`、`code/type` 为 list 时 pilot 侧 `TypeError`

- HTTP 错误体 `{"error":{"error":{"message":"rate limit exceeded","code":"rate_limit_exceeded"},"type":"upstream_error"}}`：
  Python `safe_model_error` 先 `error = body.get("error", body)`（`exc.body` 已是内层 `error` 对象）再下钻一层 → `error_code:"rate_limit_exceeded"`、`error_type:null`、`mentions:["rate"]`；Rust `src/error.rs:171-202` 只读外层 → `error_code:null`、`error_type:"upstream_error"`、`mentions:[]`。`err_nested_err2` 同理（mentions 从 `["rate"]` 变 `[]`）。
- 流式 `data: {"error":{"error":{…},"type":"upstream_error"}}`：Python `APIError.body = data["error"]`（内层），`safe_model_error` 再下钻；Rust `stream_api_error`（`src/error.rs:130-152`）读内层直接字段 → `error_type:"upstream_error"`、`mentions:[]` vs Python `error_code:"rate_limit_exceeded"`、`mentions:["rate"]`（`thread.error` 因 `thread.*` 跳过而不触发，4 个变体一致）。均非 `ValueError`，`visible` 仍为类名，只影响 `safe` 诊断。
- `Retry-After: ²`（原始 latin-1 字节 `0xB2`）：Python `"²".isdigit()` 为真 → `retry_after_seconds:"²"`；Rust `src/error.rs:203-211` 只认 ASCII 数字 → `null`（真实 loopback 实测；普通空格的 trim 两边一致，`1..2` 两边 null，`1.5` 两边 `"1.5"`）。
- `error.code/type` 为 list（如 `["rate_limit_exceeded"]`）：Python 真实 `scripts/run_episode_pilot.py:250-266` 的 `error.get("code") in allowed_codes`（set）会抛 `TypeError: unhashable type: 'list'`；Rust `safe_diagnostic` 返回 `None`。这是 pilot 调用方的差异/潜在崩溃点，不是 `qagent-llm` 内部错误；若保留 `safe_diagnostic` 作为替代，需要在 qagent-agent/pilot 层说明或对齐（例如同样抛错或把该行为列为有意更安全）。

### N-P3-2 配置 `source` 路径归一化与 `baseUrl` list/dict 错误类

- `USERPROFILE="<tmp>\\u3\\."` 或 `"<tmp>/homes//u5"` 且默认 home 配置文件存在：Python `Path.home()` 归一化后 `source` 为 `…\u3\.reasonix\config.json` / `…\homes\u5\.reasonix\config.json`；Rust `src/config.rs:67-76` 只把 `/` 换成 `\`，保留 `.` 与 `//` → `source` 不同（读取内容相同，只影响 `doctor`/报告的来源文本）。正斜杠、尾斜杠、`..`、`USERPROFILE=""`、`HOMEDRIVE+HOMEPATH` 已一致。
- `baseUrl` 为 list/dict：Python `urlsplit` 抛 `TypeError: unhashable type: 'list'/'dict'`；Rust `src/config.rs:404-416` 一律 `AttributeError`。`baseUrl` 为 int/bool/float 时两边都是 `AttributeError`（一致）。建议按 Python 类型分支：list/dict → `TypeError`。

### N-P3-3 非字符串 `model` 的请求体类型（接线层限制）

配置 `model: 7` 时 Python `streamed_message(client, model=7, …)` 发 `"model":7`（数字）；Rust `ChatRequest`/`StreamRequest` 的 `model: String`（`src/wire.rs:195-203,281-290`），`qagent-agent/src/loop_.rs:1014-1018` 用 `py_str(&config.model)` 转成 `"7"` → 请求体 `"model":"7"`（loopback 实测 Python body `{"model":7,…}`）。`probe_tools` 同样用 `&str`。常规字符串配置无影响；若要求畸形配置也等价，需要把 `model` 改为 `Value`（或至少记录为已知差异）。

## 接线契约与 `qagent-agent` 观察（仅接线点，未做该 crate 全量复审）

`qagent-agent` 已通过 `qagent_llm::{ModelClient, ChatRequest, streamed_request, Redactor, …}` 接线；以下 4 点会直接影响“是否保留当前默认接线”：

1. **流式事件被缓冲到结束才转发**：`rust/qagent-agent/src/loop_.rs:529-570` 的 `streamed_message` 把 `ModelEvent` 收进 `Vec`，等 `client.streamed_message` 返回后才 `emitter.emit`；Python 在流过程中按 50 ms 节流实时 emit（`run_research` 的 `emit` 立即 `on_progress`）。结果：TUI/进度在长回答期间没有实时预览，且事件与错误/失败文本的相对时序不同（虽然最终事件列表大致相同）。建议改为在线程安全队列/回调中即时 emit（`EventSink` 是 `Fn` + `Send + Sync`，可直接转发；若需要串行化 UI，用 channel 同步）。
2. **`EventSink` 无法失败 + `Emitter::emit` 吞掉 `clean` 错误**：`src/stream.rs:80-88` 的 `EventSink::emit` 返回 `()`；Python `run_research.emit` 在 `on_progress` 存在时调用 `clean(value)`，`usage` 含 `NaN/Infinity` 会在 `tokens` 事件处抛 `ValueError: Out of range float values are not JSON compliant: nan/inf`（流式时发生在 `streamed_message` 内、final preview 之后、工具 ID 校验之前）。Rust `qagent-llm` 只能把 raw usage 交给 sink；driver 对比显示 Python `error=ValueError` 而 Rust `Ok` + `clean-error`。`qagent-agent` 的 `Emitter::emit`（`loop_.rs:291-317`）在 `redactor.clean` 失败时直接 `return`，不记录 `pending_error` → `status` 可能为 completed，而 Python 为 partial + failure。建议：`EventSink` 改为可返回错误（或 `ModelEvent` 带 `Result`/回调返回 `Result`），或把 `clean` 放进 `qagent-llm` 的流式事件生成并在 `clean` 失败时中止；`qagent-agent` 至少把 clean 错误转成 `pending_error`。非流式路径也应在 `emitter.emit("tokens", usage, …)` 后 `take_error` 并中断。
3. **非字符串 `model` 被字符串化**：见 N-P3-3；若要等价，需保留 `Value` 或记录已知差异。
4. **`close()` 失败分支不可达 / 关闭后可复用**：`qagent-agent` 用 `options.close_failure` 测试 seam 模拟；生产 `client.close()` 恒成功，测试 seam 与真实行为不完全一致；`close` 后重用差异见 N-P2-10。另 `elapsed`/`runtime` 线程栈：qagent-agent 的 `run_research` 走默认 2 MiB scoped thread（N-P1-1 实测 2 MiB 到 2997 层可通过），但不要假设所有调用方都在 2 MiB 线程；直接调用 `OpenAiClient::create`/`client_from_env` 的主线程路径（含 `llm-driver`）会触发深对象崩溃。

其他 `qagent-llm` 内部契约已对拍：`main_loop_request`/`streamed_request` 的 body 与 Python 逐字节一致（含 `max_tokens=8192`、`tools`、`stream_options`、`extra_body` 顺序）；`assistant_context_message` 在 `content:""`/`reasoning_content` 保留/缺省上一致；`loop_tool_calls` 对非数组 `tool_calls` 与缺失 `function` 的类一致；`probe_tools` 49 个畸形响应全一致；`ToolCall` 缺失 `id/name/arguments` 时 `construct` 给 `null` 与 Python 写入 `null` 的语义一致（真正缺 `function` 才 `AttributeError`）。

## 建议新增的差分 / 集成 case（按优先级）

1. **深对象栈溢出**：nonstream `body_text = '{"a":'*1700 + '1' + '}'*1700`（先修再入 golden，否则 driver 会 abort）；同输入走 `stream`（`data:`）、`config`（`QAGENT_CONFIG`）、非流式响应额外顶层字段；混合 `[{"a":` 嵌套；再配 1700/2000/2990/2997 边界。把对象深度加入 `differential.build_cases`（目前只有数组 2000/3000）。
2. **工具 index 键语义**：上表 8 组 + 整列因 `id:5`/`function:"x"` 回退保留字符串 index + 24/25 工具计数 + Unicode 参数长度。
3. **坏 UTF-8/截断**：`data: \xe2\x82(\n\n`、`data: \xf0\x9f\x98\xe4\xb8\xad\n\n`、`{"a":"\xe2\x82("}`、7 字节 UTF-16LE/9 字节 UTF-32BE/UTF-16BE 截断、奇数长度 UTF-16LR 带 BOM；SSE 与 `nonstream` 两路。
4. **重定向**：`Location: /café`（原始 UTF-8）、`/v1/%2e%2e/final`、`http:/final`、`http://u:p@host/final`、`/v1\final`；每个记录实际请求方法/路径/Authorization/body。
5. **`NO_PROXY`**：`127.0.0.1:9`、`127.0.0.0/8`、`*`（经本地代理与目标 closed/fixed 服务端）；`HTTPS_PROXY` CONNECT 可保留为真实传输测试。
6. **TLS**：`SSL_CERT_DIR` 含 `2bf68920.0` 的正向/缺文件；`SSL_CERT_FILE=<dir>`；`SSL_CERT_FILE` 多证书/PEM 前置 BOM。
7. **usage**：上表 bool/float/string/整块回退/嵌套 bool/float；`usage` 含 NaN/Infinity 的流式与非流式（含 `on_progress` 开启/关闭两种），断言错误类/文案与事件顺序。
8. **SSE `retry`**：`retry: ١٢`、`１２`、`٥`、`\u00a05`、`5\u3000` 作为 `retry` 事件输入与流式后果；`retry: 1_0` 保持通过。
9. **IDN**：`https://ＡＢＣ.com/v1`、`https://☃.net/v1`、`https://ai.eample\u200borg/v1`、`https://a\ufeffi.example.org/v1`、`https://\例子试/v1`、配置 `baseUrl` 含主机 BOM。
10. **raw deflate**：`Content-Encoding: deflate` + RFC1951 无头 body（成功与错误体）。
11. **错误诊断**：嵌套 error、`Retry-After: \xb2`、`code/type` list/dict（决定 pilot 侧是否接受 `TypeError` 差异）。
12. **配置**：`USERPROFILE` 含 `.`/重复分隔符的默认 home `source`；`baseUrl` list/dict 类；`model: 7` 的请求体类型（接线层）。
13. **接线集成**：`qagent-agent` 下 FakeClient/loopback 对拍：实时事件顺序（含 50 ms 节流）、取消时序、`on_progress` 中 clean 失败、`close` 后行为、非字符串 model、`probe_tools` 畸形响应；用 `EventSink` 可失败版本或 `pending_error` 断言。

## 未覆盖（诚实边界）

- 无真实 DeepSeek/自建 27B 网关：真实 `reasoning_content`、usage 扩展、工具分片顺序、供应商 400/429/5xx 正文、>45 s 空闲/长回答、真实时钟 50 ms 预览抖动、流式取消在真实网络下的时序均未验证。
- 网络/TLS/代理：公网 CA、HTTP/2/ALPN、HTTPS→HTTPS 跨源升级、代理认证、SOCKS、系统代理、证书吊销、实际 IPv6 连接（`[::1]` 实际连通）、Windows 代理注册表场景未系统测试；`NO_PROXY` 只覆盖 `URLPattern` 的三类差异。
- 写超时/pool 超时未稳定复现；仅在代码层确认 Rust 无对应配置。
- 深对象崩溃只在 1 MiB 主线程 driver 与 1/2/4/8 MiB `rprobe` 线程上测量；未在 Linux/macOS 或 `qagent-agent` 真实 `run_research` 路径复现（默认 2 MiB 线程上 2997 层可通过，但调用栈余量未穷举）。
- 未做 `qagent-agent`/`rust/app` 全量复审或 `cargo test`；接线观察仅限 `loop_.rs` 的调用点。
- 大响应体（>4 MiB 错误体裁剪、>4 MiB 成功体）、孤立代理/UTF-16 代理（RUST 用 U+FFFD）、非 UTF-8 配置文件的全部字节边界、重复 JSON 键/超长 key、并发请求/并发流未穷举。
- 第一轮已列但本轮未重复的项（工具循环/报告/记忆/提示词 schema 等不在本 crate 范围）仍按 `REVIEW.md`/`PORT-NOTES.md` 的边界。

## 复现入口

```powershell
cd rust\qagent-llm
cargo test --offline
cargo fmt --all -- --check
cargo clippy --offline --all-targets -- -D warnings

cd ..\..
.venv\Scripts\python.exe rust\qagent-llm\tests\differential.py   # 368/368, golden hash unchanged

# 探针（临时目录，不入仓）
$d = "$env:TEMP\qa-review-llm"
$py = ".venv\Scripts\python.exe"
& $py "$d\runprobe.py" "$d\probe7.py" url        # 213 例
& $py "$d\runprobe.py" "$d\probe7.py" cfg        # 49 例
& $py "$d\runprobe.py" "$d\probe7.py" sse        # 180 例
& $py "$d\runprobe.py" "$d\probe7.py" nonstream  # 183 例
& $py "$d\runprobe.py" "$d\probe7.py" stream     # 160 例
& $py "$d\runprobe.py" "$d\probe7.py" probe      # 49 例
& $py "$d\runprobe.py" "$d\probe9.py" err        # 107 例；charset/serr/depth 同
& $py "$d\runprobe.py" "$d\probe8.py" redirect   # 真实传输 30 场景；headers/tls/timing/proxy 同（proxy 需 sys.argv 选中）
& $py "$d\fuzz1.py"; & $py "$d\fuzz2.py"         # SSE 坏字节 / JSON / URL fuzz
& $py "$d\depth1.py"; & $py "$d\depth2.py"       # 对象深度栈溢出
```

`runprobe.py` 只做一件事：删除 `os.environ` 中大小写不敏感的 `http_proxy/https_proxy/all_proxy/no_proxy` 后 `runpy` 探针；`probe8` 的 loopback 请求额外显式设置 `NO_PROXY=no_proxy=127.0.0.1,localhost` 以绕开宿主的 Windows 系统代理。`rprobe` 扩展了 `create/stream/close_reuse/deep/body` 模式与 `RPROBE_READ_MS/CANCEL_MS/MAX_REDIRECTS/BIG_MB/...`；全部在 `%TEMP%`，未写仓库。

本次唯一落盘仓库文件为本 `REVIEW-2.md`；`git status -- short -- rust/qagent-llm` 仅显示该新增文件，golden SHA-256 未变。
