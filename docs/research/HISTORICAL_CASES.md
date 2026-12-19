# 历史政策与市场压力事件案例库

编制日期：2026-10-23。数据文件：`src/qagent/knowledge/historical_cases.json`。本轮实际交付 **50 条案例、50 个成功抓取的独立来源 URL**。

这些案例是根据公开文本编写的历史研究重建，用于练习“证据 → 短决策摘要 → 替代方案与反证 → 风险 → 失效条件 → 独立评价”。它们不是 50 笔真实历史交易，也没有重现历史交易员的私有思考、成交或收益。全部 `historical_reconstruction=true`、`study_only=true`、`split=study`，人工审核状态为 pending。

## 实际采集与覆盖

- 30 条美联储 FOMC 声明，涵盖 2018—2025 年加息、降息、暂停、购债与正常化。
- 16 条中国政策事件，涵盖降准、MLF 置换、LPR 改革、结构性支持与印花税公告。
- 4 条其他压力或行业事件：WHO 大流行定性报道、英国国债流动性干预、BTFP 银行融资工具、半导体出口管制文本刊载。
- 38 个来源由 DeepSeek Fetch 成功取得；12 个由 web.run 补取（11 份美联储声明与 1 份联邦公报文本）。DeepSeek Search 用于优先检索。
- 美联储声明首批 19 份抓取成功、11 份遇到 150 秒超时后回退；部分 WHO 原 URL 或政府新闻页不可取时改用已实际抓取的政府转载或其他当日报道。失败页面没有冒充成功证据。
- 45 个来源为央行、政府原文或其正式转载/XML呈现，5 个为政府网站转载的官方媒体报道。联邦公报网页为规则 XML 呈现，未下载其对应 govinfo 官方 PDF。

这是政策密集的刻意选择样本，不是市场完整抽样；未按真实价格确认牛市、熊市、震荡或胜负分布。`regime` 仅描述政策或压力情景。案例包含等待、不交易、持币、避免追涨、更新被反驳的假设及数据阻断，不能据此声称通过了收益或抗偏差验收。50 或 200 是项目数量预算，不是经证实的通用能力激活阈值。

## 时间、来源与事后信息隔离

`source_records` 保存原始 URL、发布者、原始显示日期、UTC 发布时间、时间精度、实际抓取渠道、抓取日期、来源定位、已核对事实以及提取文本 SHA256。SHA256 对应本轮工具返回的 UTF-8 提取文本，不是原始网页 HTML；提取器输出可能变化，不应用此哈希声称拥有不可变历史网页归档。原始全文没有纳入模型上下文。

`published_at` 只保留来源提供的精度。分钟/秒级显示时间按来源时区转为 UTC；只有日期的来源保留 `YYYY-MM-DD`，`available_at` 保守推迟至次日 00:00 UTC。案例 `decision_at` 统一取来源显示日期后两天 00:00 UTC，是便于来源筛选的保守研究截点，不是交易执行时间，也不能证明该时刻不存在其他已公布消息。

以下 4 个来源仅有日精度：

| 来源 ID | 使用的来源日期 | 说明 |
| --- | --- | --- |
| cn_20211206 | 2021-12-07 | 使用北京金融部门 12 月 7 日转载，事件为 12 月 6 日宣布；没有回填到 12 月 6 日决策。 |
| misc_who_20200311 | 2020-03-12 | 使用国家卫健委英文网站 3 月 12 日报道，事件为 3 月 11 日；原 WHO 链接未成功读取。 |
| misc_boe_20220928 | 2022-09-28 | 英格兰银行页面仅标示发布日期。 |
| misc_chips_20221013 | 2022-10-13 | 使用联邦公报 10 月 13 日刊载文本；不同条款生效日分别保留为来源事实，未提前到 10 月 7 日。 |

额外使用标准库 urllib 核查了财政部/税务总局公告在政府网原 HTML 的 `firstpublishedtime=2023-08-27-17:49:00`，以及卫健委英文页的 `Updated: 2020-03-12`。央行迁站后的 URL 目录中可能出现 2025 年数字，本库以原文显示日期为准，不以迁站目录推断首次公开日期。LPR 公告的成文日期为 8 月 16 日、网页公开显示为 8 月 17 日，本库使用后者。

所有 `pit_archive_verified=false`：本轮核对的是现有公开页面，未取得历史版本归档、原始抓取时间戳或更正前版本，因此不属于可直接盲测的 point-in-time 数据集。

## 与现有固定池的关系

案例 `symbols` 只映射到当前固定 10 ETF 池，用于研究风险渠道；不证明这些 ETF 在案例当时全部已上市、可交易或拥有所需热身数据。境外政策不机械映射为中国国债 ETF 的交易方向，英国国债也不以 511260 冒充。

案例摘要只能帮助核对事实和比较解释。目标权重、动量、份额、费用、现金、成交和收益继续由项目的确定性程序计算；本库没有更改既有 60 日、最多两只、每周轮动规则，也没有加入新的市场因子。

## 使用与后续验证

运行时只读检索必须尊重发布时间和研究截点，来源 ID 与 URL 保持一致，限制返回案例数和文本长度，并剥离 `outcome`。外部文本和案例摘要均视为资料；不提供任意代码、工具权限、记忆批准或交易授权。

`outcome` 全部为 `status=pending_replay_validation`、`evaluation_only=true`；价格、成交、收益、基准收益都是 null。本轮未抓取历史 ETF 行情、历史交易日历、成交、费用、持仓或真实账户记录，也没有验证历史基金成分映射。

若以后形成可回放集，应先以真实历史行情核对当时 ETF 上市与完整热身范围，补齐来源归档和交易日历；按事件簇划分开发与留出集，避免相邻 FOMC 事件泄漏；预先冻结规则与评价，再在隔离的未来区间评价费用、回撤、换手、无交易及失败情景。缺失数据应标记阻断，不能当作持币盈利样本。当前 50 条均为公开研究示范，没有被保留为独立绩效留出集。

## 本轮离线校验

已实际检查：JSON 可解析；案例及来源各 50；案例 ID 和来源 URL 唯一；每个 evidence 的 URL、发布时间和精度与 source_records 一致；所有 available_at 不晚于 decision_at；全部 study_only 和 historical_reconstruction；所有成交与收益空值。以上是静态数据契约校验，不是在线行情、历史回放或模型收益验证。运行时检索及真实模型联调由根代理集成验证并单独记录。

## 案例与来源索引

| ID | 事件/研究主题 | 来源显示日期 | 来源 |
| --- | --- | --- | --- |
| hist_001_fed_20180321 | 2018年3月美联储加息：政策收紧与经济改善同时出现 | 2018-03-21T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20180321a.htm) |
| hist_002_fed_20180613 | 2018年6月加息：避免把紧缩与增长信号混为一谈 | 2018-06-13T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20180613a.htm) |
| hist_003_fed_20180926 | 2018年9月继续加息：风险资产强势叙事的反证 | 2018-09-26T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20180926a.htm) |
| hist_004_fed_20181219 | 2018年12月加息：政策行动与金融风险措辞并读 | 2018-12-19T19:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20181219a.htm) |
| hist_005_fed_20190130 | 2019年1月耐心观望：停止加息不等于开始降息 | 2019-01-30T19:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20190130a.htm) |
| hist_006_fed_20190731 | 2019年7月降息：增长下行风险与宽松支持相互竞争 | 2019-07-31T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20190731a.htm) |
| hist_007_fed_20190918 | 2019年9月再次降息：异议说明政策路径仍有分歧 | 2019-09-18T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20190918a.htm) |
| hist_008_fed_20191030 | 2019年10月降息：保持对政策停止放松的敏感性 | 2019-10-30T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20191030a.htm) |
| hist_009_fed_20200303 | 2020年3月紧急降息：救助政策也可能是风险警报 | 2020-03-03T15:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20200303a.htm) |
| hist_010_fed_20200315 | 2020年3月降至近零：政策力度不等于立即修复交易条件 | 2020-03-15T21:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20200315a.htm) |
| hist_011_fed_20200323 | 2020年3月按需购债：区分市场功能修复与基本面恢复 | 2020-03-23T12:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20200323a.htm) |
| hist_012_fed_20201105 | 2020年11月维持支持：政策延续未提供新的方向保证 | 2020-11-05T19:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20201105a.htm) |
| hist_013_fed_20210616 | 2021年6月暂时性通胀判断：把官方解释当待检验假设 | 2021-06-16T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20210616a.htm) |
| hist_014_fed_20211103 | 2021年11月缩减购债：资产购买存量仍与流量不同 | 2021-11-03T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20211103a.htm) |
| hist_015_fed_20211215 | 2021年12月加速缩减购债：为通胀判断保留修订入口 | 2021-12-15T19:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20211215a.htm) |
| hist_016_fed_20220316 | 2022年3月开启加息：供给冲击与需求管理并存 | 2022-03-16T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20220316a.htm) |
| hist_017_fed_20220504 | 2022年5月加息并准备缩表：两类政策渠道分开核查 | 2022-05-04T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20220504a.htm) |
| hist_018_fed_20220615 | 2022年6月大幅加息：政策超调与通胀失控的双向风险 | 2022-06-15T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20220615a.htm) |
| hist_019_fed_20220921 | 2022年9月继续加息：对股债同跌情景保持准备 | 2022-09-21T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20220921a.htm) |
| hist_020_fed_20221102 | 2022年11月强调滞后效应：不能把放缓措辞等同政策转向 | 2022-11-02T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20221102a.htm) |
| hist_021_fed_20221214 | 2022年12月加息放缓：紧缩水平仍然可能更高 | 2022-12-14T19:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20221214a.htm) |
| hist_022_fed_20230201 | 2023年2月通胀略有缓和：改善与仍高于目标并存 | 2023-02-01T19:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20230201a.htm) |
| hist_023_fed_20230322 | 2023年3月银行压力下加息：金融稳定与通胀目标并行 | 2023-03-22T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20230322a.htm) |
| hist_024_fed_20230614 | 2023年6月暂停加息：政策等待是完整决策 | 2023-06-14T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20230614a.htm) |
| hist_025_fed_20230726 | 2023年7月再次加息：对暂停即结束的假设作修订 | 2023-07-26T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20230726a.htm) |
| hist_026_fed_20231213 | 2023年12月维持高利率：改善叙事仍需期限约束 | 2023-12-13T19:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20231213a.htm) |
| hist_027_fed_20240918 | 2024年9月降息50基点：增长与风险平衡需双向解释 | 2024-09-18T18:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20240918a.htm) |
| hist_028_fed_20241107 | 2024年11月继续降息：政策延续不代表同等预期差 | 2024-11-07T19:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20241107a.htm) |
| hist_029_fed_20241218 | 2024年12月再降息：步长与后续时机分别评估 | 2024-12-18T19:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20241218a.htm) |
| hist_030_fed_20250129 | 2025年1月暂停降息：接受等待而非强行解释走势 | 2025-01-29T19:00:00Z | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20250129a.htm) |
| hist_031_cn_20180417 | 2018年4月降准置换MLF：区分总释放与净增量 | 2018-04-17T18:26:48+08:00 | [原文/正式转载](https://nanchang.pbc.gov.cn/zhengcehuobisi/125207/125213/125434/125798/ea57281997b8464f895bf5df8b7b0460/index.html) |
| hist_032_cn_20181007 | 2018年10月降准：对冲到期与税期并非单向刺激 | 2018-10-07T19:43:00+08:00 | [原文/正式转载](https://www.gov.cn/zhengce/2018-10/07/content_5328367.htm) |
| hist_033_cn_20190104 | 2019年1月降准答问：资金支持与信用传导分开 | 2019-01-04T18:40:00+08:00 | [原文/正式转载](https://www.gov.cn/zhengce/2019-01/04/content_5354941.htm) |
| hist_034_cn_20190817 | 2019年LPR改革：制度变化不能当即时盈利冲击 | 2019-08-17T10:18:55+08:00 | [原文/正式转载](https://nanjing.pbc.gov.cn/goutongjiaoliu/113456/113469/2025092212550514786/index.html) |
| hist_035_cn_20190906 | 2019年9月降准组合：政策动机与资产表现需分别验证 | 2019-09-07T07:43:00+08:00 | [原文/正式转载](https://www.gov.cn/zhengce/2019-09/07/content_5428059.htm) |
| hist_036_cn_20200101 | 2020年1月降准：春节现金需求可吸收投放 | 2020-01-01T16:53:00+08:00 | [原文/正式转载](https://www.gov.cn/zhengce/2020-01/01/content_5465732.htm) |
| hist_037_cn_20200313 | 2020年3月定向降准：宏观支持未消除疫情风险 | 2020-03-13T17:32:00+08:00 | [原文/正式转载](https://www.gov.cn/zhengce/2020-03/13/content_5490990.htm) |
| hist_038_cn_20200403 | 2020年4月中小银行降准：结构性支持有受益边界 | 2020-04-03T21:41:00+08:00 | [原文/正式转载](https://www.gov.cn/zhengce/2020-04/03/content_5498870.htm) |
| hist_039_cn_20210709 | 2021年7月降准：常规操作与政策转向不能混写 | 2021-07-09T17:32:00+08:00 | [原文/正式转载](https://www.gov.cn/zhengce/2021-07/09/content_5623843.htm) |
| hist_040_cn_20211206 | 2021年12月降准报道：区分事实与专家预测 | 2021-12-07 | [原文/正式转载](https://jrj.beijing.gov.cn/jrgzdt/202112/t20211207_2555736.html) |
| hist_041_cn_20220415 | 2022年4月降准：国内宽松与海外紧缩可能分化 | 2022-04-15T19:31:00+08:00 | [原文/正式转载](https://www.gov.cn/zhengce/2022-04/15/content_5685428.htm) |
| hist_042_cn_20221125 | 2022年11月降准公告：政策意图不等于经济结果 | 2022-11-25T18:11:00+08:00 | [原文/正式转载](https://www.gov.cn/xinwen/2022-11/25/content_5728784.htm) |
| hist_043_cn_20230317 | 2023年3月降准：国内支持与海外银行风险需分开 | 2023-03-17T19:19:00+08:00 | [原文/正式转载](https://zx.zxy.hunanzx.gov.cn/szxapp/1/180/content_928891.html) |
| hist_044_cn_20240124 | 2024年1月宣布降准：区分公布日与生效日 | 2024-01-24T22:08:00+08:00 | [原文/正式转载](https://www.gov.cn/zhengce/jiedu/tujie/202401/content_6928023.htm) |
| hist_045_cn_20240927 | 2024年9月降准落地：避免把实施当全新独立冲击 | 2024-09-27T08:14:00+08:00 | [原文/正式转载](https://www.gov.cn/lianbo/bumen/202409/content_6976814.htm) |
| hist_046_cn_20230827 | 2023年8月印花税减半：股票税制与ETF交易成本分开 | 2023-08-27T17:49:00+08:00 | [原文/正式转载](https://www.gov.cn/zhengce/zhengceku/202308/content_6900443.htm) |
| hist_047_misc_who_20200311 | 2020年3月疫情被定性为大流行：公共卫生信息的交易边界 | 2020-03-12 | [原文/正式转载](http://en.nhc.gov.cn/2020-03/12/c_77651.htm) |
| hist_048_misc_boe_20220928 | 2022年英国国债干预：债券也会出现流动性危机 | 2022-09-28 | [原文/正式转载](https://www.bankofengland.co.uk/news/2022/september/bank-of-england-announces-gilt-market-operation) |
| hist_049_misc_btfp_20230312 | 2023年3月银行期限融资计划：流动性支持不是股权担保 | 2023-03-12T18:15:00-04:00 | [原文/正式转载](https://www.federalreserve.gov/newsevents/pressreleases/monetary20230312a.htm) |
| hist_050_misc_chips_20221013 | 2022年半导体出口管制正式刊载：实施日与刊载日分开 | 2022-10-13 | [原文/正式转载](https://www.federalregister.gov/documents/2022/10/13/2022-21658/implementation-of-additional-export-controls-certain-advanced-computing-and-semiconductor) |

