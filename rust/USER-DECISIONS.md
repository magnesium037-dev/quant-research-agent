# 待用户决定/批准（决策清单）

日期：2026-12-24 01:35（Asia/Taipei）。只列需要你拍板的事项；在你批准前不执行激活 bindings、waive、attest、改主线、合并 PR 等动作。数字截至本轮，最新以 `HANDOFF.md`/`MAP.md` 为准。**A1/C8/C10 已由 Rust 补丁+用例关闭（第 16–18 批）；app case 337→348；proposed bindings 288→297；残余 142→133；未执行任何 waive/激活/attest/main 操作；`app lift` 路线实测不适用，已备好经副本验证的手工纯 Rust cutover 补丁（未应用，见 §5）。**

## 1. obligations（`app lift` 的硬门槛）

现状：真实仓库 `obligations --check` = **684 block = 678 uncovered + 6 family**（未激活/未 waive/未 attest）；`rust/obligations-bindings.proposed.toml` 是 proposed（未激活），含 **297 条**绑定（**348-case** 快照验证：288 baseline 390/396 → 297 后 **381 uncovered / 387 block**，差集恰 9 条 C10，new-only 0）。`OBLIGATIONS-APPROVAL-SIMULATION.md` 第十五次模拟：批准 297 bindings + 248 waive + 6 family attest 后残余 **133 uncovered**（error 125 + export 7 + env 1），block 133，仍不能 lift。所有逐条证据在 `OBLIGATIONS-PROPOSAL.md` §1–§26；可达性、后续批次与残余处理在 `OBLIGATIONS-REACHABILITY.md` 与 `OBLIGATIONS-RESIDUAL-DRAFT.md`（最终版）。按用户影响分类见 `OBLIGATIONS-BY-USER-IMPACT.md`：**类别 1=0、类别 2=133（=当前全部残余：B116+C17）、类别 3=0**。

需批准/选择：

1.1 **绑定**：是否激活 `rust/obligations-bindings.proposed.toml` 为 `rust/obligations-bindings.toml`（**297 条**；第 18 批新增 9 条 C10 材料错误→case 绑定，前 288 条原样；含 1 条边界项 `materials.read_material:raise ValueError(result["error"])`，如认为它依赖 Python worker 包装层可剔除 →296；allocation 两条 warnings 捕获边界如按严格口径剔除则再 −2）。
1.2 **waive**：是否批准 **248 条** exact ids（39 组：out-of-scope 131、in-scope 常量 73、Feishu-only 8、内部候选 36；见 `OBLIGATIONS-PROPOSAL.md` §1–§4 与附录 A）。其中 `env:QAGENT_KNOWLEDGE_DIR`（1 条，录制 harness seam，运行期不读）建议加入 out-of-scope waive；批准后最终残余再 −1（133→132）。36 条内部候选是否按组 waive，还是逐条另议？另外 `OBLIGATIONS-RESIDUAL-DRAFT.md` 给出**第二批 waive 候选**：当前残余 133 = **A 0** + **B 建议 waive 116** + **C 需决策 17**（C1 6、C2 2、C3 2、C5 1、C9 6；C10 已关闭）；按用户影响即“类别 2：不影响功能、可安全豁免”（整批 133）。B116 为内部/被前置拦截/无调用者/死代码，按 10 组列了精确 id 与可复制命令（待批准，未执行）。
1.3 **attest**：6 个 family（export/command/flag/route/env/error-path）因 4 个不可读 JS/Node 文件与部分站点无法枚举，当前为 partial/unknown；是否批准按当前 fingerprint attest（`OBLIGATIONS-PROPOSAL.md` §5 / 模拟文档 ADRs 048–053 草案）。
1.4 **后续**：批准后执行顺序为：激活 297 bindings → 248(+1) 条 waive → 最后 6 family attest → 处理残余（B116 第二批 waive、C17 逐项决策或补 seam）使 `--check` 清零 → 纯 Rust cutover（**不用 `app lift` 工具**，见 §5 与 `LIFT-READINESS.md` §5：`app wire` 会重写 `units/mod.rs` 且 `strategy` bridge 是 stub；`main.rs` 三态检查循环）。当前残余 133 的精确处理见 `OBLIGATIONS-RESIDUAL-DRAFT.md`：A 已清零、C1–C9 中 C4/C6/C7/C8 已关、C10 第 18 批关闭（9 条 C10 绑定 + 新增 11 条 C10 case），余 B116 + C17（C1 6、C2 2、C3 2、C5 1、C9 6）；B 全 waive 后余 C17，地板约 **116–133**（推荐处理下界≈116；C9 暂缓 6 → 122–133）。第 18 批后 app cases **348**、两次全量 348/348；若不批准，工作继续保持 proposed、不激活。

## 2. GitHub 主线

- 默认分支 `feat/research-agent-mvp`（`77100c4`）与 `main`（`5285a2c`，PR #1 merge）分叉；Rust 工作全部在 `feat/rust-port`（本地=远端，自 `77100c4` 起 70+ 个提交，近期 CI 双平台 success）。
- 需决定：以哪条为主线；是否把 `feat/rust-port` 开 PR / 合入主线；是否加分支保护与 required checks。当前未动 `main` 与默认分支、未开 PR，详见 `rust/GITHUB-SYNC-REPORT.md`。

## 3. known-diff / 边界取舍（不阻塞当前进度，但影响“完全等价”声明）

- `qagent-data` ujson 随机数字 tie（约 0.3–0.66%）是否接受 known-diff，或移植 dtoa。
- `qagent-paper` 孤立 surrogate 规范化 U+FFFD；`qagent-llm` `https://` 代理协议下 raw-path 回退 reqwest、深嵌套固定阈值、`NO_PROXY=[::1]`、SOCKS；etflab socks/混合代理 quirk、旧 run engine 迁移（ADR-008/010）。
- `rust/app` 回退形态（第 17–18 批收口后）：已收口 `paper --`/嵌套前导 `--`/根 `--`、paper `step/run -- <token>`、缺 session ENOENT Python `[Errno 2]` 文案、>i64 int、非 Nd 数值、Python `repr(str)` 错误文案、Unicode Nd 负数、`episode run --`、C10 远程材料 9 错误路径等；348 个已录 case fallback=0（348a/b/c 全过，旧 337/302 哈希未变）。仍回退：非 UTF-8 argv；运行环境改 `PYTHONINTMAXSTRDIGITS` 非默认时 ≥4301 位整数。`COLUMNS`/TTY 宽度 ≠80 时 help 不重排（known-diff，非回退）。
- `trajectory`（gate 338/338 已过、未 wire）与 `qagent-episode` 内嵌 trajectory 子集的关系；`expert` bridge gate 阻断（app 已用直接端口，不依赖该 bridge）。
- InfoHub：video/ASR（需 yt-dlp/ffmpeg/本地 ASR 与真实公网，目前 `video_not_wired`）；DNS deadline/可取消 socket 未做；真实 Tauri/WebView2 原生窗口需真实登录桌面验证；`cleanup_owned` 未接入 PowerShell 实际清理主流程。MCP 映射已到 80/80（Rust 等价口径）。

## 4. 若只回一句“按推荐办”

推荐：批准 1.1–1.3（含 `env:QAGENT_KNOWLEDGE_DIR` waiver）与按用户影响分类的类别 2（**133 条，即 B116 + C17**）整批豁免；A1/C8/C10 已补丁+用例关闭、类别 3 归零；主线保持 `feat/rust-port`，按你的偏好开 PR 到指定主线并加 required checks；known-diff 先保留记录、不写 `[[size]]`/不掩盖；随后按 §5 应用手工 cutover 补丁（不再用 `app lift`）并归档 bridge 去留。

## 5. 纯 Rust 正式收尾路线（01:35 更新；仍未应用，等你点头）

- `app lift` 工具与当前手写前端架构不兼容：`app wire` 会重写 `rust/app/src/units/mod.rs` 并删掉手写 argparse 预检/命令路由（main.rs 将编译失败）；`strategy` bridge 大多是 stub（仅 `rank_momentum` 真实现）、`trajectory` bridge 未被 app 使用；`main.rs` 被改后 `app lift` 在“仍调用原版 / 不报告 fallback”检查间循环（详见 `LIFT-READINESS.md` §5）。
- 建议改走**手工纯 Rust cutover**：`rust/LIFT-CUTOVER.patch` 已生成（`main.rs` 去 `original` 引用与 kill switch、删 `src/original.rs`、7 个测试去 fallback-log 断言；未改 Python/obligations）。在临时副本验证：`cargo test` 66 unit + 11 integration 全过、纯二进制 `app replay --build` 302/302（fallback:null）、fmt 干净、真实仓库 `git apply --check` exit 0；cutover 后 `package-rust.ps1` 也 45 PASS/0 FAIL（7 文件 18,059,280 B / `qagent.exe` 17,707,520 B）；**尚未应用**。2026-12-23 23:00 更新：第 17 批后 app case 337（两次全量 337/337）；staging 同步最新修复+337 case 后纯二进制 `app replay --build` 337/337、app 测试 71+11 过。2026-12-24 01:35 更新：第 18 批 C10 后 **348**（348a/b/c 均 348/348、fallback 0/348）；C10 改动不触及补丁区块，`git apply --check` 仍 exit 0；应用前需按最终树重跑 staging/纯二进制复验与重打包（当前 01:10 包为未 cutover 构建：7 文件 18,232,848 B / `qagent.exe` 17,881,088 B / 45 PASS）。剩余回退仅非 UTF-8 argv、非默认 `PYTHONINTMAXSTRDIGITS`（`COLUMNS≠80` help 重排为 known-diff）。
- 批准后步骤：`git apply rust/LIFT-CUTOVER.patch` → 重建/测试/clippy → 全量 replay（348/348）→ 可选归档 4 个 bridge crate（`rust/expert`/`planning`/`strategy`/`trajectory`）→ `package-rust.ps1` + 无 Python 环境复验。obligations 账本清零仍按 §1 单独批准，与 cutover 独立。
