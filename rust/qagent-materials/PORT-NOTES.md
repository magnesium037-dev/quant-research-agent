# `src/qagent/materials.py` → `rust/qagent-materials` — direct pure-Rust port (ADR-007)

Status: direct port complete for the declared domain. Not a rust-anything bridged unit, no
`gate`/`known-diffs` waiver is used or claimed. Only new files under `rust/qagent-materials/`
were added; the Python source/tests, other agents' crates, and `rust/MAP.md` were not modified
by this work (`rust/MAP.md` already had an unrelated pending edit in the shared worktree).

## Public API (`qagent_materials`)

| Python | Rust |
|---|---|
| `read_material(location, allowed_files)` (sync) | `read_material(&str, &[PathBuf]) -> Result<MaterialDocument, MaterialError>` (safe inside/outside a tokio runtime) and `read_material_async(...)` |
| `_fetch(url)` | `Materials::fetch(&self, url) -> Result<Fetched, MaterialError>`; fetch-level timeout is `TimeoutError("Material download timed out")` |
| `_parse(body, content_type, location)` | `Materials::parse(&self, body, content_type, location)` (pure, offline) |
| module constants | `DEFAULT_MAX_BYTES` (10 MiB), `DEFAULT_MAX_TEXT` (1,000,000 code points), `DEFAULT_TIMEOUT` (20 s), `DEFAULT_MAX_REDIRECTS` (3); runtime-configurable via `Limits` |
| `allowed_files` / network policy | `Materials::new()` = production; `Options { limits, policy: IpPolicy, resolver: Arc<dyn Resolver>, tls: TlsMode }` for tests/fixtures |

Envelope: `MaterialDocument { items, source, fetched_at, warnings }`; `MaterialItem { title,
source_type, url, published_at, content, content_status, page?, paragraph? }`. Serialization
keeps Python's key order; `url`/`published_at` always serialize (`null` when absent);
`page`/`paragraph` are omitted when absent (matching `**locator`). `source_type` is
`external_material` / `user_material` / `community_lead`; `content_status` is `"full"`;
`fetched_at` uses Python `isoformat()` shape (`+00:00`, 6-digit microseconds only when non-zero).

Errors: `MaterialError { kind: ErrorKind::{Value, Timeout, Other}, message }`; `message()` is
`str(exc)` (for `Other`, the exception type name), `type_name()` is `ValueError`/`TimeoutError`/
other type name, and `agent_message()` reproduces what old `agent.py` recorded
(`str(exc)` for `ValueError` including `UnicodeDecodeError`; `"TimeoutError"` or type name
otherwise). Literal texts live in `qagent_materials::texts`.

Production hooks: `IpPolicy::public_only()` (default) and `SystemResolver` (`getaddrinfo`);
`IpPolicy::allow_loopback_for_tests()` + `StaticResolver` + `TlsMode::CustomRoots` are
test/offline-fixture only and never used by `Materials::new()`.

## Verified numbers (2026-12-20, Windows, rustc/cargo 1.99.1)

- `cargo fmt --check`: clean.
- `cargo clippy --all-targets -- -D warnings`: clean (0 warnings).
- `cargo test`: **17 passed, 0 failed** — 12 unit tests (policy/IP table, URL structure, path
  keys, resolver, fetched_at, location validation), 1 golden test (73 Python-frozen `_parse`
  cases), 4 integration tests (local HTTP redirects/size/encoding/status/timeout/headers,
  proxy-env bypass, TLS hostname+address pinning, local authorization/case/sync API).
- Python↔Rust differential (`tests/differential.py`, local files + local HTTP server only):
  **140/140 passed, 0 failed** — parse 73/73, local 17/17, HTTP 49/49, Python-side 1/1.
  Last run is recorded in `tests/golden/differential_last.json`.
- `tests/golden/parse_cases.json` is regenerated from the original implementation by
  `tests/make_goldens.py`; `cargo test --test golden` runs without Python.

Commands (repo root, repo venv):
```powershell
cd rust\qagent-materials
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --bins
cd ..\..
$env:PYTHONPATH='src'; .venv\Scripts\python.exe rust\qagent-materials\tests\make_goldens.py
$env:PYTHONPATH='src'; .venv\Scripts\python.exe rust\qagent-materials\tests\differential.py
```
This environment uses `rsproxy` and had to run `F:\环境\rust\cargo\bin\cargo.exe` directly
(the `npm-global\cargo.cmd` shim hung in the tool shell).

## Coverage mapping (`tests/test_materials.py` + task requirements)

| Requirement / old test | Evidence |
|---|---|
| unapproved path never touches filesystem | `policy::tests::authorization_never_touches_filesystem` (pure key check); `differential.py` patches `Path.resolve` to fail and confirms it is not called for `\\untrusted-host\share\report.pdf`; Rust `read_material` returns before any FS call |
| file authorization + external-instruction wording | differential `local_authorized_*` (exact path, case/forward-slash variant, `.` segment, `..` rejected, HTML/dir/missing rejected, size boundary) and `local_authorization_case_and_sync_api` |
| private/mixed DNS + URL structure | unit IP table + URL rules; differential HTTP `mixed_dns_blocked`, `empty_dns_blocked`, `loopback_literal_blocked`, credentials/`file:`/control-char URLs, redirect-to-private never connects |
| pinned TLS preserves hostname | `pinned_tls_verifies_hostname_with_pinned_address`: local CA+leaf TLS server on 127.0.0.1, `public.test` pinned via resolver; matching SAN succeeds, `other.test` SAN fails; no system DNS/network |
| redirect revalidates, size bounded | differential + Rust integration: 3 redirects succeed (4 requests), 4th refused, loop 4 requests, missing Location, redirect to `10.0.0.1` blocked with zero `/secret` requests; Content-Length > limit, streamed/chunked over limit, exact limit, 20-byte no-CL stream |
| HTML paragraphs + empty PDF | 73 golden parse cases include the exact source test (`Fact`/`Opinion`, xueqiu → `community_lead`), nested/empty numbering, article/main/body fallback, removal of script/style/noscript/nav/header/footer, entities/`&nbsp;`/comments, GBK/UTF-8-BOM/UTF-16/latin-1; PDF 1/2 text pages, blank pages, mixed pages, encrypted (empty and non-empty user password), corrupt/bad header |
| worker deadline + returned error text | read-level timeout: Python parent hard-kill contract (`TimeoutExpired` → `TimeoutError("Material fetch or parsing exceeded 20s")`) matches Rust `read_material` slow-header/slow-body; fetch-level timeout matches internal deadline text `"Material download timed out"`; worker error text propagation checked with `{"error":"blocked address"}`; differential also verifies blocked-DNS text |
| local HTTP service, no real network | `tests/http_local.rs` binds `127.0.0.1:0`; differential uses `ThreadingHTTPServer` on loopback and `StaticResolver`/patched `getaddrinfo`; proxy env points to a trap server and gets 0 hits; no public DNS/HTTP is used |

## Deliberate tightening vs Python 3.12.10 (security)

`IpPolicy::is_public` mirrors Python `is_global` (`_private_networks`/exceptions, CGNAT
`100.64/10`, `192.0.0.9/.10` exceptions, IPv4-mapped recursion, `2001:20::/28` etc.) and
**additionally blocks**: multicast `224.0.0.0/4` and `ff00::/8`, `192.88.99.0/24`, well-known
NAT64 `64:ff9b::/96`, deprecated IPv4-compatible `::/96`, and site-local `fec0::/10`.
Python 3.12.10 allowed the first four/`::/96`; this is intentional. Documented exceptions and
all listed vectors are asserted in `policy::tests::python_ip_table_vectors`.

## Uncovered / deviations / risks

1. **DNS pinning & timeout isolation.** Each hop resolves once (system `getaddrinfo` in
   `spawn_blocking`), requires *all* returned addresses to pass the policy, pins the first
   address with `ClientBuilder::resolve_to_addrs`, and never re-resolves. `url` IP literals are
   checked directly. A blocked getaddrinfo thread cannot be force-killed; the 20 s deadline
   stops waiting but the OS thread may linger. There is no worker subprocess: PDF/HTML parse
   runs in `spawn_blocking`, so a 20 s timeout returns `TimeoutError` but cannot abort an
   in-flight CPU/memory-heavy parse (old code hard-killed the worker). Memory/CPU isolation is
   therefore weaker; a malicious PDF/HTML can still consume resources before the final checks.
2. **Timeout text nuance.** Old Python could surface socket-level `"timed out"` (worker catches
   `TimeoutError`, parent turns it into `ValueError("timed out")`) or the internal deadline
   text, while parent hard-kill became `TimeoutError`. Rust normalizes to: `fetch` →
   `Timeout("Material download timed out")`; `read_material` → `Timeout("Material fetch or
   parsing exceeded 20s")` (`agent_message()` = `"TimeoutError"`). Covered by tests; exact
   timing race between Python socket timeout and parent kill is not reproduced.
3. **TLS.** `reqwest 0.13.5` uses `rustls` with the `ring` provider (`rustls-no-provider`)
   because `aws-lc-sys` does not build in this toolchain (MSVC `stdalign_check` + missing NASM);
   platform roots come from `rustls-platform-verifier`. Local TLS tests verify hostname match/
   mismatch and pinned address, but **do not capture ClientHello SNI** (success with a cert
   whose only SAN is `public.test` while connecting to pinned `127.0.0.1` plus mismatch
   rejection is the evidence). Real system-root trust, enterprise MITM roots, revocation,
   TLS version/cipher policy vs Python OpenSSL are untested.
4. **PDF text & errors.** `pdf-extract 0.12.1` (lopdf 0.42) vs pypdf: arbitrary PDFs may differ
   in line/space/order, ligatures, CID/ToUnicode, tables, damaged files. To align simple text
   PDFs, page text has leading/trailing CR/LF trimmed before the unstripped `MAX_TEXT` count;
   simple Helvetica fixtures match pypdf byte-for-byte. Encryption is rejected via lopdf
   `is_encrypted()`/`was_encrypted()` (trailer `/Encrypt` is consumed at load); pypdf rejects
   all encrypted PDFs too. Corrupt-PDF type name is a heuristic: starts `%PDF-` **and**
   contains `%%EOF` → `PdfReadError`, else `PdfStreamError` (matches the corpus; pypdf may
   distinguish other damaged cases). `pdf-extract` gets the whole 10 MiB input and returns all
   pages before our running per-page check, so text-expansion memory is not bounded
   incrementally. Panics are caught and mapped to the PDF error type.
5. **HTML parser & encoding.** `scraper 0.29`/html5ever vs BeautifulSoup `html.parser`:
   malformed markup (implicit closing, tables/foster parenting, `<template>`, SVG), `<title>`
   containing tags (RCDATA vs html.parser), and scripts inside `<title>` can extract
   differently. Literal CR in text is rewritten to `&#13;` before html5ever so CR/CRLF survive
   like BeautifulSoup (verified by golden `tail\r\nspace`). Byte decoding order: BOM → XML/
   `<meta charset>` → strict UTF-8 → `chardetng` → windows-1252; Python uses
   `charset_normalizer`. Golden encodings (UTF-8, BOM, GBK meta/http-equiv, UTF-16 BOM,
   latin-1 no meta) match; **invalid/undeclared bytes can differ** — probe: `bad \xff byte`
   yields Python `"bad ﹽ byte"` vs Rust `"bad ÿ byte"` (windows-1252 fallback), documented,
   not in strict golden. `Content-Type` charset is intentionally ignored (old code passed only
   bytes+`html.parser` to bs4).
6. **URL parser.** `url 2.5.9` is WHATWG; Python used `urlsplit`/`urljoin`. Extra pre-checks
   reject empty/backslash authorities (`http:///nohost`, `https://example.com\@127.0.0.1/`) and
   raw `<0x20` chars; validated hosts are the `Url` host actually used for DNS/TLS/connection.
   Exotic differences remain (IDNA 2003 vs UTS46, `%`-hosts, invalid port/invalid IPv6 error
   text mapped to the generic only-public text, exotic `Location` joins, path dot-segment
   normalization). `HTTP://...` correctly falls through to local authorization. No fragment is
   sent; `source` keeps the original string when there is no redirect, and uses `Url::join`
   serialization after redirects.
7. **HTTP library / headers.** `reqwest 0.13.5` with `http1_only`, `no_proxy`, `referer(false)`,
   `retry(never)`, no compression features, manual redirects; body is streamed (`chunk()`).
   Verified: `User-Agent: qagent/0.1`, `Accept-Encoding: identity`, no `Referer`, proxy env
   ignored. Content-Type/Encoding/Location/Content-Length are read latin-1 like `http.client`.
   Malformed `Content-Length` (e.g. `abc`) may be rejected by hyper before our Python-style
   `int()` parser, so that error text is not guaranteed (not in strict diff); negative/oversize
   and chunked/streamed limits are. Reqwest may add `accept: */*`/`host`; server fingerprints
   differ slightly. No cookies, no HTTP/2, no connection reuse (`pool_max_idle_per_host(0)`).
8. **Error mapping differences.** Network connect/TLS/protocol failures map to
   `Value("Document unavailable: network error")`; Python would expose type names such as
   `ConnectionRefusedError`/`SSLError`. DNS failure maps to `"gaierror"` (Python worker
   behavior). Local I/O maps `PermissionError`/`FileNotFoundError`/`OSError`; canonicalize
   failure maps to the local-kind message like Python `resolve(strict=False)`+`is_file`.
9. **Local files.** Authorization compares expanded raw paths with `PureWindowsPath`-style
   keys (case-insensitive Unicode lowercase, `/`+`\`, `.` collapsed, `..` preserved, UNC and
   `\\?\` drives handled, `~`/`~user` via `USERPROFILE`/`USERNAME`; Unix `~user` not resolved),
   **before** any FS call. After authorization `canonicalize` follows symlinks; `source` strips
   the Windows `\\?\` verbatim prefix. TOCTOU between auth and open remains as in Python.
   Non-UTF-8 filesystem paths are lossy (not tested); 8.3/long-path/symlink-allowed variants
   untested.
10. **Not covered:** real public internet/DNS/HTTPS; system certificate store; live DNS
    rebinding; SMB/UNC reachability; IDNA vectors; malformed HTML/PDF corpora; large
    documents/PDF bombs; invalid Content-Length variants; concurrency/cancellation; calling
    sync `read_material` for a remote URL from inside an async runtime (implemented via a fresh
    scoped thread, only local sync path is integration-tested); WSL/macOS/Linux path keys
    (unit-tested only on Windows; `#[cfg(not(windows))]` is minimal PosixPath key logic).
