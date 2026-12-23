# 待用户决定/批准（决策清单）

日期：2026-12-23 08:05（Asia/Taipei）。只列需要你拍板的事项；在你批准前不执行激活 bindings、waive、attest、改主线、合并 PR 等动作。数字截至本轮，最新以 `HANDOFF.md`/`MAP.md` 为准。

## 1. obligations（`app lift` 的硬门槛）

现状：真实仓库 `obligations --check` = **684 block = 678 uncovered + 6 family**；`rust/obligations-bindings.proposed.toml` 是 proposed（未激活），含 **227 条**绑定（203-case 快照验证 227/227）。`OBLIGATIONS-APPROVAL-SIMULATION.md` 第六次模拟：批准 227 bindings + 248 waive + 6 family attest 后残余 **203 uncovered**（error 189 + export 13 + env 1），block 203，仍不能 lift。所有逐条证据在 `OBLIGATIONS-PROPOSAL.md` §9–§15；可达性与后续批次在 `OBLIGATIONS-REACHABILITY.md`。

需批准/选择：

1.1 **绑定**：是否激活 `rust/obligations-bindings.proposed.toml` 为 `rust/obligations-bindings.toml`（227 条，含 1 条边界项 `materials.read_material:raise ValueError(result["error"])`；如认为它依赖 Python worker 包装层，可剔除，变 226 条）。
1.2 **waive**：是否批准 248 条 exact ids（39 组：out-of-scope 131、in-scope 常量 73、Feishu-only 8、内部候选 36；见 `OBLIGATIONS-PROPOSAL.md` §1–§4 与附录 A）。其中 `env:QAGENT_KNOWLEDGE_DIR`（1 条，录制 harness seam，运行期不读）建议加入 out-of-scope waive；批准后最终残余再 −1（203→202）。36 条内部候选（KeyboardInterrupt/SystemExit/ArithmeticError 不变量/防御性 raise/无调用者等）是否按组 waive，还是逐条另议？
1.3 **attest**：6 个 family（export/command/flag/route/env/error-path）因 4 个不可读 JS/Node 文件与部分站点无法枚举，当前为 partial/unknown；是否批准按当前 fingerprint attest（`OBLIGATIONS-PROPOSAL.md` §5 / 模拟文档 ADRs 048–053 草案）。
1.4 **后续**：批准后执行顺序为：激活 bindings → 248(+1) 条 waive → 最后 6 family attest → 继续第 8/9 批 case+绑定与逐项 waive 使 `--check` 清零 → `app lift`（需 fallback=0、各单元 gate、资产/打包验证）。预计残余的可关闭项与只能 waive 的“地板”（约 85–95 条：83 internal error + 2 无调用者 export + env 1 + 3 overflow + 2 import 期决策）见 `OBLIGATIONS-REACHABILITY.md` §4–§6。若不批准，工作继续保持 proposed、不激活。

## 2. GitHub 主线

- 默认分支 `feat/research-agent-mvp`（`77100c4`）与 `main`（`5285a2c`，PR #1 merge）分叉；Rust 工作全部在 `feat/rust-port`（本地=远端，自 `77100c4` 起约 40 个提交，近期 CI 双平台 success）。
- 需决定：以哪条为主线；是否把 `feat/rust-port` 开 PR / 合入主线；是否加分支保护与 required checks。当前未动 `main` 与默认分支、未开 PR，详见 `rust/GITHUB-SYNC-REPORT.md`。

## 3. known-diff / 边界取舍（不阻塞当前进度，但影响“完全等价”声明）

- `qagent-data` ujson 随机数字 tie（约 0.3–0.66%）是否接受 known-diff，或移植 dtoa。
- `qagent-paper` 孤立 surrogate 规范化 U+FFFD；`qagent-llm` `https://` 代理协议下 raw-path 回退 reqwest、深嵌套固定阈值、`NO_PROXY=[::1]`、SOCKS；etflab socks/混合代理 quirk、旧 run engine 迁移（ADR-008/010）。
- `rust/app` 未认领 argparse 形态：`paper` 尾随 `--`、未映射 Unicode 数字块、超 i64 int、非 UTF-8 argv、复杂 Python repr 错误值、80 列静态 help；当前 203 个已录 case fallback=0。
- `trajectory`（gate 338/338 已过、未 wire）与 `qagent-episode` 内嵌 trajectory 子集的关系；`expert` bridge gate 阻断（app 已用直接端口，不依赖该 bridge）。
- InfoHub：video/ASR（需 yt-dlp/ffmpeg/本地 ASR 与真实公网，目前 `video_not_wired`）；DNS deadline/可取消 socket 未做；真实 Tauri/WebView2 原生窗口需真实登录桌面验证；`cleanup_owned` 未接入 PowerShell 实际清理主流程。MCP 映射已到 80/80（Rust 等价口径）。

## 4. 若只回一句“按推荐办”

推荐：批准 1.1–1.3（含 `env:QAGENT_KNOWLEDGE_DIR` waiver）；主线保持 `feat/rust-port`，按你的偏好开 PR 到指定主线并加 required checks；known-diff 先保留记录、不写 `[[size]]`/不掩盖；继续补 case/绑定把残余降到地板后再谈 lift 与清理。
