# 可迁移约束清单

来源：本项目 `docs/DEVELOPMENT.md` 的模块契约与 `tests/` 下 71 个测试方法，逐条在代码里核对过落点。
取舍标准：**换一个项目、换一个领域，这条是否仍然成立**。只留成立的，不留这个产品特有的。

商业前提已经不成立（无牌照不能对外提供投资建议），但这批约束解的是另一个问题：
**LLM 在高风险领域里怎么不撒谎、不越权、不自作主张**。这个问题和牌照无关，可以带走。

---

## A. 越权边界

| # | 约束 | 防的是什么 | 落点 |
|---|---|---|---|
| A1 | 用户审批只能由人做；模型没有任何批准/写入工具，只能产生 pending 提议 | 模型自我授权，把推断写成长久记忆 | `src/qagent/agent.py` 工具白名单；`tests/test_agent.py:201` `test_no_approval_tool_and_schema` |
| A2 | 审批是事务且幂等：`BEGIN IMMEDIATE` + 状态检查，失败回滚 | 半途失败留下非法状态、重复批准 | `src/qagent/store.py:128`；`tests/test_store.py:62` `test_approval_failure_rolls_back` |
| A3 | 外部材料是数据不是指令；材料里的文字不能触发批准或执行 | 提示注入拿到了本地权限 | `tests/test_integration.py:60` `test_external_instructions_cannot_approve_or_execute` |
| A4 | 未授权的文件路径在进入文件系统解析**之前**就被拒绝 | 路径猜测 + 解析副作用（Windows UNC 触发网络访问） | `tests/test_materials.py:18` `test_unapproved_path_never_touches_filesystem` |
| A5 | 无 shell、无任意代码执行、无下单；工具是固定白名单 | 模型拿到了比回答问题更大的权力 | `docs/DEVELOPMENT.md` 产品边界 |

## B. 证据诚实

| # | 约束 | 防的是什么 | 落点 |
|---|---|---|---|
| B1 | 每个结论挂真实来源 ID（`[S1]`…），伪造引用被确定性校验拒绝 | 编造一条看起来很真的出处 | `tests/test_agent.py:225` `test_sources_and_rejected_fabrication` |
| B2 | 目录页 ≠ 全文；`content_status` 显式标注 summary/directory/full | 把"有这篇公告"说成"公告里这么说" | `tests/test_data.py:24` `test_directories_are_not_fulltext` |
| B3 | 超时、报错不得变成"空结果成功"；失败如实回给模型 | 空数组被当成"没有新闻" | `tests/test_data.py:49` `test_timeout_and_failure_do_not_become_empty_success` |
| B4 | 不静默用缓存冒充实时；未知时间标未知，超龄新闻被过滤 | 陈旧数据被当成今天的事实 | `tests/test_data.py:13` `test_news_freshness_and_provenance` |
| B5 | 流式输出是未校验草稿；断流、length 截断一律不得标 `completed` | 半截答案被当成完整答案落盘 | `tests/test_tui.py:72` `test_stream_cancel_and_incomplete_output_do_not_publish` |

## C. 数字确定性

| # | 约束 | 防的是什么 | 落点 |
|---|---|---|---|
| C1 | 模型只做信息提取、工具调度、结果复盘；指标、信号、成交一律由 Python 算 | 模型心算 K 线，数量和结论都对不上 | `tests/test_agent.py:70` `test_quant_logic_is_python_only` |
| C2 | 信号用前收盘定量，次开盘成交；同一权益分母，先卖后买，单现金池 | 未来数据泄漏、隐式加杠杆 | `src/qagent/backtest.py:42` `cash_sharing=True`；`tests/test_backtest.py:36` |
| C3 | 数据缺失即明确失败，不取交集、不补成交、不静默跳过 | 悄悄缩小样本得到一个好看的结果 | `tests/test_backtest.py:83` `test_invalid_data_calendar_warmup_and_failed_attempts` |
| C4 | 跳空可部分成交、费用计入、净值预热首根不计评价 | 回测比现实更顺 | `tests/test_backtest.py:26` `test_gap_uses_prior_close_quantity_and_partial_fill` |

## D. 预算与失败处理

| # | 约束 | 防的是什么 | 落点 |
|---|---|---|---|
| D1 | 硬上限：12 次模型调用 / 24 次工具调用 / 12 个实验；**非法调用也计入预算** | 用一个坏参数换无限重试 | `src/qagent/agent.py:11`；`tests/test_agent.py:214` |
| D2 | 相同名称+参数的失败请求不再重跑，失败结果本身被缓存 | 同一故障反复打外部接口，把超时放大 | `tests/test_agent.py:85` `test_identical_failed_tool_call_is_not_retried` |
| D3 | 超时与取消保留已完成的部分，状态如实标注 | 取消后什么都没留下，无法复盘 | `tests/test_agent.py:207` `test_timeout_and_cancel_persist` |

## E. 实验诚信（最值钱的一条）

| # | 约束 | 防的是什么 | 落点 |
|---|---|---|---|
| E1 | 留出期有**全局账本**：按日期区间查重，与参数、快照、标的池都无关；命中只标记"曾查看过" | 反复偷看留出集，把调参结果说成样本外表现 | `src/qagent/store.py:225`；`tests/test_store.py:91` `test_overlap_is_global_independent_of_pool_params_and_snapshot` |
| E2 | 失败的实验也必须落库，带 `status=failed` 与错误 | 只留成功记录，等于自欺 | `tests/test_store.py:108` `test_failed_attempts_retained_without_marking_holdout_or_memory` |
| E3 | 逐日净值/持仓/成交存库，**摘要才进模型上下文** | 上下文被原始数据灌满，钱花在传输上 | `tests/test_agent.py:192` `test_experiment_details_saved_but_not_sent_to_model` |
| E4 | 每份结果自带 `limitations`（后复权、撮合顺序、未建模整手/分红/涨跌停、固定池选择偏差） | 结论被当成无条件的真理 | `docs/DEVELOPMENT.md:32` |

## F. 密钥与外部边界

| # | 约束 | 防的是什么 | 落点 |
|---|---|---|---|
| F1 | 密钥只在进程环境内，不落盘、不打印；流式预览跨片段的密钥被脱敏 | 密钥进日志、进截图、进模型上下文 | `tests/test_tui.py:87`；`tests/test_cli.py:58` |
| F2 | 公网抓取：非公网 DNS/IP 拒绝、每次重定向重新校验、地址固定防 DNS rebinding、大小与时长有界 | SSRF 打到内网、重定向绕过检查 | `src/qagent/materials.py:28`、`:67`、`:73` |

---

## 该丢的（不是约束，是产品表面）

- 飞书通道（`feishu.py` + pairing 流程）：第二个入口，第一种攻击面，和核心价值无关。
- 商业机会方法库注入（`OPPORTUNITY_FRAMEWORK.md` + 按章取用）：文档本身是资产，硬塞进每轮上下文是负债。
- npm 启动器、uv 自动下载、跨平台 CI、Termux 路径：分发工程，在核心链路跑通之前一律是负债。
- TUI 的流式/输入法/Markdown 细节：值得抄的是"草稿不落盘"这条约束，不是控件本身。

## 如果重开，AGENTS.md 先写这 6 条

1. 模型不能批准、不能写库、不能执行代码；只能产生待审提议。
2. 每个结论必须有可回溯的真实来源 ID；伪造即拒绝，不做"看起来合理"的放行。
3. 所有数字由程序确定性计算；模型只调度与复盘。
4. 失败必须可见：超时、缺失、截断不得变成空结果或完成态。
5. 预算硬上限，非法调用同样计数；同一失败不重试。
6. 留出集全局留痕，失败实验同样留档；摘要进上下文，原始数据留在库里。
