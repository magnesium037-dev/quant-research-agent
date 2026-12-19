# 会话记忆与状态维护

本地单 Agent 使用摘要压缩与 MemGPT 式分层上下文管理。借鉴的是 [MemGPT 论文](https://arxiv.org/abs/2310.08560) 的有限工作上下文、外部记录和受限记忆工具，不引入 MemGPT 运行时或额外代理。

## 分层与权限

- 近期对话：完整问题和已校验报告，模型上下文预算 12000 字符。
- 滚动摘要：压缩移出窗口的旧对话，与已有摘要递归合并，最多 4000 字符。模型摘要只作会话线索；失败时明确退回带截断标记的摘录，原文仍在 runs/events。
- 工作状态：目标、约束、已作决策、已完成事项、未决问题和下一步。模型通过 `update_working_state` 在本轮更新；这是可修订的会话状态，不是已批准的个人事实。
- 长期记忆：继续使用 pending/approved/rejected；只有人工批准项可跨新会话使用。摘要和工作状态不自动晋升长期记忆，不能证明当前持仓、成交、市场事实或文件授权。
- 召回：现有 `list_runs` / `get_run` 按需读取原记录，旧引用仍不是本轮证据。

## 数据与生命周期

每轮结果在 SQLite `runs.result.working_memory` 中保存版本化快照：schema_version、session_id、run_id、parent_run_id、updated_at、run_status、summary、state、recent_turns 和 warnings。沿 parent_run_id 恢复；分支继承父快照，新会话从空状态开始。不同飞书会话沿各自已绑定会话的 parent 恢复。

每轮同时在 `QAGENT_HOME/memory/<run_id>.json` 和 `.md` 导出结构数据与可读文本；SQLite 是恢复依据，导出文件不能绕过审批。导出失败须可见，原记录保留，可用 `qagent memory export RUN_ID` 重建。`qagent memory state RUN_ID` 或本地 `/state` 查看当前状态；`/memory` 继续管理长期候选。

压缩调用使用相同模型、超时、取消和每轮最多 12 次请求的预算，不附加外部工具。输入只包含既有摘要和待压缩旧对话；新问题原样保留。状态更新使用固定字段和长度限制，替换指定字段以便清除过时约束或纠正旧决策。状态更改、压缩方法和失败原因留档；不保存推理内容或密钥。

## 离线验收

合成历史与假模型验证：压缩后早期线索保留、近期完整轮次和当前问题不被改写、递归摘要、失败回退、取消/请求预算、状态纠正与清空、重启/分支/新会话隔离、长期审批边界、文本与 JSON 一致、导出失败恢复、密钥脱敏；Textual `run_test` 验证 `/state`。这些检查不代表真实 API 验收。
