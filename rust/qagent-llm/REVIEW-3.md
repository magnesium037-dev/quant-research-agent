# `rust/qagent-llm` 第三次独立复审（REVIEW-3）

日期：2026-12-22。范围：`rust/qagent-llm`（含第 1/2 轮修复：NO_PROXY/代理、SSL_CERT_DIR、raw deflate、`cancel_after_chunk`、`model_value`、HTTP raw-path、Windows 注册表代理、深嵌套、`tool_calls.index`、usage）。只读复审：未改源码/tests/录制/MAP/原 Python，未 commit/push；`git status -- rust/qagent-llm` 仅本文件。

独立复现基线（本机）：
- `cargo test --offline`：**74 passed**（golden 1、loopback 18、TLS 5，lib 50；0 failed）。
- `tests/differential.py`（清空宿主代理变量后）：**545/545 matched**；golden `expected.jsonl` 940,951 字节，SHA-256 `EDA4E1393E15702A94228BC522529278BCE0DBF92B9139D067ED35FB52166009`，与 FIX-NOTES 一致，运行后未变（未改录制）。
- 新增独立探针（临时目录，不入仓）：真实 Python 3.12.10 + openai 2.54.0 + httpx 0.28.1 + loopback/本地代理/TLS；Rust 用临时 `rprobe` 直接调用 `qagent_llm::client_from_env()`。

## 结论

**修复总体真实有效，常规路径已明显优于上一轮；但新增的 raw-path 传输有两处回归，且“默认链路”尚未消费本轮的可选修复，因此不建议现在把 `qagent-llm` 作为唯一默认链路放行。** 完成 P1-1/P1-2 与默认链路接线（或明确接受差异）后可接。

## 已验证对齐的修复（独立复核）

| 修复项 | 复核结果 |
| --- | --- |
| **HTTP raw-path 请求行** | 真实 loopback 抓包：`base_url=http://127.0.0.1:<port>/v1/%2e%2e/final` 时，Python 与 Rust 都发出完全相同的请求行 `POST /v1/%2e%2e/final/chat/completions HTTP/1.1`、`Host: 127.0.0.1:<port>`、`Accept-Encoding: gzip, deflate`；Rust 的 endpoint 现在保留 `%2e%2e`（`endpoint.rs:350,746-788`），不是上一轮的 `/final`。 |
| **HTTP raw-path 重定向链** | 代码审阅 + 现有 loopback 测试（18 项通过）：307/302 链、`Location` 解析、userinfo 剥离、同源 Bearer/跨源去 Authorization、chunked/Content-Length/close 定界、相对/查询/片段合并；plain HTTP 下 raw hop 与 reqwest hop 可交替。 |
| **HTTPS raw-path 边界** | 明确未实现：`raw_hop_target` 仅对 `scheme == http` 返回 `Some`（`transport.rs:1090-1110`）；HTTPS 的 `%2e%2e`/`\` 仍被 `url` crate 归一化，FIX-NOTES 与 loopback 测试已声明。属已知边界，不是静默回归。 |
| **NO_PROXY host:port / 域名 / `*` / IPv4 / CIDR** | 代码与 74 项测试一致；独立验证 `NO_PROXY="127.0.0.1"` 绕过代理、`HTTP_PROXY` 命中代理、`NO_PROXY=""` 不绕过；`build_proxy_mounts` 与 httpx `URLPattern` 的端口/长度/`*` 规则吻合。细节见 P2-2。 |
| **raw deflate / zlib / gzip（reqwest 路径）** | `Cargo.toml` 去掉 reqwest `deflate`、启用 `gzip` + `flate2`；`decode_deflate` 先 zlib 后 raw RFC1951；`Accept-Encoding: gzip, deflate` 与 httpx 默认一致；现有 loopback（raw/zlib/gzip 200、raw-deflate 429、`Retry-After`）通过。raw-path 响应例外见 P1-2。 |
| **取消时序可选模式** | `ClientOptions.cancel_after_chunk` 存在；默认 `false` 保持“等 chunk 时即取消”；`true` 走“先等下一 chunk 再检查取消”的 Python 时序、stall 时报 `ReadTimeout`；loopback 测试覆盖两种。默认链路接线问题见 P1-3。 |
| **非字符串 `model_value`（crate 侧）** | `ChatRequest/StreamRequest::model_value` + `.with_model_value`、`probe_tools(impl Into<Value>)`；545 差分中 13 例对 `model: 7/true/1.5/["m"]/{"a":1}` 的 non-stream/stream/probe 请求体逐字节一致。qagent-agent 未接线见 P1-3。 |
| **Windows 注册表代理回退** | `read_proxy_env` 的 `*_proxy` 收集、小写优先/空小写删除、`REQUEST_METHOD` 仅去 `http` 再允许小写重加，与 CPython `getproxies_environment` 顺序一致；仅当代理字典为空（含 `NO_PROXY`/未知 `*_proxy` 都算非空）才读注册表；`parse_registry_proxy` 覆盖 `host:port`、`scheme=addr;...`、`socks→socks4`、填充 http/https、坏项截断。仅解析单测；本机实测宿主有 `http_proxy`/`no_proxy`，未走注册表。 |
| **`tool_calls.index` 与 `usage`** | 545 golden 覆盖 26 个流式 index 用例（字符串/布尔/浮点/大整/缺失/Null/非法字段回退、跨 chunk、`True==1==1.0`、NaN 合并、不可哈希 TypeError）及 23+4 个 usage 强制转换/回退用例；本机复跑全部匹配；代码审阅未发现新的独立偏差。pydantic 在差分 stderr 打出的 `PydanticSerializationUnexpectedValue` 警告不进入输出。 |
| **UTF-16/UTF-32/BOM、IDNA、重定向 Location/header 解码、`close()` 复用** | 属第二轮修复；545/545 复跑通过；本复审未发现新回归（raw-path/gzip 除外）。 |

## 新发现

### P1-1 raw-path hop 绕过代理选择（新回归，已实测）

- 复现：本地 HTTP 代理（响应 `via-proxy`）；目标为已关闭端口上的 `http://127.0.0.1:<closed>/v1/%2e%2e/final`；`HTTP_PROXY=http://127.0.0.1:<proxy>`、`NO_PROXY=""`。
  - Python `client_from_env()` + `create()`：走代理，成功 `via-proxy`，代理命中 1 次。
  - Rust `client_from_env()` + `create()`：`raw_hop_target` 命中 `%2e`，`raw_http_roundtrip` 直接用 `TcpStream::connect(host, port)` 连目标（`transport.rs:1166-1172`），**代理命中 0 次** → `APIConnectionError`。
- 根因：`send_following` 在 `raw_hop_target` 分支不调用 `client_for_url`/`select_proxy`（`transport.rs:969-985`）；`raw_http_roundtrip` 没有代理分支（对 HTTP 代理应是 absolute-form 请求目标 + `Proxy-Authorization`；HTTPS 需 CONNECT）。
- 影响：任何配置了 `HTTP_PROXY`/`ALL_PROXY` 的环境（公司代理、本机代理），只要 URL/重定向路径含 `%2e` 或 `\`，行为与 Python 相反且可能完全不通；`NO_PROXY` 对 raw hop 也不生效（该该绕过时不绕过/该走代理时不走代理都会被打破）。
- 建议 case：`proxy_raw`（上述输入）加入 loopback 测试：面向代理地址发 absolute-form `POST http://127.0.0.1:<closed>/v1/%2e%2e/final/chat/completions`，或 raw hop 前复用 `select_proxy`，在有代理时走代理实现；至少在有代理选择时回退 reqwest 并文档化差异。也补 `NO_PROXY=127.0.0.1` + raw-path 的直连 case。

### P1-2 raw-path 响应不解码 gzip（新回归，已实测）

- 复现：本地 HTTP 服务对 `/v1/%2e%2e/final/chat/completions` 返回 `Content-Encoding: gzip`（因请求头带 `Accept-Encoding: gzip, deflate`，真实网关/代理常这样压缩）：
  - Python：成功返回 `gz-ok`。
  - Rust：raw hop 拿到 gzip 字节；`post()` 只对 `deflate` 调 `decode_deflate`（`transport.rs:1340-1346`），`gzip` 依赖 reqwest 自动解码，但 `FinalResponse::Raw` 不经过 reqwest → 非流式 `UnicodeDecodeError: 'utf-8' codec can't decode byte 0x8b in position 1`（流式会把 gzip 字节送进 SSE 解码）。服务端看到两边请求行/`Host`/`Accept-Encoding` 完全相同。
- 根因：`send_following` 对 raw 分支只返回缓冲 body，gzip 解码缺失；`DeflateByteStream` 也只处理 deflate。raw-path 的 `deflate` 已正确（`has_content_encoding` + `decode_deflate` 在 raw body 上也执行）。
- 建议：对 `FinalResponse::Raw` 与 `post_stream` 的 raw body 也按 `Content-Encoding` 处理 gzip（`flate2::read::GzDecoder`）或不要把 `Accept-Encoding: gzip` 发给 raw hop；补 raw-path+gzip 非流式/流式 case（流式 raw hop 目前整体缓冲，需连同 gzip 解码验证）。

### P1-3 “默认链路”尚未消费本轮可选修复（grep 实测）

- `qagent-agent`（`rust/qagent-agent/src/loop_.rs`）已依赖 `qagent-llm`（`client_from_env`、`streamed_request`、`ChatRequest`、`probe_tools` 等），但：
  1. **非字符串 model 仍被字符串化**：`loop_.rs:1014-1017` 读取 `config.model` 后 `py_str(&config.model)` 存入 `model_owned: Option<String>`；全仓 grep 无 `with_model_value`/`model_value`。所以配置 `model: 7` 在 crate 差分里 body 正确，但走 `qagent-agent`/`rust/app` 默认链路仍发 `"7"`，与 Python `model: 7` 不同。
  2. **取消时序仍为 prompt 默认**：grep 无 `cancel_after_chunk`；`client_from_env()` 使用 `ClientOptions::default()`（`false`）。默认链路的取消行为仍与 Python 不一致；qagent-agent 需要显式 `cancel_after_chunk: true` 才能对齐（`ClientOptions` 需从 `client_from_env` 暴露/在 agent 层构造）。
  3. **代理/TLS 选项未透传**：grep 无 `ProxyConfig`/`ClientOptions`/`ssl_cert`；默认链路只能吃环境变量，无法在 agent 层注入测试/自定义代理或 CA（crate 已支持，属于接线缺口）。
- 结论：crate 侧修复真实，但“作为默认链路”时以上三项仍按旧行为运行；FIX-NOTES 已承认 1/2/3，需在接线层完成并加 `qagent-agent` 级集成 case（非字符串 model 请求体、取消 stall、注入代理/CA）。

### P2-1 深嵌套阈值与调用栈深度耦合（独立复现与差分不一致）

- 独立实测（`.venv` 普通脚本，默认帧深度）：
  - `json.loads(b"["*N + b"]"*N)` 与 `json.loads("["*N + "]"*N)` 在 N=2997 成功、N=2998 抛 `RecursionError`。
  - Rust `llm-driver` 的 nonstream（bytes 语义）在 N=2995 成功、**N=2996 起 `RecursionError`**（N=2996/2997 与普通 Python 不一致）。
  - FIX-NOTES 记录的是“差分帧深度”下 bytes 2995/2996、str 2997/2998；说明阈值随当前 Python 栈帧数移动（+400 帧的探针仍测到 2997，但差分框架下已不同）。
- 影响：真实调用栈在 `qagent-agent`/`rust/app`/TUI/CLI 中与 `differential.py` 或 `llm-driver` 不同，固定常量 `2995/2997` 只能在录制帧深度匹配；deep JSON 场景（畸形/对抗响应、额外嵌套字段）会出现一边 `RecursionError`、另一边解析后 `AttributeError`（或反之）。非栈溢出崩溃问题已修，但“等价文案/类”不成立。
- 建议：明确把深嵌套 `RecursionError` 阈值标为已知差异（或在真实 loop 栈深度各补一组 2994..2998 case）；更稳妥的是在应用层限制响应/配置大小与嵌套深度并统一报错，而不是依赖固定常数。补 case：普通脚本帧深度与 `run_research` 实际调用深度下 N=2996/2997/2998 的 py/rs 对照。

### P2-2 `NO_PROXY` 含 `[::1]`：Python 构造失败、Rust 成功（真实宿主即触发）

- 宿主环境实测：`no_proxy=10.201.33.145,169.254.83.107,198.18.0.1,.local,localhost,127.0.0.1,::1,[::1]`（另有 `http_proxy/https_proxy`）。
  - 在真实宿主环境（不剥离代理变量）下，`httpx.Client()`（进而 `agent.client_from_env()`）对 `NO_PROXY=[::1]` 抛 `InvalidURL: Invalid port: ':1]'`：因为 `get_environment_proxies` 生成 `all://*[::1]`（`httpx/_utils.py`），`URLPattern` 解析失败；`[::1]:8080` 同样失败。
  - Rust `read_proxy_env`/`build_proxy_mounts`：`[::1]` → `*::1`（SuffixStar），`[::1]:8080` → `::1`+端口，构造成功并直连/继续请求（实测 `NO_PROXY="[::1]"` 时 Rust 返回 `APIConnectionError` 而不是构造期 `InvalidURL`）。
  - 545 差分通过把代理变量从进程环境移除（`tests/differential.py`），因此**隐藏了该真实差异**：在宿主/用户机同款 `NO_PROXY` 下，原 Python 在构造客户端时就失败（`run_research` 记为 `InvalidURL`），Rust 则正常发请求。这是“更可用”的偏离，但若用户/验收以真实环境对拍，会看到状态不同。
- 建议：在 REVIEW/PORT-NOTES 明确记录“宿主 `NO_PROXY` 含 bracketed IPv6 时 Python 构造失败、Rust 不失败”；差分里保留一个隔离的 `no_proxy_env` 专项 case，断言两边各自行为（不要在全局去掉环境后宣称等价）。另：`NO_PROXY=localhost:8080` 时 Python 生成 `all://*localhost:8080`（匹配 `*.localhost`），Rust 因 `eq_ignore_ascii_case("localhost")` 特判成 `Exact("localhost")`（不匹配子域）——代码层潜在差异，建议补 case 锁定（`transport.rs:422-429`）。

### P2-3 `SSL_CERT_DIR` 未校验文件名 subject-hash

- `is_openssl_hash_name` 只校验 `<8hex>.<digits>`（`transport.rs:699-708`），`load_hashed_cert_dir` 对每个匹配名都解析并加入信任（`744-765`）；**没有计算/比对证书 subject hash**。OpenSSL `capath` 是按 hash 查表，文件名 hash 不匹配的 CA 即使存在也不会被用于验证（`crt` 不匹配）。
- 现有 TLS 测试只验证正确 hash 的文件被信任、`deadbeef.0` 放“not a certificate”被忽略；没有“合法 CA 放在错误 hash 名下”的 case。若 `SSL_CERT_DIR` 指向共享/可写目录，Rust 会比 Python 多信任错误 hash 名的证书（安全面差异）。
- 独立端到端 TLS 探针受本地 openssl/TLS 工具限制未得到干净的“Python 拒绝/Rust 信任”对照（correct-hash 在临时自签 cert 上也未握手成功）；此项为代码级发现，建议用现有 fixture（`ca.pem` hash `2bf68920`）加一个“合法 CA 复制为 `deadbeef.0`”的 TLS loopback case：Python 应握手失败、当前 Rust 预计成功。
- 另：`SSL_CERT_DIR` 的 hashed 目录若只含无效/foreign 文件，两边都应 fail-closed（现有测试覆盖）。

### P2-4 其他边界/未验证

- **HTTPS raw-path**：已知未实现（`%2e%2e`/`\` 在 HTTPS 重定向目标上仍被 reqwest 归一化）；若用户 HTTPS 网关做带 `%2e`/反斜杠的路径重定向会与 httpx 请求行不同。已声明，不作阻断，但应写进用户可见已知差异。
- **Windows 注册表代理**：仅解析单测；本机有环境代理，未实际切换注册表验证（避免改用户设置）。风险点：`read_registry_proxy` 对 `REG_EXPAND_SZ` 不展开 `%VAR%`（Python `winreg.QueryValueEx` 行为未核实）；`ProxyOverride` 未读（FIX 已说明 CPython 不暴露）；SOCKS 代理在 reqwest 无 `socks` feature 下构造 `InvalidURL`（与 Python 需 `socksio` 的路径也不同）。
- **`std::env::vars()`**：`read_proxy_env` 用 `std::env::vars()`，环境中存在非 Unicode 值时 Rust 会 panic；Python `os.environ` 用 surrogateescape 可处理。Windows 上少见到，但可改 `vars_os`/`to_str` 容错。
- **取消默认**：除了 P1-3 的默认链路，`cancel_after_chunk` 模式与 Python 仍有细微差异未测：Python 在 `for chunk in stream` 中“先读 chunk 再检查取消”（首块到达前 cancel 仍会阻塞到首块/45s）；Rust opt-in 若在响应头后/首块前仍有 `tokio::select!` 或提前检查，会与 Python 不同；现有测试只覆盖“延迟 chunk”和“stall 超时”，建议加“响应头已到、首块前 cancel”的精确 case。
- **raw-path 细节**：`raw_http_roundtrip` 把 `connect_timeout` 同时用于写超时（`1177`），读循环用 `read_timeout`；与 reqwest 路径的超时语义已近似，但写超时/总超时仍无；raw 响应 `1xx`/HTTP1.0/无 `Content-Length` 且 keep-alive 的服务器会按“读到 EOF”处理（客户端发 `Connection: close`，通常可靠）；raw hop 请求头按 UTF-8 写（非 ASCII 自定义头会与 httpx 的编码不同，当前内部头均 ASCII）。
- **deflate 流式**：`DeflateByteStream` 整体缓冲（首块要等 EOF 才产出），长 SSE 的预览/节流/取消行为与 Python 增量解码不同（FIX 已声明“非真实路径”）；若网关对 SSE 用 deflate，`cancel_after_chunk` 的及时性与 50ms 预览事件时序会变。
- **wwan/其他**：`qagent-agent` 的 `probe_tools` 仍接 `&str`（`loop_.rs:575-579`），非字符串 model 修复在 probe 路径也未生效；`qagent-agent` 相关 `Cargo.lock` 未改、`cargo check` 通过（FIX 声明，本复审未在改动前再跑）。
- 测试/差分：`differential.py` 现在从进程环境删除代理变量，属于必要的宿主隔离，但会让“真实宿主 `NO_PROXY` 行为”不被覆盖；`tests/fixtures/tls` 与 home 路径 fixture 已确定化，golden 可复现。

## 是否建议作为默认链路

**暂不建议（需先处理 P1-1、P1-2、P1-3）。**

1. **P1-1/P1-2 是 raw-path 新代码的回归，且影响真实代理/压缩网关**：修好前，任何 URL 含 `%2e`/`\` 的请求在“有 HTTP 代理”或“服务器 gzip”下会从可用变不可用；这两类修复应在 `transport.rs` 内完成并补 loopback（代理 absolute-form + raw gzip）。
2. **P1-3 是默认链路差异**：即使 crate 通过 545/545，`qagent-agent` 默认仍字符串化非字符串 model、仍用 prompt 取消时序、仍无法注入代理/CA。若要“默认链路等价”，必须把 `with_model_value`、`cancel_after_chunk`（或用户确认接受 prompt 取消）、`ClientOptions` 透传接上，并在 `qagent-agent` 加集成对拍。
3. 处理 P2-1（深嵌套阈值）、P2-2（`NO_PROXY=[::1]` 宿主行为与 localhost:port 子域）、P2-3（SSL_CERT_DIR hash 校验）后，可把 `qagent-llm` 放入默认路径；否则以“已知差异清单 + 用户确认”灰度接入，且先覆盖无代理/无 raw-path/无 deep JSON/无非字符串 model 的常规 HTTPS 场景。

### 建议新增 case（按优先级）

1. `proxy_raw`：`HTTP_PROXY` + base/redirect 含 `%2e%2e` / `\`；断言代理命中与 absolute-form；`NO_PROXY=127.0.0.1` 时直连。
2. `gzip_raw`：raw hop 200/429 + `Content-Encoding: gzip`（非流式 + 流式）；服务端确认真实收到 `Accept-Encoding: gzip, deflate`。
3. qagent-agent 集成：`model: 7` 请求体、`cancel_after_chunk` stall 取消、`ClientOptions`/`ProxyConfig` 注入。
4. 深嵌套：普通脚本帧深度与 `run_research` 实际栈深度下 N=2994..2999 的 bytes/str JSON（nonstream + SSE + config）。
5. `NO_PROXY=[::1]`（真实宿主形状）在“不剥离环境”下的 Python `InvalidURL` vs Rust 行为；`NO_PROXY=localhost:8080` 对 `sub.localhost:8080`。
6. `SSL_CERT_DIR`：正确 hash CA vs 同一 CA 放在错误 hash 名（如 `deadbeef.0`）下，Python 握手失败/当前 Rust 预计成功。
7. 深链 raw hop + 307/308 POST body、raw hop 后回到普通 hop、raw hop + deflate（已有部分）；raw hop 下 `HTTP_PROXY` 选择不留空。

## 复现入口

```powershell
cd rust\qagent-llm
cargo test --offline
cargo fmt --all -- --check
cargo clippy --offline --all-targets -- -D warnings

cd ..\..
# 隔离宿主代理（宿主 no_proxy 含 [::1]，否则 httpx 构造 InvalidURL）
foreach($k in 'HTTP_PROXY','HTTPS_PROXY','ALL_PROXY','NO_PROXY','http_proxy','https_proxy','all_proxy','no_proxy'){ Remove-Item "Env:$k" -ErrorAction SilentlyContinue }
$env:PYTHONPATH = "src"
.venv\Scripts\python.exe rust\qagent-llm\tests\differential.py   # 本次复现 545/545
```

本次独立探针在 `%TEMP%\qa-review-llm`（`probe7.py`：`proxy_raw`/`gzip_raw`/`cert_dir`/`noproxy`/`deep`；临时 `rprobe` 仅调用 `qagent_llm` 公共 API）。唯一落盘文件为本 `REVIEW-3.md`。
