# `app lift` 就绪度与最短收尾清单（2026-12-23 16:55；只读/临时副本实测，未执行需批准操作）

**性质**：基于 `rust-anything` 文档、`app lift --help`、`map`/`log` 与在**临时副本** `%TEMP%\qagent-app-staging18` 上的一次 `app lift --json` 检查（exit 1，只读拒绝、副本未被改）。真实仓库未激活 bindings、未 waive、未 attest、未动 `main`。本轮用户要求先暂停需批准操作。

## 1. `app lift` 的硬条件（官方文档 + help）

- 跑之前：`app replay` 全部通过且 **fallback 0**、**每个单元 gate 通过**、obligations 清零（无未处理 obligation、family 已 attest、无 `...` 通配、obligations 文件有效）、glue 非 stub、main 不再调用原版。
- 动作：先在副本上 checklist（fmt、clippy `-D warnings`、各 unit 与 `rust/app` 测试、`DECISIONS.md` 命名 target 的构建/检查、运行时读的资产/目录不内嵌、最终纯二进制 replay）；移除 fallback 与 kill switch，把 unit crate 变成 `rust/app` 的普通库（去 cdylib/bindings/wrappers）；生成 `rust/app/tests/app_cases.rs`（trycmd 跑 `rust/app-cases`，跳过 trycmd 不能比的部分，`app replay` 仍覆盖）。它扫描 `rust/app` 与 unit crates 是否仍有启动进程/解释器（`Command::new`、`pyo3`、…）、仓库路径与原版入口。
- 成功才写回；原版 Python 不被改动；默认二进制不再回退。

## 2. 临时副本实测输出（`rust-anything app lift <staging18> --json`）

`lifted: false`，`replay: null`，`binary: null`，`checklist: []`，`units: []`，`stage: null`；4 条 blockers（要点）：

1. **`no unit is wired yet`**：要求先 `rust-anything app wire <repo> <unit> --command <name>`。当前 app 的 `rust/app/rust-anything.json` 是 `units: []`——所有胶水是手写 `rust/app/src/units/<命令>.rs`，**没有任何 bridge 单元通过 `app wire` 接入**。
2. **`src/main.rs was changed and still calls the original`**：要求**手工**删除 `mod original`、`original::report_fallbacks()`、`original::run` 后再 lift（因为 main.rs 是手写分发，lift 不自动改）。当前 `main.rs:2,9,33,56` 仍引用 `original`；`original.rs` 含 `python scripts/record_original.py` 与 ROOT 路径。删除后还需决定未认领形态在无 Python 时的 Rust 行为（报错文案/退出码）。
3. **678 obligations 未处理**：副本无 active bindings/waive/attest，所以是 678（export 249、command 4、flag 66、env 9、error-path 350）。按已批准方案（288 bindings 激活 + 248(+1) waive + 6 attest）后应为 **142**（= 当前残余：B116 + C26），仍需处理类别 2 的 142 条。
4. **6 families 未 attest**：`rust-anything obligations attest export command flag route env error-path --reason ...`（最后做）。

## 3. 额外风险/前置（文档 + 静态检查，需在副本验证）

- **4 个 bridge crate**：`rust/expert`（gate failed: size, runtime）、`rust/planning`（gate failed: size, literals）、`rust/strategy`（gate passed 354/354）、`rust/trajectory`（gate passed 338/338）；都是 pyo3 `cdylib` 脚手架、`enabled:false`、不在 app 依赖图。lift 会扫描 interpreter/pyo3 并转换 unit crate；建议 lift 前在副本试清：归档/删除这 4 个 crate，或明确保留 1 个通过 gate 的用于 `app wire`。
- **`app wire` 怎么满足**：候选 `strategy` / `trajectory`（gate passed）。`app wire . strategy --command <命令>` 会把该命令路由到 `rust/app/src/units/strategy.rs` glue（可调 `strategy::port` 与其它 crate），之后 lift 把 `rust/strategy` 转成普通库。需先在副本试：选哪个命令、glue 如何保持 270+ case 行为不变、`strategy::port` 是否真正参与；以及不指定 `--command` 是否能满足 “unit wired” 且无行为变化（未验证）。
- **`DECISIONS.md` 命名 target**：ADR 提及 InfoHub/etflab/桌面等目标；lift checklist 的 “every target named in rust/DECISIONS.md built or checked where it is installed” 具体口径需在副本实测（若把 InfoHub/etflab 路径当 target 会缺目录）。
- **未认领回退形态**：本轮 `app-fallback-fix`（`argparse/pynum/paper/plan/episode.rs`，未提交）已收口 9 种 `paper --` 形态（7 成功 + 2 为 argparse `unrecognized arguments: --`）、`paper`/`episode` 负 ID 与 limit/steps 校验顺序、>i64 整数（含 4300/4301 位上限）、非 Nd 数值字符、Python `repr(str)` 错误文案（引号/反斜杠/控制/非 ASCII/emoji）、Unicode Nd 负数、`episode run --` 等；189 个探针输入与 Python 字节一致、fallback 0（`%TEMP%\app-fallback-probe\`），第 16 批补录代表 case。**仍回退**：非 UTF-8 argv（Windows 一般无）、`paper step/run` 的 `-- --help` 等非负数字面量 `--` 后形态、运行环境改 `PYTHONINTMAXSTRDIGITS` 非默认时 ≥4301 位整数、少数未列目标的非常规形态；`COLUMNS≠80` help 重排 known-diff（非回退）。lift 删除 Python 兜底后这些形态不再回退，需 Rust 自己给确定性行为。
- **lift 产物**：`rust/app/tests/app_cases.rs`（trycmd；跳过的 case 由 `app replay` 覆盖）、`rust/lift-commit.json`、`audit.jsonl`；之后重跑 `scripts/package-rust.ps1`（45 PASS 应保持）与纯二进制 `app replay`，并更新 `replay-report.md`。

## 4. 最短正式收尾顺序（建议，等用户批准）

1. 批准并执行 obligations：288 bindings 激活（先定 `read_material` 边界项、allocation 2 条口径）→ 248(+1) waive → 6 attest → 类别 2 的 142 条（整批批准或逐项）→ `--check` 0。
2. **副本**演练 `app wire`（strategy/trajectory + 一个命令，或空命令可行性）与 4 个 bridge crate 的归档/清理；决定 `main.rs`/`original.rs` 移除后未认领形态的 Rust 行为；收口剩余回退形态（本轮 `app-fallback-fix` 进行中）并补 case。
3. `app lift` 副本验证（含 checklist、DECISIONS targets、trycmd 跳过项、纯二进制 replay）。
4. 真实仓库 `app lift` → 纯二进制 `app replay` + `cargo test` + `package-rust.ps1` → 按用户选择合并主线/开 PR、打 tag。
