# 待用户决定/批准（决策清单）

日期：2026-12-23 12:55（Asia/Taipei）。只列需要你拍板的事项；在你批准前不执行激活 bindings、waive、attest、改主线、合并 PR 等动作。数字截至本轮，最新以 `HANDOFF.md`/`MAP.md` 为准。

## 1. obligations（`app lift` 的硬门槛）

现状：真实仓库 `obligations --check` = **684 block = 678 uncovered + 6 family**；`rust/obligations-bindings.proposed.toml` 是 proposed（未激活），含 **286 条**绑定（268-case 快照验证 286/286，uncovered 392、block 398）。`OBLIGATIONS-APPROVAL-SIMULATION.md` 第十三次模拟：批准 286 bindings + 248 waive + 6 family attest 后残余 **144 uncovered**（error 136 + export 7 + env 1），block 144，仍不能 lift。所有逐条证据在 `OBLIGATIONS-PROPOSAL.md` §9–§22；可达性、后续批次与残余处理在 `OBLIGATIONS-REACHABILITY.md` 与 `OBLIGATIONS-RESIDUAL-DRAFT.md`（最终版）。

需批准/选择：

1.1 **绑定**：是否激活 `rust/obligations-bindings.proposed.toml` 为 `rust/obligations-bindings.toml`（286 条，含 1 条边界项 `materials.read_material:raise ValueError(result["error"])`；如认为它依赖 Python worker 包装层，可剔除，变 285 条；allocation 两条 warnings 捕获边界如按严格口径剔除则再 −2）。
1.2 **waive**：是否批准 248 条 exact ids（39 组：out-of-scope 131、in-scope 常量 73、Feishu-only 8、内部候选 36；见 `OBLIGATIONS-PROPOSAL.md` §1–§4 与附录 A）。其中 `env:QAGENT_KNOWLEDGE_DIR`（1 条，录制 harness seam，运行期不读）建议加入 out-of-scope waive；批准后最终残余再 −1（144→143）。36 条内部候选是否按组 waive，还是逐条另议？另外 `OBLIGATIONS-RESIDUAL-DRAFT.md` 给出**第二批 waive 候选**：当前残余 144 = **A 可关 1**（`run_research` 实验预算耗尽，需 13 次回测、effects 大）+ **B 建议 waive 116** + **C 需决策 27**；B116 为内部/被前置拦截/无调用者/死代码，按 10 组列了精确 id 与可复制命令（待批准，未执行）。
1.3 **attest**：6 个 family（export/command/flag/route/env/error-path）因 4 个不可读 JS/Node 文件与部分站点无法枚举，当前为 partial/unknown；是否批准按当前 fingerprint attest（`OBLIGATIONS-PROPOSAL.md` §5 / 模拟文档 ADRs 048–053 草案）。
1.4 **后续**：批准后执行顺序为：激活 bindings → 248(+1) 条 waive → 最后 6 family attest → 处理残余（A1 实验预算高成本/转 C、B116 第二批 waive、C27 逐项决策或补 seam）使 `--check` 清零 → `app lift`（需 fallback=0、各单元 gate、资产/打包验证）。当前残余 144 的精确处理见 `OBLIGATIONS-RESIDUAL-DRAFT.md`（最终版）：A1（`run_research` 实验预算耗尽）、B116、C27（overflow 6、import 期 export 2、无调用者 export 2、env 1、`Invalid paper session parameters` 1、paper_data 6、materials 远端 9）；A 全关 + B waive 后余 C27，地板约 **116–143**（推荐处理下界≈116；C8+C9+C10 暂缓 132–143）。第 15 批已无低成本可达项；全部低成本可关义务已由第 1–14 批关闭（app cases 268、proposed bindings 286）。若不批准，工作继续保持 proposed、不激活。

## 2. GitHub 主线

- 默认分支 `feat/research-agent-mvp`（`77100c4`）与 `main`（`5285a2c`，PR #1 merge）分叉；Rust 工作全部在 `feat/rust-port`（本地=远端，自 `77100c4` 起 42+ 个提交，近期 CI 双平台 success）。
- 需决定：以哪条为主线；是否把 `feat/rust-port` 开 PR / 合入主线；是否加分支保护与 required checks。当前未动 `main` 与默认分支、未开 PR，详见 `rust/GITHUB-SYNC-REPORT.md`。

## 3. known-diff / 边界取舍（不阻塞当前进度，但影响“完全等价”声明）

- `qagent-data` ujson 随机数字 tie（约 0.3–0.66%）是否接受 known-diff，或移植 dtoa。
- `qagent-paper` 孤立 surrogate 规范化 U+FFFD；`qagent-llm` `https://` 代理协议下 raw-path 回退 reqwest、深嵌套固定阈值、`NO_PROXY=[::1]`、SOCKS；etflab socks/混合代理 quirk、旧 run engine 迁移（ADR-008/010）。
- `rust/app` 未认领 argparse 形态：`paper` 尾随 `--`、未映射 Unicode 数字块、超 i64 int、非 UTF-8 argv、复杂 Python repr 错误值、80 列静态 help；当前 203 个已录 case fallback=0。
- `trajectory`（gate 338/338 已过、未 wire）与 `qagent-episode` 内嵌 trajectory 子集的关系；`expert` bridge gate 阻断（app 已用直接端口，不依赖该 bridge）。
- InfoHub：video/ASR（需 yt-dlp/ffmpeg/本地 ASR 与真实公网，目前 `video_not_wired`）；DNS deadline/可取消 socket 未做；真实 Tauri/WebView2 原生窗口需真实登录桌面验证；`cleanup_owned` 未接入 PowerShell 实际清理主流程。MCP 映射已到 80/80（Rust 等价口径）。

## 4. 若只回一句“按推荐办”

推荐：批准 1.1–1.3（含 `env:QAGENT_KNOWLEDGE_DIR` waiver）；主线保持 `feat/rust-port`，按你的偏好开 PR 到指定主线并加 required checks；known-diff 先保留记录、不写 `[[size]]`/不掩盖；继续补 case/绑定把残余降到地板后再谈 lift 与清理。
