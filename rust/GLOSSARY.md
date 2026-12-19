# Glossary

只记录原项目术语到 Rust 设计中的命名。英文名只在本工作区使用。

| 原术语 | 含义 | Rust 命名 |
|---|---|---|
| run / run_id | 一次研究或虚拟盘运行的记录 | `RunId`、`RunRecord` |
| snapshot / snapshot_id | 内容寻址的输入快照；qagent 与 etflab 都使用 | `SnapshotId`、`Snapshot` |
| source / [S#] | 一次工具调用实际取回、可被报告引用的来源 | `SourceId`、`SourceRef` |
| evidence | 带原文位置与哈希的证据片段 | `EvidenceRef`、`EvidenceSpan` |
| tool envelope | 工具返回的 `{items, source, fetched_at, warnings}` 形状 | `ToolEnvelope<T>` |
| working memory | 可修订的会话目标、约束、决策与下一步 | `WorkingState` |
| pending / approved memory | 模型提议、用户批准后才注入的长期信息 | `MemoryStatus`、`MemoryStore` |
| action plan / plan review | 固定策略目标与人工调仓清单，及事后价格核对 | `ActionPlan`、`PlanReview` |
| paper session / episode | 历史虚拟盘会话 / 完整机会生命周期 | `PaperSession`、`Episode` |
| decision point / observation | episode 的判断时点 / 当时可见的观察 | `Observation`、`DecisionPoint` |
| trajectory | 公开决策、工具账本和程序结果的完整导出 | `Trajectory`、`TrajectoryReport` |
| holdout / split | 留出区间与 70/30 时间切分 | `Holdout`、`TimeSplit` |
| strategy / backtest | 固定动量规则与参数网格回测 | `StrategySpec`、`BacktestRequest` |
| sim account | paper/episode 的现金、持仓与成交账本 | `Account`、`Simulator` |
| info item / source / topic / feedback | InfoHub 的条目、订阅源、主题与显式反馈 | `InfoItem`、`InfoSource`、`InfoTopic`、`InfoFeedback` |
| info skill | qagent 只读调用信息筛选/判断能力的前置技能包 | `InfoSkill`、`InfoTool` |
| info snapshot | 研究 run 冻结的信息条目集合 | `InfoSnapshot` |
| PIT / as-of | 按当时可见信息过滤的时点口径 | `AsOf`、`VisibleAt` |
| candidate / denominator | 时点扫描的候选与完整分母 | `Candidate`、`Denominator` |
| replay / code fingerprint | 校验后重算 run / 引擎源码指纹 | `Replay`、`CodeFingerprint` |
| score / gold key | 公开接口验收的判分与答案键 | `GradeKey`、`GradeResult` |

弃用与不移植：`FeishuBridge`、Textual `ResearchApp`、npm/uv 启动器。旧 Python 类名保留在对照归档中。
