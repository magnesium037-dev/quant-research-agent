# `rust/qagent-llm` 第四次独立复审（REVIEW-4）

日期：2026-12-22。范围：REVIEW-3 的 P1-1（raw-path 代理绕过）/P1-2（raw-path gzip）修复验证、是否引入回归，以及独立找新差异。只读复审：未改源码/tests/录制/MAP/原 Python，未 commit/push；`git status -- rust/qagent-llm` 仅本文件。

独立复现（本机，隔离宿主代理环境后）：
- `cargo test --offline`：**77 passed**（51 lib + 1 golden + 20 loopback + 5 TLS；0 failed）。
- `tests/differential.py`（清空宿主代理变量；宿主 `no_proxy` 含 `[::1]`）：**545/545 matched**；golden `expected.jsonl` 940,951 字节，SHA-256 `EDA4E1393E15702A94228BC522529278BCE0DBF92B9139D067ED35FB52166009`，运行后未变（未改录制变绿）。
- 独立探针：真实 Python 3.12.10 + openai 2.54.0 + httpx 0.28.1 + loopback 代理/TLS；Rust 用临时 `rprobe` 调用 `qagent_llm::client_from_env()`；临时脚本在 `%TEMP%\qa-review-llm`，不入仓。

## 结论

**P1-1、P1-2 已真实修复并与 Python 对齐，未发现新的 P1 级回归；可作为默认链路放行（附已知差异清单），但不应宣称 100% 等价。** 剩余差异集中在既有边界（HTTPS raw-path、深嵌套阈值、`SSL_CERT_DIR` subject-hash、`NO_PROXY=[::1]`、SOCKS、取消默认时序）以及 raw-path 编码叠加等 P3 边缘；其中 `qagent-agent` 本轮已接上 `model_value`/`ClientOptions`/`cancel_after_chunk` 接口，`model` 非字符串与代理/CA 注入在默认链路可用，但默认 `cancel_after_chunk` 仍为 prompt 取消（与 Python 精确时序不同，需用户确认或调用方 opt-in）。

## 已验证对齐（独立复核）

### P1-1 raw-path + 代理（已修，独立复现）

- 场景：本地认证代理 `HTTP_PROXY=http://user:pass@127.0.0.1:<proxy>`，目标 `http://127.0.0.1:<closed>/v1/%2e%2e/final`（`%2e%2e` 保留），`NO_PROXY=""`。
- 捕获结果（Python vs Rust 完全一致）：
  - 第一跳：`POST http://127.0.0.1:<closed>/v1/%2e%2e/final/chat/completions HTTP/1.1`，`Host: 127.0.0.1:<closed>`，`Proxy-Authorization: Basic dXNlcjpwYXNz`，`Authorization: Bearer sk-...`，`Accept-Encoding: gzip, deflate`；请求体 60 字节。
  - 代理回 `302 Location: /v1/%2e%2e/second?q=%2E`（相对、带 query）；第二跳双方都发 `GET http://127.0.0.1:<closed>/v1/%2e%2e/second?q=%2E HTTP/1.1`，带 `Proxy-Authorization` 与同源 `Authorization`，保留 `Content-Type`（httpx 行为），raw `%2e%2e`/`%2E` 未被归一化。
  - 第二跳响应为 `Transfer-Encoding: chunked` + `Content-Encoding: gzip`：双方都成功解码并返回 `proxy-chain`。
- `NO_PROXY=127.0.0.1`：Python 与 Rust 都绕过代理（代理命中 0），直连关闭端口 → `APIConnectionError`；`NO_PROXY=127.0.0.1:<port>` 由 loopback 测试覆盖。
- 请求头差异（既有、非本轮回归）：Rust 无 `User-Agent`/`X-Stainless-*`，发送 `Connection: close`；Python 为 `OpenAI/Python 2.54.0` + `X-Stainless-*` + `Connection: keep-alive`。当前代理/服务端可见的语义字段（方法、absolute-form target、Host、Proxy-Authorization、Authorization、Accept-Encoding、Content-Type、Content-Length）一致。

### P1-2 raw-path + gzip/deflate（已修，独立复现）

- 独立测试：目标 `http://127.0.0.1:<port>/v1/%2e%2e/final`，服务端回 `Content-Encoding: gzip`（非流式）。Python 与 Rust 都成功返回 `gz-ok`，且服务端看到的请求行/`Host`/`Accept-Encoding` 相同；上一轮的 `UnicodeDecodeError: 0x8b` 不再出现。
- raw-path + `Transfer-Encoding: chunked` + `gzip`（代理链第二跳）：双方都正确解码（见上）。
- raw-path 429 + gzip 错误体、raw-path gzip SSE、raw-path deflate：由 `loopback_test` 新增 5 项覆盖并通过（本机 20 项 loopback 全过）；代码路径 `post()`/`post_stream()` 对 `FinalResponse::Raw` 统一调用 `decode_raw_content_encoding`（`transport.rs:1474-1484,1513-1520`），`decode_gzip` 用 `MultiGzDecoder`、`decode_deflate` 保持 zlib→raw 回退。
- 常规 reqwest 路径的 gzip/deflate/raw-deflate 行为未回退（TLS/loopback 测试通过）。

### 其他本轮修复

- **`NO_PROXY=localhost:8080`**：Rust 现按原始条目判断：`localhost` 保持 exact，`localhost:8080` 变为 `*localhost` + port 8080；`transport.rs:1994-2001` 单测与 httpx `URLPattern("all://*localhost:8080")` 对 `http://sub.localhost:8080` 的匹配一致（本机用 httpx 复核 `URLPattern.matches` 为 True）。
- **`NO_PROXY` 默认端口**：独立复核 httpx `URL.port` 对 `http://host:80`/`https://host:443` 返回 `None`，因此 `NO_PROXY=host:80` 模式不匹配默认端口；Rust `target_parts` 用 `url::Url::port()`（默认端口为 `None`）+ 模式端口比较，与 httpx 一致（未发现新差异）。
- **`qagent-agent` 默认链路接线（独立 grep）**：`RunOptions` 现含 `model_value`、`client_options: ClientOptions`、`cancel_after_chunk`；`loop_.rs` 的非流式 `ChatRequest::new(...).with_model_value(...)`、流式 `streamed_request(...).with_model_value(...)`、`probe_tools(client, model.into())` 均携带原始 model；`client_from_config(config, client_options)` 使代理/TLS/超时可达；配置 `config.model` 的原始 `Value` 会流入 `model_value`（`loop_.rs:776-781,1075-1093`）。因此 REVIEW-3 的 P1-3“非字符串 model / 注入选项”已基本落地。
- **剩余默认链路口径**：`RunOptions::default()` 的 `cancel_after_chunk: None` 仍落到 prompt 取消（`false`），`app` 调用方未设置；若要精确 Python 时序需调用方/配置 opt-in。`app` 未注入自定义 `ClientOptions`（crate 接口已就绪）。

## 新发现 / 剩余差异

### P2-1 HTTPS raw-path 仍是真实边界（含 base URL，不只重定向）

- `raw_hop_target` 只对 `http` 返回 `Some`（`transport.rs:1106-1126`）；而 `endpoint.rs` 对 HTTPS 也会保留 `%2e%2e`/`\` 到 endpoint。于是 `https://host/v1/%2e%2e/final`（或 HTTPS 重定向到含 `%2e%2e`/`\` 的路径）在 Python 中请求行保留 `/v1/%2e%2e/final/chat/completions`，Rust 交给 reqwest/`url` 后变成 `/final/chat/completions`。FIX-NOTES 与 loopback 测试已把它列为已知边界；本轮 TLS 端到端探针未在时限内完成（本地 TLS 探针握手/超时问题），故为代码+测试级确认，未独立抓包复现。
- 影响：HTTPS 网关/重定向路径中若含 `%2e`/`\`（少见但可能是安全网关/路径规范化场景），行为与 Python 不同；普通 HTTPS 路径不受影响。
- 建议：保留已知差异或后续补 rustls raw HTTP/1.1 hop；在用户可见文档/验收矩阵明示“HTTPS raw-path 不保留”。

### P2-2 深嵌套阈值仍与调用栈耦合（REVIEW-3 未修）

- pyjson 仍用固定 `bytes 2995 / str 2997`；上一轮独立实测：普通 `.venv` 脚本 `json.loads(bytes/str)` 到 N=2997 成功、2998 才 `RecursionError`；Rust nonstream（bytes）N=2995 成功、2996 起 `RecursionError`。在 `qagent-agent` 实际调用栈下边界还会再移动。栈溢出崩溃已由迭代 drop/深度护栏修复，但 `RecursionError` 阈值与异常文案在非差分帧深度下不能保证一致。
- 建议：在 `run_research` 实际栈深度/普通脚本深度各补 2994..2999 case，或把深嵌套 `RecursionError` 明列为已知差异；不要依赖固定常数宣称等价。

### P2-3 `SSL_CERT_DIR` 不校验 subject-hash（REVIEW-3 未修）

- `is_openssl_hash_name` 只匹配 `<8hex>.<digits>`，`load_hashed_cert_dir` 对所有匹配文件解析并信任（`transport.rs:699-765`）；不校验文件名 hash 是否等于证书 subject hash。FIX-NOTES 已记录：Python/OpenSSL 对 fixture CA 信任 `2bf68920.0`、拒绝 `99bed9be.0`，而 Rust 会信任任何合法证书放在任一 `<8hex>.<n>` 名下。现有测试只放 `deadbeef.0` 的“非证书”内容，未覆盖“合法 CA 放错 hash 名”。端到端 TLS 探针本轮未完成，属代码+既有证据级发现。
- 风险：`SSL_CERT_DIR` 指向共享/可写目录时，Rust 可能比 Python 多信任错名 CA；正常系统 CA 目录（hash 正确）不受影响。
- 建议：至少补“合法 CA 放错 hash 名”TLS case 并记录预期差异；长期可按 FIX-NOTES 所述实现 canonical subject hash 校验。

### P2-4 `NO_PROXY` 含 `[::1]`：Python 构造失败、Rust 继续（宿主实况，未修）

- 宿主 `no_proxy=...,::1,[::1]`；真实环境（不剥离代理变量）下 Python `httpx.Client`/`agent.client_from_env()` 对 `NO_PROXY=[::1]` 或 `[::1]:8080` 抛 `InvalidURL: Invalid port: ':1]'`；Rust 正常构造并请求。差分通过清空代理变量绕开了该差异。属“Rust 更可用”的偏离，但严格对拍时状态不同（Python 在构造期失败，`run_research` 记 `InvalidURL`）。
- 建议：保留用户可见说明；加“不剥离环境”的专项隔离 case，避免今后误以为已等价。

### P3-1 raw-path 编码叠加/多成员 gzip 与 httpx `MultiDecoder` 不一致

- `decode_raw_content_encoding` 只取第一个受支持的 `Content-Encoding` 并单一解码（`transport.rs:1647-1681`）；httpx `_get_content_decoder` 把**所有**受支持编码组成 `MultiDecoder`，按逆序逐个解码。`Content-Encoding: gzip, deflate`（或 `gzip, gzip`）时：httpx 两层都解开，Rust 只解第一层，剩余压缩字节会进 JSON/SSE 解码 → `JSONDecodeError`/`UnicodeDecodeError`。
- `decode_gzip` 用 `MultiGzDecoder`（解所有 gzip 成员），httpx `GZipDecoder` 单个 `decompressobj` 只产出第一个成员（忽略后续成员）；拼接 gzip 响应时两边结果不同（极边缘）。
- 建议：raw 解码按 `MultiDecoder` 顺序处理所有受支持 encoding（或明确只支持单层并文档化）；补 `Content-Encoding: gzip, deflate` 及拼接 gzip case。reqwest 路径同样只看 `deflate` 单编码（gzip 由 reqwest 解一层）——叠加编码在两条路径都不完整。

### P3-2 raw 错误体解码顺序/上限

- raw 非 2xx：先把**传输字节**截断到 4 MiB，再 gzip/deflate 解码（`transport.rs:1477-1483`）；reqwest 路径是 reqwest 解码后（gzip）再由 `read_response_bytes` 截断已解码 body。gzip 错误体 >4 MiB 时 raw 会在压缩流中途截断 → 解码失败 → `APIConnectionError`，而非 Python 的状态错误类；另压缩炸弹解压后无上限。建议对解码后错误体再限长或先完整解码再截断；补 >4 MiB gzip 错误体 case（低频但可构造）。

### P3-3 SOCKS / `ProxyOverride` / 取消默认（边界）

- **SOCKS**：本机 httpx 在构造期对 `socks5://` 抛 `ImportError`（缺 `socksio`）、`socks4://` 抛 `ValueError("Unknown scheme for proxy URL")`；Rust（reqwest 无 `socks` feature）在 `build_client` 映射为 `InvalidURL`。两边都失败于构造期，但类名/可见文本不同（Python `ImportError`/`ValueError` 原文 vs Rust `InvalidURL`）；若 Python 环境装了 `socksio` 则行为差异更大（Python 可用、Rust 不可用）。FIX 已列为未支持，建议在已知差异表明确列出构造期错误类差异。
- **`ProxyOverride`**：CPython `getproxies_registry()` 不把它作为 `no_proxy` 暴露，Rust 也不读；本项两边一致（FIX 结论正确）。
- **注册表代理**：仍仅解析单测；本机有环境代理未走注册表。`REG_EXPAND_SZ` 未展开、`read_proxy_env` 用 `std::env::vars()`（非 Unicode 环境变量会 panic，建议 `vars_os`）、SOCKS 注册表项在 reqwest 侧失败，均为未测边界。
- **取消**：`cancel_after_chunk` opt-in 模式与默认 prompt 模式测试通过；首块到达前 cancel 的精确时序、写/pool 超时仍无 Rust 对应。默认链路仍为 prompt 取消，需用户接受或调用方 opt-in。
- **请求头/编码**：Rust 仍无 `User-Agent`/`X-Stainless-*`、`Connection: close`（raw/非 raw 默认 reqwest 连接池）；raw 请求头按 UTF-8 写（内部头均 ASCII）；`DeflateByteStream` 仍整体缓冲（deflate SSE 非流式增量）。属既有边界。
- **IDNA**：`ς.com` 等 UTS-46/IDNA2008 分歧未处理（FIX 已列）；本轮未新增复核。
- **异常体 `error.code`/`type` 为 list/dict**：`safe_diagnostic` 返回 `None`，Python pilot 会抛 `TypeError`；刻意更安全，文档已列。

## 是否建议作为默认链路

**有条件建议：可以作为默认链路放行。** 理由：
1. REVIEW-3 的两个 P1 回归（raw-path 代理绕过、raw-path gzip）已独立验证修复，代理 absolute-form/auth、`NO_PROXY` bypass、redirect 链、chunked+gzip 均与 Python 对齐；常规 reqwest 路径、NO_PROXY host:port/CIDR/*、localhost:8080、deflate、545/545 差分与 77 项测试无回退。
2. 本轮未发现新的 P1；默认链路（`qagent-agent`）已携带 raw `model_value` 与 `ClientOptions`，非字符串 model 与代理/CA 注入可用。
3. 放行时应附用户可见“已知差异”清单并保留后续项：
   - HTTPS raw-path（`%2e%2e`/`\` 路径被归一化；base URL 与 redirect 都受影响）；
   - 深嵌套 `RecursionError` 阈值随调用栈移动（固定 2995/2997）；
   - `SSL_CERT_DIR` 不校验 subject hash（错名合法 CA 会被 Rust 信任，Python 拒绝）；
   - 宿主 `NO_PROXY` 含 `[::1]` 时 Python 构造期 `InvalidURL`、Rust 正常；
   - 默认 `cancel_after_chunk=false`（prompt 取消，非 Python 精确时序）；
   - SOCKS 代理、叠加 `Content-Encoding`、>4MiB gzip 错误体、raw HTTPS/1xx/HTTP2、`User-Agent`/`X-Stainless` 头缺失。
4. 若“默认链路”要求覆盖 **HTTPS 内网/自签网关 + `%2e%2e`/`\` 路径 + 自定义 CA 目录**，则需先补 HTTPS raw-path 与 `SSL_CERT_DIR` hash 校验再放行；常规 HTTPS + 无 raw 路径 + 标准 CA 场景现在即可用。

### 建议新增/保留 case

1. raw-path + 代理：auth Basic（user/pass、百分号编码）、`NO_PROXY=host:port`、302 相对+query 链、chunked+gzip 200/429、gzip SSE、deflate；以及 **HTTPS + 代理 CONNECT + raw path**（当前回退 reqwest，需断言归一化差异）。
2. `Content-Encoding: gzip, deflate` / `gzip, gzip`（raw 与 reqwest 路径）；拼接 gzip；>4MiB gzip 错误体。
3. 深嵌套 N=2994..2999，在普通脚本帧深度与 `run_research` 实际栈深度各跑一遍。
4. `SSL_CERT_DIR`：`2bf68920.0`（信任）、`99bed9be.0`（Python 拒绝/当前 Rust 信任）、`deadbeef.0` 合法 CA。
5. `NO_PROXY=[::1]`（不剥离宿主环境）与 `localhost:8080` 子域；`NO_PROXY=127.0.0.1:80` 默认端口（两边都不绕过，锁行为）。
6. `socks5://`/`socks4://` 代理构造期错误类对拍；`agent`/`app` 默认 `cancel_after_chunk` 与 opt-in 集成。
7. 默认链路集成：`model: 7` 请求体、`ClientOptions` 注入 TLS CA/代理、`probe_tools` 原始 model。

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

独立探针：`%TEMP%\qa-review-llm\probe8.py`（`proxy_chain`：认证代理+absolute-form+302 链+chunked gzip+NO_PROXY；`https_raw`/`cert_dir` 因本地 TLS 探针握手/超时未取得干净对照；`misc` 用 httpx 直接核对 `NO_PROXY`/`URLPattern`/SOCKS 构造行为）、`probe7.py`（`proxy_raw`/`gzip_raw` 独立复测通过）、临时 `rprobe` 仅调用公共 API。唯一落盘文件为本 `REVIEW-4.md`。
