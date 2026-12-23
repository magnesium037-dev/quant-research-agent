# GitHub 合并/分支核查（2026-12-23 00:03–00:12 +08:00）

只读核查（`gh` + `git ls-remote` + GitHub REST API），未修改远端。对象：`magnesium037-dev/quant-research-agent`。

## 结论

- **未发现 merge 被踢掉/PR 被关闭未合并/revert/分支被覆盖或删除的证据。** 仓库只有 3 个分支、1 个 PR（#1，已合并）、1 个 open issue（#2，非 PR）。
- 实际存在的是**主线分叉**：默认分支 `feat/research-agent-mvp`（`77100c4`）不包含 PR #1 的 merge commit `5285a2c`；`5285a2c` 只在 `main`（2026-10-12 合并，tree 与 PR head `aedd432` 相同）。默认分支与 `main` 各领先 1 个提交。
- 12 月全部 Rust 工作直接 push 到 `feat/rust-port`（22 个提交，最新 `f3bb6fb`），没有开 PR；远端 `feat/rust-port` 与本地一致。
- 本地 `main` 曾停在 `c532bb5`；本轮 `git fetch origin` 后 `origin/main=5285a2c`，本地 `main` 仍 `c532bb5`（未自动移动）。

## 分支/PR 事实

| ref | SHA | 说明 |
|---|---|---|
| `main` | `5285a2c` | PR #1 merge commit；parents `c532bb5` + `aedd432`；tree == `aedd432` |
| `feat/research-agent-mvp`（默认） | `77100c4` | 2026-12-19 sync 提交；与 `main` 分叉 ahead 1 / behind 1 |
| `feat/rust-port` | `f3bb6fb` | `77100c4` + 22 个 Rust 提交；无 PR；本地/远端一致 |

- PR #1：`feat: open-source qagent research CLI`，MERGED（2026-10-12），checks 4/4；无 closed-without-merge、无 revert、无 force-push、无 branch deletion、无 merge queue、无分支保护/ruleset。
- 默认分支至少自 2026-11-24 起为 `feat/research-agent-mvp`；`main` 自 2026-10-12 后未更新。
- `.merge-plan` 设计的是另建统一 `qa/` monorepo，与旧仓 PR/merge 流程无关；`E:\Users\Desktop\qa\.git` 不存在。

## CI 状态

- 自 `77100c4` 起 23 个 push run 全部 failure：Ubuntu success、Windows failure。
- Windows 失败先为 `tests/test_paper_cli.py::test_list_and_export_actual_item_count` 的路径比较（`C:/Users/runneradmin/...` vs `C:/Users/RUNNER~1/...` 8.3 短路径）；改为两侧 `Path.resolve()` 后，`uv run qagent --help` 又因 cp1252 控制台输出中文出现 `UnicodeEncodeError`。
- 两处均已修：测试路径比较（`tests/test_paper_cli.py`）+ `qagent.cli.main` 在非 UTF-8 流上 reconfigure 为 UTF-8（跳过 StringIO 测试捕获）；本地 `PYTHONIOENCODING=cp1252` 下 `--help` exit 0、Python 全量 **242 tests OK**。
- 推送 `51e5752` 后 CI run **51112127371**：`offline (ubuntu-latest)` success、`offline (windows-latest)` success，**双平台转绿**。

## 风险与建议

- 默认分支与 `main` 双主线：开 PR 不指定 base 会落到 `feat/research-agent-mvp`；建议用户决定以哪条为主线（若 `main` 为主线需 fetch/合并并切换默认分支），再决定开 PR 或合入。
- 仓库无分支保护/required checks，force-push/删分支不会被拦。
- 本地 `feat/rust-port` 工作已在远端；未提交改动在提交前只存在于工作树。
- 如需“防丢”，给主线加 protection/ruleset + required checks；若按 `.merge-plan` 建新 `qa/` 仓，先冻结本地工作树再迁移。

## 更新（2026-12-24 01:35）

- `feat/rust-port`：第 18 批 C10 提交 `b893bca`（app 层远程材料 fixture 接缝 + 11 条 case，337→348）已推送；文档/证据/obligations 更新见 `git log -1`；CI 待该提交后确认。
- 数字：348 cases（三次完整全量 348/348、fallback 0/348）；proposed bindings 297；sim 残余 133=A0+B116+C17（账目 744=66+297+248+133）；真实 `--check` 678 uncovered+6 family；未激活/未 waive/未 attest、未动 `main`；cutover 补丁未应用。

## 更新（2026-12-23 23:05）

- `feat/rust-port`：`f10d9da`（第 17 批：argparse 嵌套 `--`/paper marker/paper 缺失 session OSError 文案 + 35 条 case → 337）已推送；文档/证据/包记录提交见 `git log -1`；CI 待该文档提交跑完确认。
- 数字：337 cases、两次全量 337/337（fallback 0/337）；obligations 337-case 复核不变（288 bindings / 390 uncovered / 396 block；sim 142=A0+B116+C26）；真实 `--check` 678 uncovered + 6 family；未激活 bindings、未 waive、未 attest、未动 `main`，cutover 补丁未应用。

## 更新（2026-12-23 18:50）

- `feat/rust-port`：上轮已推 `c5aa64e`；本轮提交见 `git log -1`（302 cases / 回退形态收口 / LIFT 就绪度实测；无任何需批准操作），自 `77100c4` 起 **57+** 提交；本地与远端一致；仍无 PR、未触碰 `main`/默认分支。
- CI：`c5aa64e`（run 51287835178）双平台 success；本轮提交待跑。
- 其余结论不变：默认分支 `feat/research-agent-mvp` 与 `main` 分叉、无保护/required checks、无 force-push/删分支/revert 证据；主线与 PR 仍待用户决定（`USER-DECISIONS.md` §2）。

## 更新（2026-12-23 16:40）

- `feat/rust-port`：已推进至 `a2a2e34` 及本轮提交（270 cases / 288 bindings / 第十四次模拟 / A1+C8 Rust 补丁与 2 个新用例；最新 `git log -1`）；自 `77100c4` 起 **56+** 个提交；本地与远端一致；仍无 PR、未触碰 `main`/默认分支。
- CI：`a2a2e34`（只改文档）与近期 push 均双平台 success；本轮提交待跑。
- 其余结论不变：默认分支 `feat/research-agent-mvp` 与 `main` 分叉、无保护/required checks、无 force-push/删分支/revert 证据；主线与 PR 仍待用户决定（`USER-DECISIONS.md` §2）。

## 更新（2026-12-23 12:55）

- `feat/rust-port`：已推进至 `c3a709e` 及本轮提交（268 cases / 286 bindings / 第十三次模拟；最新 `git log -1`）；自 `77100c4` 起 **54+** 个提交；本地与远端一致；仍无 PR、未触碰 `main`/默认分支。
- CI：`c3a709e` 及近期 push（`a694e4c`/`a77db5c`/`3f5b780`）均双平台 success；本轮提交待跑。
- 其余结论不变：默认分支 `feat/research-agent-mvp` 与 `main` 分叉、无保护/required checks、无 force-push/删分支/revert 证据；主线与 PR 仍待用户决定（`USER-DECISIONS.md` §2）。

## 更新（2026-12-23 12:20）

- `feat/rust-port`：已推进至 `a694e4c` 及本轮提交（266 cases / 284 bindings / 第十二次模拟 / Unicode Nd 扩展；最新 `git log -1`）；自 `77100c4` 起 **52+** 个提交；本地与远端一致；仍无 PR、未触碰 `main`/默认分支。
- CI：`a694e4c`（run 51235777496）、`a77db5c`、`3f5b780` 等近期 push 双平台 success；本轮提交待跑。

## 更新（2026-12-23 11:25）

- `feat/rust-port`：已推进至 `a77db5c`（流式 fixture 对齐）及本轮提交（260 cases / 278 bindings / 第十次模拟；最新 `git log -1`）；自 `77100c4` 起 **48+** 个提交；本地与远端一致。仍无 PR、未触碰 `main` 与默认分支。
- CI：`3f5b780`（run 51227397244）、`a77db5c`（run 51228123674）双平台 success；此前 `0466b2b`、`45f531e` 等均 success。
- 其余结论不变：默认分支 `feat/research-agent-mvp` 与 `main` 分叉、无保护/required checks、无 force-push/删分支/revert 证据；主线与 PR 仍待用户决定（`USER-DECISIONS.md` §2）。

## 更新（2026-12-23 08:30）

- `feat/rust-port`：`f3bb6fb` 后持续推进至 `51da589`（203 cases / 227 bindings / 第六次模拟）及当前提交（220 cases / 240 bindings / 第七次模拟；最新 `git log -1`）；自 `77100c4` 起 **41+** 个提交；本地与 `origin/feat/rust-port` 一致。仍无 PR、未触碰 `main` 与默认分支。
- CI：`51da589` 及更早各轮 push 均双平台 success（最近已确认 `6e1d353` run 51195491384、`51da589` 待/已跑）；`8d2985d`/`6fba27f`/`adfa5ba` 等全部 success。
- 其余结论不变：默认分支 `feat/research-agent-mvp`（`77100c4`）与 `main`（`5285a2c`）分叉、无分支保护/required checks、无 force-push/删分支/revert 证据；主线选择与是否开 PR 仍待用户决定（见 `USER-DECISIONS.md` §2）。

## 检查依据

`gh repo view`、`gh api repos/.../branches`、`branches/{b}/protection`、`rulesets`、`merge-queue`、`pulls?state=all`、`pulls/1`、`issues/1/timeline`、`activity`、`compare/main...feat/rust-port`、`compare/main...feat/research-agent-mvp`、`commits/{sha}/check-runs`、`gh run view --log-failed`、`git ls-remote --symref origin HEAD`、`git branch -avv`、`git log --all --merges`、`git reflog --all`、`git fsck --unreachable --no-reflogs`。
