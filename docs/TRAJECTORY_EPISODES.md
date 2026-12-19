# 完整交易研究轨迹

样本单位是一个机会的完整生命周期（episode）。同一机会的每日观察属于这份样本的步骤，不能分别计成完整交易样本。目标轨迹是：机会发现 → 当时实际调查 → 行情分析与备选行动比较 → 买入 → 持仓期间观察、增减仓或证伪 → 卖出退出 → 结果、反事实与公开复盘。

公开判断记录包括具体假设、证据与结论的联系、替代解释、行动取舍、风险条件和判断修订。它是可供审阅的研究产物；接口不要求模型输出私有思维链。解释可以使用行情工具返回的价格、涨跌、量能与指标。程序计算指标、目标对应份额、费用、成交、账户和反事实，模型不能改写账本数值。

## 数据契约

`trajectory.py` 提供三个标准库接口：

- `validate_decision(decision, *, symbols, evidence_ids, metric_refs, portfolio=None)`：校验并规范公开决策；证据和指标白名单由可信工具入口传入。
- `assess_episode(trajectory, review=None)`：检查结构、来源对应、数值对应、时钟和交易生命周期；返回检查项、缺口、样本类型和人工质量审阅状态。
- `render_episode(trajectory, review=None)`：按时序输出中文报告，保留解释、真实工具参数与返回、来源、精确指标、前后持仓、实际模拟成交、结果及反事实。

决策字段为：

```json
{
  "action": "buy|increase|reduce|sell|hold|wait",
  "symbol": "510300",
  "target_weight": 0.2,
  "reasoning_summary": "具体公开判断依据，最多3000字符",
  "hypothesis": "可证伪的具体假设，最多1000字符",
  "evidence_ids": ["本轮工具实际返回的来源ID"],
  "metric_refs": ["metric:510300:2024-09-24:return_20d"],
  "alternatives": [
    {"action": "buy", "reason": "买入的支持与代价"},
    {"action": "sell", "reason": "退出的支持与代价；无仓时说明不适用"},
    {"action": "wait", "reason": "等待的支持与代价"}
  ],
  "risk_plan": {
    "invalidation": "什么新证据将证伪假设",
    "exit_conditions": ["具体退出条件"],
    "review_triggers": ["何时、因何事件重新检查"],
    "max_loss_pct": 5
  },
  "management": {
    "what_changed": "相较上一时点发生的变化",
    "prior_thesis_status": "new|supported|weakened|invalidated|unchanged",
    "why_action_now": "为何在当前时点采取这一行动"
  },
  "uncertainties": ["尚未解决且影响判断的未知项"]
}
```

目标权重范围为 0–0.6。`buy` 从空仓入场，`increase` 加仓，`reduce` 减仓，`sell` 目标为零并退出；`hold` 管理已有持仓，`wait` 在空仓时等待。持仓与实际权重可得时，校验器会检查动作是否与账户相符。`hold/wait` 目标可为 `null`；给出权重也不能改变当前暴露。最多引用 10 个来源、20 个指标，至少比较三个不同的动作。`max_loss_pct` 是可选的风险描述，5 表示 5%；它本身不会触发自动止损，模型须在后续时点重新决策。

观察保留最近三步，以及每个当前持仓的 `position_anchors`：本轮持仓首次实际买入的公开决策、原始风险条件和成交。清仓后移除，重新入场刷新，最多五个标的。模型须对照原始条件与最近修订，解释风险条件的改变；程序未把自然语言风险条件实现为自动止损或已触发规则。

每步保存以下结构。`generation` 和 `tools` 由真实调用入口附加；模型不能填写工具账本。`opportunity` 至少记录 `event/trigger/observation` 中一项及 `hypothesis/thesis` 中一项；账户参数不能代替机会事件与初始假设。若线索由用户预先给定，记录 `discovery_scope`，不能据此声称自主发现机会。

```text
trajectory
  episode_id / sample_origin / opportunity
  steps[]
    step_id / as_of / execution_date
    decision
    portfolio_before / portfolio_after / fills[]
    tools[]: call_id / name / arguments / result / status / as_of
    evidence[]: id / url / title / available_at / published_at / content_status
    metrics: reference → {value, unit, as_of}
    generation: run_id / model / protocol与prompt版本
  result: 已揭示的账户与状态
  program_result: 确定性结果、基准及反事实
  review: 模型公开复盘
```

`evidence` 也支持以 ID 为键的映射；来源 ID 可命名为 `id/source_id/evidence_id`。指标也支持 `[{metric_ref,value,as_of}]`。工具中的指标数值可以使用完整引用键，或在 `metric_refs` 列表配合 `metrics.return_20d` 这样的短键返回。引用 ID 和指标值必须对应本轮成功工具的实际返回；只有一个引用字符串不足以验证指标值。

时钟使用 `as_of` 的历史可见时点，与实际运行机器的抓取时间分开。日期精度按照上海时区当日末尾保守处理；无时区的时间戳不作为可核对时钟。被引用证据的可得时间和指标时间不能晚于决策；模拟成交必须发生在决策之后。事后下载的历史材料应如实保留下载时间与原始发布时间，不能宣称是当时已归档的数据。

## 验收与样本归类

`sample_origin` 必须明确为 `model_run`（实际模型运行）、`historical_reconstruction`（事后历史重建）或 `synthetic_test`（合成测试）。历史重建可以用于方法研究，但不能改名为真实模型当时运行记录。合成测试用于验证实现，不证明模型能力或真实行情连通性。

`closed_trade_episode` 要求程序账本确实记录入场、入场后后续时点的持仓管理、卖出并最终空仓，还要完成调查、行情引用、来源与时间核对、结果和复盘。中间管理可以是观察、加仓或减仓；只记录买入和卖出，缺少持仓期间的观察与假设修订，不能计为完整生命周期。

全程选择等待是合法的 `declined_opportunity` 样本，需要解释调查结果、放弃理由和反事实，但不计为完整买卖样本。已有买入但尚未退出归为 `open_trade_episode`；其他缺口归为 `incomplete_episode`。不为凑数量强制交易，也不能把部分卖出当成清仓。

`structurally_complete/research_chain_complete` 只表示可计算的研究结构覆盖。`countable_model_episode` 额外要求完整买卖生命周期、`model_run` 来源和运行 ID/模型标识，表示可纳入完整运行候选统计；它不是训练质量批准。`domain_quality_review.status` 始终保持 `pending_human`，由人工判断证据解释、假设合理性、取舍、复盘和反事实质量。盈利不会自动通过，亏损也不会自动失败；工具数量、字数和案例条数不替代研究质量。

## 当前实现与验证边界

CLI可创建、恢复、导出和检查机会。`episode run ID --steps 1`最多推进一个观察日，`--stream`使用现有流式工具循环；成功执行但解释失败的日子保留，恢复从下一个观察日继续。`--steps`计的是本次最多推进的日期数，不是完整样本数量。

```powershell
qagent episode create --start 2024-09-26 --end 2024-10-22 --symbols 510300 `
  --event '9月24日官方金融政策已公开，需要核查量价反应与落实条件' `
  --hypothesis '金融条件变化可能支持风险偏好，但实施、需求和价格反映程度仍待核查'
qagent episode run EPISODE_ID --steps 1 --stream
qagent episode export EPISODE_ID
qagent episode assess EPISODE_ID
```

创建默认使用已保存的2024秋季官方资料包，其他机会可用`--source-packet PATH`明确绑定来源JSON。创建会通过现有数据源请求历史行情与日历；运行会调用明确配置的模型。示例是给定线索后的历史研究，不能作为自主扫描市场发现机会的证明。

该模块实现公开决策契约、可计算的 episode 完整性检查和完整报告。它不提供行情、模型调用、撮合或来源抓取；这些由现有受限 Agent 与 episode 引擎负责。报告将决策当时的资料放在前面，将程序事后结果、程序反事实和模型公开复盘放在最后，避免后验结果混入当时证据。

复盘上下文保留所有公开决策、所引指标、账本和反事实摘要，并将实际引用的来源去重放入 `trajectory.cited_sources`，保留事实、定位和限制，供核查早先解释。完整工具返回仍保存在原始轨迹，超出上下文预算时明确失败。50%买持等基准与模型的可变仓位不同，收益差额同时包含仓位和时点影响，不能全归为择时能力。

`tests/test_trajectory.py` 使用合成轨迹覆盖：动作与实际仓位冲突、未知引用、指标值被改写、未来证据和同收盘成交、缺少动态管理、部分卖出、缺少复盘、来源类型隔离，以及报告保留数字和真实调用记录。通过这些检查不能表述为真实模型或真实行情端到端验证。
