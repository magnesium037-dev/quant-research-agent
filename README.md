# qagent

本地运行的 ETF 决策与研究助手。它能给出固定策略的目标组合、按明确持仓计算人工调仓清单、核对上次方案后的标的价格变化，也能查询公开资料、读取授权材料、运行多 ETF 动量实验，并在用户批准后使用长期记忆。

它是一个本地 CLI 单 Agent：Node.js 只负责启动和准备 uv，实际逻辑运行在 Python；交互界面是 Textual 终端，不是网页。模型只能调用项目定义的工具，不能执行任意 Shell、下单或自行批准记忆。

行动建议设计见 [docs/ETF_ACTION_PLAN_V1.md](docs/ETF_ACTION_PLAN_V1.md)，接口和验收约束见 [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md)，商业机会方法库见 [docs/OPPORTUNITY_FRAMEWORK.md](docs/OPPORTUNITY_FRAMEWORK.md)，实际测试记录见 [docs/VALIDATION.md](docs/VALIDATION.md)。

案例辅助与历史虚拟盘见 [docs/EXPERT_PAPER.md](docs/EXPERT_PAPER.md)：只读方法 JSON、按时间筛选的历史案例和逐日模拟账户，复用同一个受限 Agent。`qagent paper run SESSION_ID --steps 50` 可按批次收集决策摘要；它不更新模型权重，案例数量不构成能力或收益保证。

完整交易研究使用 [episode 生命周期](docs/TRAJECTORY_EPISODES.md)：发现候选机会、实际调查与行情分析、自主买卖、持仓调整、退出及结果和反事实复盘。每份样本对应一个机会；每天的决定归入同一份样本。`qagent episode` 在原有受限 Agent 中运行，模型选择动作和目标风险暴露，程序计算指标、数量、费用和撮合。当前先验证一个真实历史区间，实际结果单独留档。

## 架构

```text
qagent / qagent chat
        ↓
Node 启动器 → uv + Python 3.12
        ↓
CLI → Textual TUI 或 plain 行模式
        ↓
agent.run_research
        ↓
模型循环 + 显式工具白名单
   ├─ data.py       行情、新闻、公告和研报目录
   ├─ strategy.py   筛选与回测共用的确定性动量规则
   ├─ planning.py   目标组合、人工调仓清单与价格复盘
   ├─ materials.py  授权文件和受限公开材料
   ├─ backtest.py   固定 ETF 动量轮动实验
   ├─ expert.py     只读交易方法与最多三条历史案例检索
   ├─ paper.py      隐藏未来行情的历史虚拟账户与确定性撮合
   ├─ episode.py    自主虚拟交易、动态持仓与确定性反事实
   ├─ trajectory.py 完整机会轨迹的决策契约、报告与验收
   ├─ 方法库         商业机会七节点 Markdown
   ├─ memory.py     滚动摘要、会话状态、文本与 JSON 快照
   └─ store.py      SQLite 长期记忆、运行、事件和实验记录
```

运行数据保存在 `QAGENT_HOME`，默认是 `~/.qagent`；源代码目录不保存个人记忆或研究缓存。模型密钥只存在于当前进程，不写入报告或 SQLite。

## 安装和配置

### GitHub / npm

需要 Node.js 20+。首次运行会准备固定版本的 uv、Python 3.12 和锁定依赖。

启动器支持 Windows x64、macOS Intel/Apple Silicon、Linux x64/ARM64。Termux 使用 Android 自己的运行环境，需先在 Termux 中安装可用的 `uv`；启动器不会把 Linux glibc 二进制误装到 Android。Termux 上的科学计算依赖仍需以实际设备安装结果为准。

```powershell
npm install -g --allow-git github:magnesium037-dev/quant-research-agent
qagent doctor
qagent chat

# 不安装到全局
npx --yes --allow-git --package github:magnesium037-dev/quant-research-agent qagent --help
```

首次准备需要访问 GitHub Releases 和 Python 包下载服务；环境准备完成后会复用本地缓存。Node.js 18 及以下不受支持。

### Python 开发环境

```powershell
uv sync --locked
$env:LLM_BASE_URL = 'https://api.deepseek.com'
$env:LLM_MODEL = 'deepseek-flash'
# 请在本机安全设置 LLM_API_KEY
uv run qagent doctor
uv run qagent doctor --online  # 明确发起一次真实 API 调用
```

也可以从 `QAGENT_CONFIG` 或 `~/.reasonix/config.json` 读取 `apiKey`、`model` 和 `baseUrl`。显式环境变量优先。项目使用 OpenAI Chat Completions 兼容接口，不会静默切换模型或供应商。

本地网关可使用字面回环 HTTP 地址，例如 `http://127.0.0.1:18789/v1`；其他 HTTP 主机不接受。网关仍需配置自己的 API Key 和明确模型 ID。临时测试只覆盖测试进程的环境变量，不改持久配置。

### 飞书双向聊天（可选）

配置飞书企业自建应用的机器人能力和 `im.message.receive_v1` 事件后，在启动 TUI 前设置 `FEISHU_APP_ID` 和 `FEISHU_APP_SECRET`，再运行 `qagent chat`。TUI 使用官方 `lark-oapi` SDK 建立 WebSocket 长连接；首次私聊或群聊 `@机器人` 会弹出本机绑定确认，未绑定会话不会调用模型。群聊绑定与私聊分开，群聊始终要求 `@机器人`。飞书侧不开放本机记忆审批等管理命令。

## 最小用法

```powershell
qagent                         # 进入 Textual 终端界面
qagent chat --plain            # 简易行模式
qagent ask '最近一周有哪些影响宽基 ETF 的事件？请列证据与反证。'
qagent ask '区分这份材料中的事实与作者观点' --file 'C:/Research/report.pdf'

qagent backtest --symbols 510300 510500 159915 `
  --start 2022-01-01 --end 2024-12-31 --lookback 60 --top-k 2 --rebalance weekly
```

`ask` 和 `chat` 支持 `--no-thinking`。TUI 中 Enter 发送，Shift+Enter/Ctrl+J 换行，Ctrl+T 切换推理显示，Ctrl+X 查看实际初始上下文，Ctrl+R 选择历史，Esc 取消当前运行，Ctrl+Q 退出。接口没有返回推理时，界面会明确说明，不会编造 Chain of Thought。

## 目标组合与调仓清单

在聊天中直接问“现在选什么”“我的持仓怎么调仓”。未提供持仓时仍给目标权重、信号日、执行日和下次检查日。要算份额差额，在本地会话输入：

```text
/portfolio {"cash":10000,"positions":[{"symbol":"510300","quantity":1000,"available_quantity":1000}]}
我的持仓怎么调仓？
```

`cash` 是明确划给该策略的可用现金；`quantity` 是实际持仓份额，`available_quantity` 是当前可卖份额。可选 `fee_bps`、`min_fee` 默认分别为 5bp 和每笔 5 元，仅为估算参数，需按券商实际费用调整。`/portfolio` 查看，`/portfolio clear` 清除；新会话和恢复历史均清除，飞书不继承本地持仓。持仓输入随当前方案留档，但不会自动成为已批准记忆。

也可直接计算，无需配置模型；这些命令仍会请求公开行情和日历：

```powershell
uv run qagent allocation
uv run qagent plan --cash 10000 --position 510300:1000:1000 --fee-bps 5 --min-fee 5
uv run qagent review RUN_ID
```

固定 10 ETF 池使用 60 日正动量、最多两只、每周轮动；每只占本策略资金的 49.5%，不足两只的部分留现金。筛选与回测共用计算。周中沿用最近周信号；新资金也等待下次调仓。当前日线一律排除今天，包括盘后。ETF 池历史不完整时明确阻断，不能把失败说成持币信号。

清单先卖后买，使用同批真实价格计算整数份额，考虑可卖量、交易单位、估算费用和现金。实价须为当日五分钟内；价格、日期或持仓变化后重算。卖出收入标为条件性预算，卖出完成后更新输入再算买入。池外持仓列为未管理，不自动清理。复盘可使用盘后最新可得报价，显示来源时间；只比较标的价格，不把未执行方案当真实持仓收益。当前未完成真实数据和策略效果的在线验收。

## 记忆治理

记忆包含近期对话、滚动摘要、任务状态和经批准的长期信息。近期对话超出 12000 字符后，系统将旧对话与已有摘要合并压缩为最多 4000 字符的摘要；原始问题、报告和工具事件仍在 SQLite 中，可按运行 ID 召回。压缩使用相同模型并计入每轮 12 次请求预算，失败或取消时保留明确标记的摘录。

MemGPT 式状态跟踪维护目标、约束、决策、已完成事项、未决问题和下一步。模型通过受限的 `update_working_state` 更新，字段可替换或清空。摘要与状态沿当前会话恢复，`/new` 从空状态开始；它们是可修订的任务线索，不作为当前行情、持仓、成交或文件授权。

每轮在 `QAGENT_HOME/memory/<run_id>.md` 与 `.json` 维护可读文本和结构快照。SQLite 是恢复依据；可用下面的命令查看或重建导出，直接编辑导出文件不会改动生效状态。完整机制与验收见 [docs/MEMORY.md](docs/MEMORY.md)。

`memories` 保存长期候选和已批准内容。模型可以把用户明确表达的长期偏好、项目约定、已确认决策、方法或约束提交为 `pending` 建议，但不能直接写成生效记忆；摘要和任务状态也不会自动晋升长期记忆。

```text
用户表达长期信息
        ↓
模型 propose_memory（带分类）
        ↓
pending：preference / project / decision / method / constraint / general
        ↓ 用户批准
approved
        ↓
下一次请求注入上下文
```

报告会显示待确认记忆的完整 ID 和审批命令。TUI 支持：

```text
/memory
/state
/approve MEMORY_ID
/reject MEMORY_ID
```

CLI 支持：

```powershell
qagent memory add '项目使用 Python 和 SQLite' --category project
qagent memory pending
qagent memory approve MEMORY_ID
qagent memory reject MEMORY_ID
qagent memory list
qagent memory state RUN_ID
qagent memory export RUN_ID
```

旧版 SQLite 数据库启动时会自动补上 `category` 字段，并将旧记忆归为 `general`。恢复旧会话时按父运行链重建近期对话。系统不自动批准、合并或删除长期记忆，最终决定由用户控制。飞书会话只使用自身历史与状态，不注入本地长期记忆或文件授权，不能跨会话召回本机记录。

## 商业机会分析

商业问题会读取 [项目与商业机会方法库](docs/OPPORTUNITY_FRAMEWORK.md) 的核心索引，必要时再读取具体章节。七个节点是：需求、使用者、场景、替代方案、从知道到行动、市场与竞争、我为什么做它。

方法库要求每个判断区分：

```text
观测 → 解释 → 竞争解释 → 证据强度 → 下一步验证
```

方法库本身是版本控制的研究资料，不是自动学习日志。模型可以提出修订建议，修改必须经过人工审阅并由 Git 留痕；普通金融问题不会强行套用这套框架。

## 回测口径

回测只接受固定参数网格：lookback 为 20/60/120 日，top_k 为 1/2，再平衡为 daily/weekly。默认 60 日、top_k=2、weekly。信号使用前收盘，下一交易日开盘成交；共享现金、先卖后买、只做多，不自动补齐缺失行情。

结果分别计算完整区间、前 70% 开发段和后 30% 留出段，并比较 0/5/10bp 成本。失败、缺失数据、目录与正文的区别都会明确写出。示例 ETF 仅用于演示，不构成投资建议或真实账户收益承诺。

固定策略路径由 Python 计算指标、信号、目标、份额、费用及模拟成交，模型解释取舍。完整 episode 中，模型通过调查和行情工具选择买卖、目标权重与管理条件；程序校验约束并计算份额、现金、费用和模拟执行。研究说明允许引用真实工具数值，程序账本作为实际执行结果。

行情工具通过腾讯财经公开网页接口一次批量取得实时快照，返回 `status`、`data_date`、`quote_time`、紧凑 `data` 和 `missing`；它不是交易所 Level-2，接口也没有公开稳定性承诺。缺失代码不会触发拆分重试，未提供字段不会推断或补造。mootdx 仅保留为诊断候选，当前实测返回空表，因此没有加入运行依赖。RSS 多源摄取、发布时间对齐、实体标签和第二信道因子仍是待实现的数据管道，尚未在系统中伪装成可用能力。

用户问“看什么、选哪只、什么底层可看”时，调用 `plan_rebalance` 使用固定池给出行动。`screen_etfs` 复用同一 60 日周轮动规则，默认展示前 3 个正动量观察对象及实时展示价，只有前两名拥有目标权重。信号使用同源后复权完整日线；快照、策略版本、信号日期和缺失项随结果留档。旧报告保留原始方法口径，不能混用于新版目标。

## 边界

- 没有实盘下单、后台监控、网页服务或任意代码执行。
- 飞书长连接仅在 TUI 进程运行期间工作；关闭 TUI 不会保持双向机器人在线。密钥不写入 SQLite、报告或日志。
- MVP 只读取批量实时快照，不做集合竞价、分时序列、波浪理论和国际政治交易学；开盘缺口与成交量比例代理、GPR 和其他复杂因子分别推迟到后续版本。
- 当前新闻不会进入历史回测信号。
- 新闻、公告和研报目录不会冒充已阅读全文。
- 回测由程序确定性计算，模型只解释返回的数值。
- 默认离线测试使用合成数据和假模型；真实 API、行情连通性和覆盖范围单独验收。

## 开发验证

```powershell
uv run python -m unittest discover -s tests -v
$env:ComSpec = 'C:\Windows\System32\cmd.exe'
npm test
```

当前验收记录见 [docs/VALIDATION.md](docs/VALIDATION.md)。
