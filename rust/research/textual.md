# Textual TUI 的 Rust 重写调研：依赖、缺口与分期建议

- 调研基线：`feat/rust-port` @ `77100c4`；`rust/` 目录在 HEAD 为空（`git ls-files rust` 无输出），尚无 Cargo 工程。
- 调研日期：2026-12-19。外部事实来自 crates.io API、docs.rs、GitHub 仓库 API 与原始 README；版本、下载量、feature、MSRV 均为当日抓取值。
- 本调研**未编译任何 Rust 代码**。候选之间的兼容性由 Cargo 依赖约束推断（见 §3），不是实测结论。
- 仓库内路径相对仓库根；`Lx` 表示该文件行号。估算一律标【估算】。

## 0. 结论

**建议：第一期先做 plain 行模式；完整 Rust TUI 延期到第二期，且优先做裁剪版。Feishu 通道不进入第一期。**

1. TUI 的 12 项功能里，真正属于产品约束的只有一小部分：草稿不落盘/不发布、取消并保存、推理缺失要明说、审批只能由人做、密钥不泄露、会话边界。这些约束在 plain 模式同样能成立，不需要 Textual 或任何 TUI。
2. plain 模式已经是仓库正式支持的路径：`qagent chat --plain`，管道/非 TTY 自动启用（`src/qagent/cli.py:L17-L22, L285-L293`）。它已覆盖全部 slash 命令、`/sessions`/`/resume`/`/open`、`/context`、`/state`、`/memory`、`/approve`、`/reject`、`/portfolio`、`/thinking on|off`、`/new`、`/exit`（`cli.py:L314-L392`）。缺口主要是多行输入、实时草稿、卡片和交互式选择器，均属交互舒适度。
3. 完整 Rust TUI 的代价不在库本身，而在补回 Textual 免费提供的部分：焦点与按键路由、模态栈、可变高度 transcript 的滚动与跟随、折叠卡片、Markdown 增量重排、跨终端键盘差异（Shift+Enter、粘贴、输入法）、以及测试驱动。估算完整等价（不含 Feishu）需 15–25 人日，裁剪版 8–13 人日【估算，假设见 §5】。
4. 仓库自己的迁移盘点已把飞书通道与「TUI 的流式/输入法/Markdown 细节」列入「该丢的」，只保留「草稿不落盘」这条约束（`docs/CONSTRAINTS.md:L66-L71`）。这与上面的建议一致。
5. 若必须保留交互 TUI 而 Rust 侧尚未就绪，可短期保留 Python Textual 作为外壳调用 Rust 核心，但属于过渡方案，会成为长期双运行时负担（见 §4 方案 C）。

## 1. 现有 Textual TUI 盘点

### 1.1 入口与运行方式

- `qagent` 不带子命令时等价于 `qagent chat`（`cli.py:L201-L208`）；`ask` 永远走非交互路径。
- TUI 仅在 `chat`、非 `--plain`、且 `stdin` 与 `stdout` 都是 TTY 时启动，否则走 plain 行模式（`cli.py:L285-L293`）。TUI 与 plain 共用 `run_research`、`write_report`、`--file`、`--no-thinking`、`--portfolio`（`cli.py:L17-L22, L285-L292`）。
- UI 在独立线程里跑 `run_research(..., stream=True, on_progress=..., cancel_event=...)`，线程内创建并关闭自己的 `Store`；UI 主线程不跨线程使用 SQLite（`tui.py:L397-L409`；`docs/DEVELOPMENT.md:L64`）。
- 事件队列由 50ms 定时器排空，同一 tick 内多个 `stream` 快照合并为一次重绘（`tui.py:L236, L520-L549`）。
- 依赖：`textual>=1,<9`（锁定 8.2.8）与 `lark-oapi>=1.7,<2`（锁定 1.7.3）（`pyproject.toml:L23-L24`；`uv.lock`）。

### 1.2 十二项功能逐条核对

| # | 功能 | Python 实现（已核实） | 测试覆盖（`tests/test_tui.py`） |
|---|---|---|---|
| 1 | 聊天发送 | `Enter` 触发 `Composer.Submit`（`tui.py:L22-L35, L295-L297`）；`Ctrl+S` 与「发送」按钮同路径（`L146-L154, L222, L284-L293`）；`busy` 或空输入直接返回且不清空（`L299-L303`）；超过 12000 字符报错且保留草稿（`L378-L380`）；`/` 开头在本地解析，未知命令保留内容（`L304-L377`）；完成后 `history` 保留最近 20 轮（`L606-L607`）。 | 发送、多行、卡片、取消见 `L177-L242`；`/memory`、`/approve` 见 `L244-L261`。 |
| 2 | 多行输入 | `Composer(TextArea)`，`soft_wrap=True`、不显示行号；`Enter` 发送，`Shift+Enter`/`Ctrl+J` 插入换行，并有优先级绑定（`tui.py:L22-L35, L220, L227`）；`Ctrl+C` 在有选区时复制，否则取消/复制（`L662-L668`）；`Ctrl+↑` 回填上次问题（`L670-L671`）；粘贴多行由 TextArea 处理（README `L91`）。 | `Shift+Enter` 插入换行：`L201-L203`；`Ctrl+↑` 未覆盖。 |
| 3 | 历史选择 | 宽屏侧栏 `ListView` 显示最近 30 条（`tui.py:L249-L257`）；`Ctrl+R` 打开 `SessionsScreen`（最多 100 条，`L60-L71, L640-L646`）；选择后 `load_session` 按 `parent_run_id` 链恢复最近 ≤20 轮，清空 `portfolio`、重建 `history`/`active`/`context_data`（`L133-L141, L263-L282`）；`/resume`、`/open` 支持 ID 前缀（`L351-L359`）；`busy` 时拒绝切换（`L266-L268`）；`/new` 清空会话与持仓（`L627-L635`）。 | `Ctrl+R` 弹窗后 `Esc`：`L237-L240`；会话链：`L231-L233`；`/new` 重置：`L240-L242`；切换清持仓：`L171-L175`。`/open`、`/resume` 未被 UI 测试覆盖。 |
| 4 | 上下文弹窗 | `Ctrl+X` 打开 `DetailScreen`，只读 `TextArea` 显示格式化 JSON，`Esc`/按钮关闭（`tui.py:L37-L58, L637-L638`）；`/state`、`/portfolio`、`/memory` 复用同一弹窗（`L305-L336`）；底部 `context-line` 持续显示记忆/历史/待审/文件/工具/摘要/压缩计数与截断提示（`L551-L560`）；状态行 tooltip 指向报告路径（`L616-L617`）。 | `Ctrl+X` 弹窗与 `Esc`：`L214-L217`；`/memory`：`L252-L256`。 |
| 5 | 推理显示 | 每轮模型请求一个 `Collapsible`，标题「模型推理 · 请求 N」，只读推理文本，`max-height: 14` 可滚动（`tui.py:L173, L390-L391, L563-L573`）；`Ctrl+T`/按钮/`/thinking on|off` 切换，`--no-thinking` 设初始值（`L224, L648-L652`）；推理来自接口 `reasoning_content`，未返回时明确显示「本轮接口未返回推理内容。」（`agent.py:L854`）；不持久化，只在请求回传时回带（`agent.py:L860-L865`；`docs/DEVELOPMENT.md:L62`）；流式时 `stream.reasoning` 实时更新，完成后折叠（`tui.py:L541-L549, L609`）。 | 仅验证工具轮推理与流式事件存在（`tests/test_tui.py:L53-L70`、`L184`）；折叠行为、`Ctrl+T`、缺失提示无 UI 断言。 |
| 6 | 工具卡片 | `tool_start` 插入折叠卡片「运行中 · name」，正文为参数，`max-height: 18` 可滚动（`tui.py:L574-L579`）；`tool_end` 更新标题为「完成/失败 · name · 秒数」并追加结果（`L580-L583`）；按工具 `id` 存于 `cards`；取消或结束时仍「运行中」的卡片改标「已停止」（`L613-L615`）。事件由 agent 发出（`agent.py:L872-L874, L948-L950`）。 | `完成` 标题断言（`L212`）；失败态、结果正文、取消后「已停止」未断言。 |
| 7 | 审批 | **没有逐工具调用的交互审批**：工具白名单与预算由模型循环执行；用户审批只发生在两处：(a) 记忆：`/memory` 列出 pending，`/approve`/`/reject` 按唯一前缀批准/拒绝（`tui.py:L331-L350`；`README.md:L138-L159`）；(b) 飞书配对：`PairingScreen` 的绑定/拒绝/稍后处理（`tui.py:L73-L103, L438-L493`），解绑走 `BindingsScreen`（`L105-L131, L420-L436`）。agent 侧没有批准/写入工具（`docs/CONSTRAINTS.md:L15`）。 | 飞书配对批准流程：`L95-L124`；记忆 `/memory` + `/approve`：`L244-L261`；`/reject`、飞书拒绝/解绑未覆盖。 |
| 8 | 取消 | `Esc`：在模态屏里关闭模态，否则 `busy` 时置 `cancel_event` 并显示「正在停止…等待当前网络读取或工具返回，随后保存」（`tui.py:L654-L660`）；`Ctrl+C` 有选区则复制，否则取消（`L662-L668`）；「停止」按钮同路径。agent 在模型调用前、流式片段、工具边界检查取消（`agent.py:L422-L423, L692, L839, L867`），`finally` 关闭流；取消态落盘为 `cancelled`，未核验草稿不发布（`tests/test_tui.py:L72-L85`）。UI 在 `done`/`error` 后才解除 `busy`，保留草稿并提示 `Ctrl+↑` 恢复（`tui.py:L599-L623`）；`Ctrl+Q` 在忙碌时设置退出标志并取消，保存后才退出（`L673-L678`）。 | `Esc` 取消、草稿保留、`cancelled` 状态、运行链：`L218-L233`；流式取消不发布：`L72-L85`。`Ctrl+C` 与 `Ctrl+Q` 未覆盖。 |
| 9 | 窄屏 | 宽度 `<100` 时隐藏侧栏（`tui.py:L246-L247`），侧栏固定宽 28（`L158`）；`Ctrl+R` 选择器仍可用（`L640-L646`）。其余为固定高度的输入区/动作行/状态行（`L165-L168`），transcript 重排交给 Textual。 | 缩至 70×25 隐藏侧栏、仍可 `Ctrl+R`：`tests/test_tui.py:L234-L239`。极矮终端、超长动作行未覆盖。 |
| 10 | 草稿保留 | 提交时先校验再清空：`busy`/空输入直接返回（`tui.py:L299-L303`）；非法持仓、未知/不唯一 ID、未知命令、超长均不清空（`L325-L327, L349, L358, L376, L378-L380`）；仅成功处理后才 `editor.clear()`（`L306, L316, L328, L333, L346, L355, L361, L382`）。这是产品约束「草稿不落盘」的用户侧体现（`docs/CONSTRAINTS.md:L71`；`docs/DEVELOPMENT.md:L54`）。 | 非法持仓保留（`L140-L143`）；`busy` 时发送保留（`L161-L166, L221-L230`）；取消后保留（`L225-L230`）。 |
| 11 | 键盘操作 | App 绑定：`Ctrl+N` 新会话、`Ctrl+R` 历史、`Ctrl+X` 上下文、`Ctrl+T` 推理、`Esc` 停止、`Ctrl+C` 停止/复制、`Ctrl+Q` 退出、`Ctrl+S` 发送、`Ctrl+Up` 上次输入（`tui.py:L146-L154`）；Composer：`Enter`/`Shift+Enter`/`Ctrl+J`（`L23-L25`）；模态：`Esc` 关闭 + `Enter` 选择 + 按钮；底部 `Footer` 提示绑定（`L228`）。按钮也可点击（`L284-L293`）。slash 命令另有 `/help` 文案（`cli.py:L131-L132`）。 | `Enter`、`Shift+Enter`、`Ctrl+X`、`Esc`、`Ctrl+R`、`Ctrl+N` 间接覆盖；`Ctrl+S`、`Ctrl+Up`、`Ctrl+C`、`Ctrl+Q`、按钮点击、`/help` 未覆盖。 |
| 12 | 流式输出 | TUI 以 `stream=True` 调 agent（`tui.py:L401-L404`）；agent 约每 50ms 发一次脱敏 `stream` 快照（content/reasoning/pending_tools），并在结束/截断校验后发最终快照（`agent.py:L415-L428`；预览脱敏 `agent.py:L371` 附近，测试 `tests/test_tui.py:L87-L91`）。UI 每 tick 合并为一个快照（`tui.py:L520-L536`），更新推理与回答 Markdown，标注「生成中 · 草稿尚未通过来源校验」，仅当原本停在底部时跟随滚动（`L541-L549`）；`request` 事件新增推理折叠卡片、折叠上一轮并更新轮次/消息字符/工具结果数（`L563-L573`）；`tokens` 更新 token 显示（`L584-L586`）；`done` 用校验后的最终报告整体替换草稿（`L603-L619`）；流式截断/取消不发布（`agent.py:L422-L425`；`tests/test_tui.py:L72-L85`）。 | 流式事件、草稿替换、工具轮、取消与最终状态：`L177-L233`；真实流式合并与滚动跟随无自动化断言。 |

**补充功能（不在 12 项内但已实现）**：Markdown 渲染（`Markdown` 组件，`tui.py:L216, L392, L546`）；侧栏 + 头部副标题（模型与配置来源，`L207, L230-L234`）；通知 Toast（`self.notify`，如记忆告警 `L561-L562`、错误提示）；工具卡片/推理卡片折叠；报告落盘路径提示；会话列表刷新；`Ctrl+C` 选区复制；飞书绑定/解绑与配对弹窗；飞书会话独立历史与并发锁（`L438-L518`）。

### 1.3 事件契约（TUI 与 agent 的接口）

agent 通过 `on_progress(kind, value)` 发出（`agent.py:L693-L697`）：

- `context`：初始上下文统计（`L837`；字段见 `tui.py:L552-L559`）。
- `request`：每轮模型请求 `{round, characters, tool_results}`（`L845-L846`），另有 `purpose` 用于摘要压缩（`tui.py:L569`）。
- `stream`：仅 `stream=True` 时发出；`{content, reasoning, pending_tools}`，预览已脱敏；每约 50ms 一次加最终一次（`agent.py:L415-L428`）。
- `reasoning`：每轮请求后发接口 `reasoning_content` 或「本轮接口未返回推理内容。」（`L854`）。
- `tool`：`name`（`L872`）；`tool_start`：`{id, name, arguments}`（截断 16000，`L874`）；`tool_end`：`{id, name, result, failed, seconds}`（`L948-L950`）。
- `tokens`：API 用量（`L428, L852`；`tui.py:L584-L586` 显示 `total_tokens`）。
- TUI 自行合成 `done`/`error`（`tui.py:L407-L409`）；飞书桥另发 `feishu_ready`/`feishu_error`/`feishu_message`/`feishu_done`/`feishu_failed`（`feishu.py:L97-L119`；`tui.py:L587-L598`）。

plain 模式不传 `stream=True`，因此**收不到 `stream` 事件**；`reasoning` 在整轮响应后打印，`tool_start`/`tool_end` 虽发出但 plain 的 `progress` 只处理 `tool` 名称（`cli.py:L294-L309`）。plain 因而不显示未校验草稿，天然满足「草稿不发布」。

## 2. 必要与非必要分级

**P0：产品约束（必须有；plain 即可承载，不依赖 TUI）**

- 草稿不发布：流式内容只作预览，最终由校验后的 `report` 替换；取消/截断标 `cancelled`/`partial` 且不输出未核验草稿（`docs/CONSTRAINTS.md:L29, L71`；`tests/test_tui.py:L72-L85`）。
- 取消：用户可中止；在途网络/工具返回后保存；退出等待保存完成（`tui.py:L654-L678`）。
- 推理诚实：接口没给推理时明说，不编造（`agent.py:L854`；`README.md:L91`）。
- 审批只由人做：记忆批准/拒绝只能经用户命令；模型无批准工具（`README.md:L124-L159`；`docs/CONSTRAINTS.md:L15`）。
- 密钥只存在于进程环境，预览脱敏（`tests/test_tui.py:L87-L91`；`docs/CONSTRAINTS.md:L61`）。
- 会话边界：新会话/恢复历史清除本地持仓；飞书不继承本地持仓与长期记忆（`tui.py:L271, L631-L632`；`README.md:L102, L159`）。
- 输入约束：空输入、`busy`、>12000 字符、非法持仓/ID/命令均不丢草稿（`tui.py:L299-L303, L325-L327, L349, L358, L376-L380`）。
- 会话/持仓/记忆/推理开关/文件授权等操作在无 TUI 时仍可达（plain 已覆盖，`cli.py:L314-L392`）。

**P1：若做 TUI 才需要的交互价值（可裁剪、可后置）**

- 实时流式草稿显示、最终替换、推理折叠（`tui.py:L541-L549, L563-L573, L609`）。
- 多行编辑器（软折行、选区、复制、粘贴、撤销）、`Ctrl+↑` 回填（`L22-L35, L220, L662-L671`）。
- 历史选择器（侧栏 + `Ctrl+R` 弹窗）、会话恢复链（`L249-L282, L640-L646`）。
- 上下文/状态/持仓/待审记忆的只读 JSON 弹窗（`L37-L58, L305-L336, L637-L638`）。
- 工具卡片（折叠、参数/结果、耗时、失败/停止态）（`L574-L583, L613-L615`）。
- 状态行（阶段/耗时/停止提示/保存路径）、上下文行、token 行、自动跟随滚动（`L539, L551-L560, L584-L586, L616-L617`）。
- 窄屏隐藏侧栏并保留 `Ctrl+R`（`L246-L247`；`tests/test_tui.py:L234-L239`）。
- 草稿保留的编辑器体验（逻辑本身是 P0，见上）。

**P2：舒适度/生态，第一期直接不做或延后**

- 鼠标点击按钮、焦点样式、主题、通知 Toast、tooltip、Footer（可换成固定快捷键提示行）。
- 宽屏侧栏布局（先单栏 + 历史选择器即可，参考窄屏分支）。
- 富 Markdown（表格、代码高亮、CJK 精细折行）；首版可只做纯文本或基础 Markdown。
- 飞书通道、配对/解绑弹窗、`lark-oapi` 长连接（整块后置，见 §6）。
- 极窄/极矮终端适配、IME 细节、跨平台终端打磨。

**关键判断**：P0 全部可在 plain 模式或 CLI 子命令中满足；P1 才是 Textual TUI 的不可替代部分。因此「先 plain」不是降级，而是先锁定必须守住的契约。

## 3. Rust 候选调研（一手资料）

### 3.1 主选：ratatui 0.30.2 + crossterm 0.29.0

- **ratatui 0.30.2**（2026-06-19 发布；MSRV 1.88.0；edition 2024；MIT；仓库 `ratatui/ratatui`；crates.io 累计下载 85,102,858、近 90 天 32,610,097，抓取于 2026-12-19）。默认 feature：`crossterm`、`all-widgets`、`layout-cache`、`macros`、`underline-color`。0.30 起拆为 `ratatui-core` / `ratatui-widgets` / 各后端 crate，应用仍应使用 `ratatui` 主 crate。来源：[crates.io](https://crates.io/crates/ratatui)、[docs.rs](https://docs.rs/ratatui/latest/ratatui/)、[仓库](https://github.com/ratatui/ratatui)。
- **架构事实**：立即模式（每帧重画全部 widget）；库**不处理输入事件**；终端尺寸变化不会自动重绘，应用需继续事件循环再 `draw`；提供 `run()`/`init()`/`restore()` 与 panic hook；`Terminal::draw` 做 diff；`Viewport` 支持全屏/内联；后端可选 crossterm、termion、termwiz、termina；`crossterm` feature 默认重导出 crossterm 0.29.0。来源：[docs.rs crate 文档](https://docs.rs/ratatui/latest/ratatui/)。
- **内置 widget**：`Block`、`Paragraph`、`List`/`ListState`、`Table`/`TableState`、`Tabs`、`Scrollbar`/`ScrollbarState`、`Gauge`、`LineGauge`、`Sparkline`、`Chart`、`Canvas`、`Clear`、`Fill`、`BarChart`、`calendar`（feature `widget-calendar`），无 TextArea、无 Markdown、无 Collapsible、无 Button、无 Modal、无 ListView 式交互列表。来源：[widgets 模块](https://docs.rs/ratatui/latest/ratatui/widgets/index.html)。
- **测试**：`ratatui::backend::TestBackend` 是内存后端，支持 `new(w,h)`、`resize`、`buffer()`、`assert_buffer_lines`、`assert_cursor_position`、`scrollback` 等，用于整终端集成测试；文档建议 widget 单测直接针对 buffer。来源：[TestBackend](https://docs.rs/ratatui/latest/ratatui/backend/struct.TestBackend.html)。
- **crossterm 0.29.0**（2025-04-05 发布；MSRV 1.63.0；MIT；仓库 `crossterm-rs/crossterm`；累计下载 262,588,949、近 90 天 68,774,804，抓取于 2026-12-19）。默认 feature：`bracketed-paste`、`events`、`windows`、`derive-more`；可选 `event-stream`、`serde`、`osc52`、`use-dev-tty`。来源：[crates.io](https://crates.io/crates/crossterm)、[README](https://github.com/crossterm-rs/crossterm/blob/master/README.md)。
- **输入能力**：`Event` 含 `Key`、`Mouse`、`Paste`（bracketed-paste）、`Resize`、`FocusGained/FocusLost`；`KeyEvent` 带 `KeyCode`、`KeyModifiers`、`KeyEventKind`；`EventStream`（`event-stream` feature，futures Stream）；`read`/`poll` 与 `EventStream` 不可混用，也不能跨线程调用；鼠标/焦点默认关闭，需 `EnableMouseCapture`/`EnableFocusChange`，括号粘贴需 `EnableBracketedPaste`；提供 `KeyboardEnhancementFlags`（kitty 键盘协议）：`DISAMBIGUATE_ESCAPE_CODES` 用 CSI-u 明确区分 Escape 与带修饰键，`REPORT_ALL_KEYS_AS_ESCAPE_CODES` 等，仅对兼容终端有效。来源：[event 模块](https://docs.rs/crossterm/latest/crossterm/event/index.html)、[KeyboardEnhancementFlags](https://docs.rs/crossterm/latest/crossterm/event/struct.KeyboardEnhancementFlags.html)。
- **平台**：README 声明支持 UNIX 终端与 Windows 7 及以上的 Windows 终端；已测试列表包含 Windows Console Host、Windows Terminal、GNOME Terminal、Konsole、Kitty、Alacritty、macOS 等。来源：[README](https://github.com/crossterm-rs/crossterm/blob/master/README.md)。qagent 启动器目标为 Windows x64、macOS Intel/Apple Silicon、Linux x64/ARM64，Termux 是实验路径（`README.md:L45-L47`）。

**对 qagent 的含义**：ratatui 只解决「画」，不解决「控件与交互」。Textual 的 `TextArea`/`Markdown`/`Collapsible`/`ModalScreen`/`ListView`/focus/mouse 都要用生态 crate 或自研补上。

### 3.2 生态组件（版本与兼容性）

| 组件 | 版本/日期 | 依赖与兼容 | 能补什么 | 限制/注意 |
|---|---|---|---|---|
| **ratatui-textarea** | 0.9.5 / 2026-11-28；仓库 `ratatui/ratatui-textarea`（`tui-textarea` 的独立 fork，ratatui 组织维护） | 依赖 `ratatui-core ^0.1.1`、`ratatui-widgets ^0.3.1`、`unicode-segmentation`、`unicode-width`；ratatui 0.30.2 依赖 `ratatui-core ^0.1.2`、`ratatui-widgets ^0.3.2`，**Cargo 约束兼容**（未编译验证） | 多行编辑：插入/删除、自动滚动、Emacs 风格键位、撤销/重做、行号、光标行高亮、字符/单词软折行、正则搜索、选区、鼠标滚动、yank、多实例；`&TextArea` 实现 `Widget` | 默认键位与 qagent 全局键冲突：`Ctrl+R` 重做、`Ctrl+X` 剪切、`Ctrl+C` 复制、`Ctrl+U` 撤销、`Ctrl+Y` 粘贴、`Ctrl+P/N` 上下行、`Ctrl+J` 删至行首、`Enter` 换行；应用需先拦截全局键或用 `input_without_shortcuts` 自定义映射。文档未描述外部 `Event::Paste` 的直接处理，需应用层写入并验证。来源：[docs.rs](https://docs.rs/ratatui-textarea/latest/ratatui_textarea/)、[crates.io](https://crates.io/crates/ratatui-textarea)、[依赖](https://crates.io/api/v1/crates/ratatui-textarea/0.9.5/dependencies) |
| **tui-textarea-2** | 0.14.1 / 2026-12-10；仓库 `srothgan/tui-textarea` | dev 依赖 ratatui ^0.30.0；`ratatui-core ^0.1.0`、`ratatui-widgets ^0.3.0`（可选）、crossterm ^0.29（可选） | 同为 `tui-textarea` 的维护分支；crates.io 描述为多行编辑器 | 作为 ratatui-textarea 的备选；功能与 API 差异未核实。来源：[crates.io](https://crates.io/crates/tui-textarea-2)、[依赖](https://crates.io/api/v1/crates/tui-textarea-2/0.14.1/dependencies) |
| **tui-markdown** | 0.3.15 / 2026-12-10；MIT OR Apache-2.0；MSRV 1.88；仓库 `joshka/tui-markdown`；累计 812,192 / 近期 330,734 下载 | 依赖 `pulldown-cmark ^0.13.5`、`ratatui-core ^0.1.2`、`itertools`、`tracing`；dev 依赖 ratatui ^0.30；默认 feature `highlight-code`（`syntect` + `ansi-to-tui`） | Markdown → `ratatui::text::Text`：标题、列表、代码块、引用、表格（Unicode 边框、终端显示宽度、对齐；`Options::table_width` 设置折行宽度）、行内格式；`Options::render_events` 可渲染已解析事件（利于流式分段）；可关闭默认 feature 去掉语法高亮 | 输出是 `Text` 不是带滚动的 widget；无折叠、无自动跟随；宽度变化需重渲染；CJK 正文折行、未闭合 Markdown 片段需实测。来源：[docs.rs](https://docs.rs/tui-markdown/latest/tui_markdown/)、[crates.io](https://crates.io/crates/tui-markdown)、[依赖](https://crates.io/api/v1/crates/tui-markdown/0.3.15/dependencies) |
| **pulldown-cmark** | 0.13.6 / 2026-10-30；累计 250,862,656 下载 | CommonMark 拉取解析器 | 若 tui-markdown 的默认渲染不满足，可基于事件流自写 renderer；也可配合自定义样式与分段缓冲 | 自写 renderer 即自己承担表格/折行/样式工作。来源：[crates.io](https://crates.io/crates/pulldown-cmark) |
| **ratatui-markdown**（可选） | 0.3.7 / 2026-11-21；仓库 `celestia-island/ratatui-markdown`；累计 12,881 / 近期 7,631 下载 | 依赖 ratatui ^0.30；crate 体积 8,395,768 字节；默认 feature：`markdown`、`scroll`、`tree`、`preview`、`mermaid`、`image`、`viewer` | 同时提供 Markdown、可折叠 JSON/TOML 树（`CollapsibleTree`）、混合滚动（`HybridScrollView`）、`MarkdownPreview`、主题、CJK 宽度 | **crates.io 标注 `LicenseRef-sysl-1.0`（非 MIT/Apache 常见 SPDX），采用前需确认许可**；默认带入 mermaid/image 依赖，应 `default-features = false, features = ["markdown","scroll"]` 试用；版本年轻，质量/流式/性能未验证。来源：[crates.io](https://crates.io/crates/ratatui-markdown)、[docs.rs](https://docs.rs/ratatui-markdown/latest/ratatui_markdown/) |
| **tui-realm / tui-realm-stdlib** | 4.1.0 / 2026-05-02；仓库 `veeso/tui-realm`；累计 286,090 / 近期 50,728 | 依赖 ratatui ^0.30、crossterm ^0.29（可选）、可选 tokio；stdlib 4.1.0 | React/Elm 风格组件框架：Input、List、Select、Table、Textarea（多行多风格自动折行 + 滚动）、Checkbox、Radio、Paragraph、Spinner 等；可省去自建组件树/焦点/订阅 | stdlib 无 Markdown、无折叠卡片；Textarea 文档未列编辑/光标能力（编辑型输入为 Input），不能直接替代多行编辑器；仍需引入或自建 Markdown/编辑器组件；多一层框架抽象。来源：[crates.io](https://crates.io/crates/tuirealm)、[依赖](https://crates.io/api/v1/crates/tuirealm/4.1.0/dependencies)、[stdlib 组件](https://docs.rs/tui-realm-stdlib/latest/tui_realm_stdlib/components/index.html) |
| **cursive** | 0.21.1 / 2024-08-03；仓库 `gyscos/cursive`；累计 2,349,130 / 近期 352,946 | 自带 view 树与回调；crossterm 后端可选用 | 保留式视图树、Dialog/EditView/TextView/SelectView/ScrollView 等，弹窗与表单较省事；有 dummy backend 便于测试 | 最近发布停留在 2024-08；无 Markdown/折叠/富代码渲染；生态与 ratatui 不互通；需要评估维护活跃度。来源：[crates.io](https://crates.io/crates/cursive)、[docs.rs](https://docs.rs/cursive/latest/cursive/) |
| **iocraft** | 0.9.7 / 2026-12-08；仓库 `ccbrown/iocraft`；累计 263,011 / 近期 89,347 | React-like 声明式；flexbox 由 taffy 提供；crossterm 后端；`MockTerminalConfig` 测试 | 声明式 `element!`、hooks、事件处理、全屏应用、内置 `TextInput`、flexbox 布局；有测试配置 | 非 ratatui 生态；文档示例组件只列 TextInput，未核实是否有多行编辑器；无 Markdown/折叠；复杂滚动、焦点、富文本仍需自建；团队需接受 React 心智模型。来源：[crates.io](https://crates.io/crates/iocraft)、[docs.rs](https://docs.rs/iocraft/latest/iocraft/) |

**异步/事件接入**（未选型，取决于 Rust 核心实现）：Textual 用后台线程 + 队列 + 50ms 定时器；Rust 可选 tokio（1.54.2，2026-12-11，来源：[crates.io](https://crates.io/crates/tokio)）任务 + `mpsc` + `tokio::time::interval`，配合 crossterm `EventStream` 在 `select!` 中收键盘事件；或保留 `std::thread` + 通道，并在同一线程用 crossterm `read/poll` 或单独事件线程 + 通道（注意 crossterm 不允许多线程混用 read/poll/EventStream）。两种方案都能映射现有 `on_progress` 队列，具体取决于核心 agent 的异步模型【未验证】。

### 3.3 候选对比

| 维度 | ratatui + crossterm | tui-realm | cursive | iocraft |
|---|---|---|---|---|
| 定位 | 立即模式渲染库 + 终端事件 | 组件框架（基于 ratatui） | 保留式视图/回调 | 声明式 React-like |
| TUI 控件 | 基础 widget，其余自建 | 中等（表单/列表/展示型 Textarea） | 较丰富（对话框/编辑/滚动） | 基础 + TextInput |
| Markdown / 折叠卡片 / 富流式 | 需 tui-markdown 或自建 | 同左，额外框架 | 自建 | 自建 |
| 与 ratatui 生态 | 原生 | 绑定 ratatui 0.30 | 独立 | 独立 |
| 活跃度（抓取日） | 0.30.2（2026-06）；crossterm 0.29（2025-04）；ratatui-textarea 0.9.5（2026-11） | 4.1.0（2026-05） | 0.21.1（2024-08） | 0.9.7（2026-12） |
| 测试手段 | TestBackend 缓冲断言 | 可复用 ratatui TestBackend | dummy backend | MockTerminalConfig |
| 对 qagent 的风险 | 控件自建量最大 | 额外抽象，富文本仍缺 | 维护节奏偏慢，生态弱 | 非主流路线，富文本仍缺 |

**推荐**：主路线仍是 **ratatui + crossterm + ratatui-textarea + tui-markdown**；tui-realm 只在团队明确想要组件化框架时考虑；cursive/iocraft 不建议作为第一期主选。`ratatui-markdown` 只在愿意接受许可审查并做原型验证时试用于「折叠 JSON/工具块」，不进入默认依赖。

## 4. 方案与建议

### 方案 A：完整 Rust TUI（第一期）

- 范围：对齐当前 TUI（不含 Feishu）：聊天/命令、多行编辑与快捷键、侧栏与历史弹窗、上下文/状态/持仓/记忆弹窗、推理折叠、工具卡片、取消与草稿、窄屏、流式与滚动跟随、Markdown 渲染、通知、状态行。
- 依赖：`ratatui 0.30.x`、`crossterm 0.29.x`（`event-stream`）、`ratatui-textarea 0.9.x`、`tui-markdown 0.3.x`（按需关闭 `highlight-code`）、`serde_json`、按核心选型加入 `tokio`（或 std 线程/通道）；测试用 `TestBackend`。MSRV 至少 1.88（ratatui/tui-markdown 要求）。
- 工作量【估算】：15–25 人日（见 §5 拆分）。主要不确定性是终端差异与测试驱动，不在业务逻辑。
- 风险：Shift+Enter/`Ctrl+J`/粘贴/IME 在三平台终端表现不一致；Textual 的控件（焦点、鼠标、模态、可变高度滚动）全部要自己实现；UI 与核心并发/取消契约调试成本；Markdown 流式重排与长报告性能；团队需熟悉立即模式。
- 结论：**不适合作为第一期唯一交付**；可以在 plain 跑通后作为第二期，并先做裁剪版。

### 方案 B：第一期 plain 行模式，TUI 第二期（推荐）

- 第一期：Rust CLI 提供 `qagent chat --plain`（非 TTY 自动 plain），复用 `run_research` 与同一套 slash 命令。需要补齐的是：
  - 协作式取消（目前 plain 依赖 `KeyboardInterrupt`/SIGINT，`cli.py:L424-L426`；改为首次 Ctrl+C 置取消标记、在 agent 边界检查、保存后再退出；与 TUI 的 `Esc` 语义一致）。
  - 进度输出：把 `tool_start`/`tool_end`（可选参数/结果摘要）、`request`/`reasoning`/`tokens` 按用户友好格式打印；可保留纯行模式，不引入 ANSI 光标控制。
  - 多行输入暂以单行为主（`input()` 一次一行）；可在帮助中说明粘贴多行会作为一行提交，或提供 `--file`/编辑后输入；这是与 TUI 的已知差距。
  - 将 `test_tui.py` 中与 UI 无关的契约（草稿保留、取消保存、截断不发布、持仓边界、记忆审批、会话链）转成 CLI/核心测试。
- 工作量【估算】：若 Rust CLI/核心/Store 已在第一期范围内，plain 只是其中一条命令，额外 2–4 人日用于取消语义、进度格式与测试；不含 CLI/Store 本身。
- 第二期：按需要做裁剪版 TUI（见方案 A 拆分中的 P0+P1 子集，8–13 人日【估算】），再决定是否补齐完整等价。飞书更后。
- 优点：第一期交付风险最低；先验证用户是否真的需要 TUI 与哪些交互；P0 约束在 plain 已可测试；不引入文本渲染与终端兼容性风险。
- 缺点：交互舒适度下降；没有实时流式草稿、卡片、历史选择器；需要接受「第一期交互较朴素」。

### 方案 C：保留 Python Textual，不移植 TUI

- 形式 C1：整个会话层继续 Python，Rust 只做核心库/服务器（甚至保留 Python agent）。这等于放弃「单一 Rust 二进制」目标，保留 Python 3.12 + uv + Textual 运行时与 Textual 8.x 维护面；如果 Rust 移植的核心目的是去 Python 运行时，此方案与之冲突。
- 形式 C2：Rust 核心 + Python Textual 外壳，通过 JSONL/子进程/IPC 传事件。短期可最快复用成熟 TUI（Textual 8.2.8），但需要定义稳定协议、进程生命周期、取消/背压、错误传播、打包两份运行时；长期仍是双份 UI/协议维护。工作量【估算】4–8 人日（不含核心协议设计验证），风险在进程/流式/取消边界与分发复杂度。
- 仓库当前文档说明了 Textual TUI 的原始理由：复用成熟组件、保留 Python 单 Agent，而非移植编码运行器（`docs/DEVELOPMENT.md:L66`）；这不能直接推出「Rust 核心仍应保留 Python TUI」。若第一期以「尽快有交互界面」为最高优先级，C2 可作为过渡；但不应作为终态默认。
- 结论：**不作为推荐路线**；仅在 Rust 核心已定但 TUI 必须立刻上线、且团队接受过渡性双运行时的时候采用，并写明退出条件。

**最终建议**：选 **B**。第一期只交付 plain；在第二期用 ratatui 生态做裁剪版 TUI（先 P0+P1，非 P2），验证后再补完整；Feishu 放到 TUI 之后。

## 5. 工作量估算与依赖清单

### 5.1 估算假设

- 1 名熟悉 Rust 与 ratatui 的工程师；Rust 核心 agent、Store、CLI、事件契约已完成，可在测试中注入合成事件；不含核心/Store/CLI 移植、npm 启动器/打包、发布与平台签名。
- 含单元/快照测试与文档；含基本跨平台终端手测，但不含长时间 IME/宽字符/协议兼容性打磨（单列）。
- 数字均为【估算】，未经原型实现验证。

### 5.2 完整 Rust TUI 拆分（不含 Feishu）

| 模块 | 内容 | 人日【估算】 |
|---|---|---:|
| 终端骨架与事件循环 | `ratatui::run/init/restore`、crossterm 事件、tick、取消信号、退出时保存、panic 恢复 | 1.5–2.5 |
| 布局与响应式 | 单栏/侧栏、宽 <100 隐藏侧栏；极矮兜底；状态行/输入区/动作提示 | 1–2 |
| Composer | 集成 ratatui-textarea；Enter 提交、Shift+Enter/Ctrl+J 换行、粘贴、选区复制、`Ctrl+↑` 回填、12000 限制、草稿保留；与全局键冲突处理 | 2–3.5 |
| Transcript 状态机 | 可变高度条目（用户/推理/工具/回答/状态）、折叠展开、工具运行→完成/失败/停止、增量更新、滚动与跟随底部 | 3–5 |
| Markdown | tui-markdown 渲染、流式草稿分段/未闭合语法、宽度变化重渲染、缓存、CJK/宽字符验证、窄屏表格 | 1.5–2.5 |
| 弹窗与焦点路由 | 通用模态层（Clear + 滚动 + 关闭）、会话选择器（≤100）、上下文/状态/持仓/记忆、按键优先级（模态 > 全局 > 编辑器） | 2–3.5 |
| 业务接线 | 会话链恢复/清持仓、`/` 命令、记忆审批、上下文行/token/通知/报告路径、`busy` 状态机 | 1–2.5 |
| 测试与工具 | TestBackend 快照（110×38、70×25 等）、事件注入驱动状态机、按键/取消/草稿/审批测试；对照 `tests/test_tui.py` | 2–3.5 |
| 终端兼容性打磨 | Windows Console Host / Windows Terminal / macOS / Linux / Termux；Shift+Enter、粘贴、IME、宽字符、resize、恢复终端 | 1–3 |
| **合计** |  | **15–25 人日** |

裁剪版 TUI（P0+P1，去除宽屏侧栏、鼠标/按钮、语法高亮、通知/主题、部分弹窗复用、复杂终端打磨）【估算】**8–13 人日**，建议作为第二期默认档位。

### 5.3 依赖清单（TUI 路线）

| 依赖 | 建议版本 | 用途 | 关键事实（抓取于 2026-12-19） |
|---|---|---|---|
| `ratatui` | `0.30.x`（现 0.30.2） | 渲染、布局、widget、TestBackend | MSRV 1.88；edition 2024；MIT；默认含 crossterm 后端 |
| `crossterm` | `0.29.x`（现 0.29.0） | 输入/终端控制；需 `event-stream` 接异步 | MSRV 1.63；MIT；与 ratatui 0.30 默认版本一致 |
| `ratatui-textarea` | `0.9.x`（现 0.9.5） | 多行编辑器 | 与 ratatui 0.30 的 core/widgets 约束兼容（未编译）；默认键位需覆盖 |
| `tui-markdown` | `0.3.x`（现 0.3.15） | Markdown → `Text` | MIT OR Apache-2.0；MSRV 1.88；默认 `highlight-code` 拉入 syntect/ansi-to-tui，可按需关闭 |
| `pulldown-cmark` | `0.13.x`（现 0.13.6，tui-markdown 已带） | 自写 renderer 时直接使用 | CommonMark 拉取解析 |
| `serde_json` | 跟随核心 | 上下文/状态/持仓 JSON 弹窗 | 核心已需序列化 |
| `tokio`（可选） | `1.x`（现 1.54.2） | 异步任务/定时器/通道 | 若核心用 tokio 则自然复用；否则可用 std 线程 + 通道 |
| `ratatui-markdown`（可选、不默认） | `0.3.x`（现 0.3.7） | 折叠 JSON/TOML 树、混合滚动、MarkdownPreview | ratatui ^0.30；许可为 `LicenseRef-sysl-1.0`，需审查；体积 8.4MB，默认 feature 多 |

### 5.4 方案对比（含 Feishu 与否）

| 方案 | 估算【估算】 | 依赖/运行时 | 风险 | 结论 |
|---|---|---|---|---|
| A 完整 Rust TUI（不含 Feishu） | 15–25 人日；裁剪版 8–13 人日 | 上述 Rust 依赖，单一 Rust 运行时 | 终端差异、控件自建、测试驱动、进度不确定 | 第二期；先裁剪 |
| B 第一期 plain，第二期 TUI | plain 增量 2–4 人日（前提：CLI/核心已含） | 无额外 UI 依赖 | 交互朴素；需接受无多行/无实时草稿 | **推荐** |
| C1 保留 Python 会话层/Textual | 取决于是否保留 Python agent；保留即放弃单二进制目标 | Python 3.12 + Textual 8.2.8 + uv + Rust（若混合） | 目标冲突、长期双栈 | 不推荐 |
| C2 Rust 核心 + Python Textual 桥 | 4–8 人日【估算】 | Python + Rust 双运行时、IPC/子进程 | 协议、流式/取消、打包与维护双份 | 仅作过渡 |
| Feishu 后置（TUI 之后） | +5–10 人日【估算】，不含 Rust 传输选型/PoC | 需要飞书传输 SDK/协议、Store 通道表、配对 UI | 长连接、配对安全、跨平台 | 第二期之后；不进第一期 |

## 6. Feishu 通道评估

### 6.1 输入输出（已核实）

- 配置：仅从进程环境读 `FEISHU_APP_ID`、`FEISHU_APP_SECRET`；只设其一抛 `ValueError`，两者皆空则禁用（`feishu.py:L15-L28`；测试 `tests/test_feishu.py:L10-L17`）。
- 输入：`FeishuBridge` 在独立线程 + asyncio 事件循环里用官方 `lark_oapi.channel` 的 `Events`/`FeishuChannel(transport="ws")` 建长连接；收到 `MESSAGE` 后投递 `feishu_message`，字段为 `conversation_id`（chat_id）、`conversation_type`（chat_type）、`subject_id`、`subject_name`、`text`（`content_text` 去空白）、`message_id`、`mentioned_bot`（`feishu.py:L68-L119`）。断线 5 秒重连，`feishu_ready`/`feishu_error` 入队（`L92-L105`）。
- 输出：`send(conversation_id, text, reply_to)` 发送 `{"markdown": text}`，可选 `reply_to`（`L121-L127`）；长消息按 4000 字符切分，优先在换行处切（`L31-L44, L495-L503`）；失败 `notify("飞书发送失败：…")`（`L502-L503`）。
- 绑定/配对：TUI 启动时自动 `start()`，退出 `stop()`（`tui.py:L237-L244`）。未知会话首次消息创建 pending 配对（1 小时有效，8 位无歧义字符码，`feishu.py:L11-L12, L47-L48`），在本地 TUI 弹 `PairingScreen` 由用户批准/拒绝/稍后；未绑定会话只收到「请等待确认」回复，不调用模型（`tui.py:L438-L493`）。解绑走 `BindingsScreen`（`L105-L131, L420-L436`）。
- 群聊/私聊：`group`/`topic` 必须 `@机器人`，否则忽略；群聊与私聊绑定分开（`tui.py:L442-L445`；`README.md:L77`）。
- 权限/隔离：飞书侧管理命令（`/approve`、`/reject`、`/memory`、`/state`、`/context`、`/exit`）一律拒绝并提示只能在本机 TUI 执行（`tui.py:L461-L463`）；绑定后只调用受限 agent，`stream=False`、`allowed_files=[]`、`local_context=False`、不传 `portfolio`（`L510-L511`；`tests/test_tui.py:L97`）；会话只沿用自身父链历史（`L467-L473`）；同一会话串行，忙时提示稍后再试（`L464-L466`）；报告落盘并写回 `channel_session`（`L505-L516`）；结果按 4000 字切分回复（`L593-L598`）。
- 生命周期：长连接只随 TUI 进程存活，关闭 TUI 即离线；密钥不写入 SQLite/报告/日志（`README.md:L188`）。
- 依赖：Python 官方 `lark-oapi` 1.7.3（`pyproject.toml:L24`；`uv.lock`），无法直接用于 Rust。

### 6.2 是否适合第一期 Rust 范围

**结论：不适合。建议整体后置，甚至在 Rust 首版范围之外。**

1. **非核心价值、第二入口**：仓库自己的迁移盘点把飞书通道（`feishu.py` + pairing）列为「该丢的：第二个入口，第一种攻击面，和核心价值无关」（`docs/CONSTRAINTS.md:L68`）。第一期应把预算压在核心研究链路与 P0 约束上。
2. **强依赖 TUI**：配对批准/拒绝/解绑是模态 UI 操作，管理命令被明确限制在本机 TUI（`tui.py:L73-L131, L461-L463`；`README.md:L75-L77`）。若第一期只做 plain，则没有自然的宿主界面；要把飞书塞进 plain，就得新增无头配对命令或常驻服务，等于新建一套授权交互，超出裁剪目标。
3. **需要新的传输实现与许可/合规核实**：现有桥接是围绕 Python 官方 SDK 的 149 行薄封装（`feishu.py`）。Rust 侧需重新选择并验证飞书长连接/事件订阅实现（本调研未做 lark crate 选型，标未验证）；还要处理凭证、重连、消息切分、Markdown 渲染差异、群聊 @ 识别等。
4. **额外 Store 与并发面**：需要 `pairing_request`、`pairing_decide`、`channel_binding(_list)`、`channel_unbind`、`channel_session(_set)` 等表/接口（`tui.py:L425-L436, L446-L473, L514`；TUI 实际使用的 Store 方法清单见本节末）。加上按会话串行、只跑自有历史、隔离本地记忆/文件/持仓等规则，是独立于核心的子工程。
5. **测试与运行成本**：现有测试只覆盖配置校验、配对码、切分（`tests/test_feishu.py`）以及用 `FakeFeishu` 的配对批准/绑定轮次（`tests/test_tui.py:L95-L124`）；真实长连接只能在有凭证时人工验证，跨平台（尤其 Windows）行为需单独验收。

**若业务上必须第一期支持飞书**：需要同时接受（a）建设 TUI（至少配对/解绑弹窗）或新增无头配对与本地授权命令，（b）引入并验证 Rust 传输实现，（c）扩展 Store；估算比「plain/TUI 后置」方案多 **5–10 人日**【估算，不含传输选型 PoC 与许可/平台验证】，不建议作为第一期目标。

**附：TUI 使用的 Store 面**（Rust Store 若保留 TUI/Feishu 需覆盖）：`list_runs`、`get_run`、`memory_list`、`memory_approve`、`memory_reject`、`channel_binding`、`channel_binding_list`、`channel_session`、`channel_session_set`、`channel_unbind`、`pairing_request`、`pairing_decide`（`tui.py` 全文；`tui.py:L133-L141, L249-L282, L331-L350`）。

## 7. 若进入第二期：验收与测试建议

- **把逻辑与渲染分离**：把发送校验、草稿保留、`busy` 状态机、命令解析、会话链恢复、取消信号、事件归并做成纯状态机（可单测），渲染只读状态。Textual 的 `run_test` + `pilot`（`tests/test_tui.py` 用 `size=(110,38)`、`resize_terminal(70,25)`、`press`、`click`）在 ratatui 没有等价物，用「事件注入 + 状态断言 + TestBackend 快照」替代。
- **对照 `tests/test_tui.py` 建验收项**：
  - 草稿：非法持仓/未知 ID/超长/`busy` 时提交均保留；`Shift+Enter` 插入换行；`Esc` 取消后草稿仍在；取消落盘 `cancelled`、运行链保留（`L126-L175, L177-L242`）。
  - 流式：`stream` 草稿被最终 `report` 替换；取消/截断不发布（可移植 `L52-L91` 的用例思路到核心/事件归并层）；每 tick 合并；仅底部时跟随滚动。
  - 工具卡片：`tool_start` →「运行中」；`tool_end` → 完成/失败 + 秒数；取消后「已停止」；参数/结果可滚动。
  - 弹窗：`Ctrl+X` 显示上下文 JSON；`Esc` 关闭；`/memory` 显示 pending；`/approve` 前缀唯一才生效；`Ctrl+R` 选择历史并恢复；`/new` 清空历史/持仓。
  - 推理：无推理时显示固定提示；`Ctrl+T`/`--no-thinking`；完成后折叠。
  - 窄屏：TestBackend `resize(70, 25)` 后侧栏消失、历史选择器仍可打开；另加极矮终端（如 20×8）兜底，不崩溃。
  - 安全/隔离：日志与快照中不出现密钥；Feishu 若后置则无需移植配对测试。
- **渲染快照**：TestBackend + `assert_buffer_lines`（注意 CJK 宽字符占两列，断言需按测试终端宽度构造）；Markdown 表格在 `table_width` 改变后重渲染；流式未闭合 Markdown（半个表格/未闭合代码块）不应 panic 或吞掉后续文本。
- **终端手测矩阵**：Windows Console Host、Windows Terminal、macOS Terminal（或 iTerm2）、Linux 常见终端、Termux（实验）；检查 Shift+Enter/Ctrl+J/粘贴/IME/宽字符/resize/退出恢复；不达标时以 `Ctrl+J` 为明确后备并写进帮助。
- **不做**：不把 `run_test` 级交互自动化硬搬成终端自动化；不把合成数据测试说成真实 API 验证（遵循 `docs/DEVELOPMENT.md:L54, L62` 的验收口径）。

## 8. 未验证与待决项

- **未验证（本调研未编译/未跑原型）**：
  - ratatui 0.30.2 + ratatui-textarea 0.9.5 + tui-markdown 0.3.15 + crossterm 0.29.0 的联合编译与 API 兼容性（仅核对 Cargo 约束与文档）。
  - Shift+Enter 在目标终端的可区分性：crossterm 文档只说明 kitty 键盘协议下通过 `KeyboardEnhancementFlags` 消除修饰键歧义；非兼容终端/Windows Console Host 的实际行为未测。`Ctrl+J` 后备在各终端是否与 Enter 冲突也未测。
  - `Event::Paste` 与 ratatui-textarea 外部粘贴的衔接（文档未直接说明）、IME 组合输入、中文宽字符折行与 Markdown 表格宽度。
  - tui-markdown 对未闭合/流式 Markdown 的容错与性能；CJK 正文折行效果。
  - `ratatui-markdown` 的许可条款内容、运行时质量、CJK 支持与流式表现。
  - 飞书 Rust 侧传输方案/官方 SDK 可用性（本调研按要求未展开）。
  - 终端矩阵在 Termux、macOS 上的实际表现。
- **待决项**：第一期是否接受无实时草稿/无多行编辑；第二期 TUI 做裁剪版还是完整等价；若保留 Python Textual 过渡，退出条件与最长保留期限；飞书是否进入产品路线图，以及若进入由谁负责传输选型与许可审查。

## 9. 参考链接（一手来源）

- ratatui：[crates.io](https://crates.io/crates/ratatui)｜[docs.rs 0.30.2](https://docs.rs/ratatui/latest/ratatui/)｜[widgets](https://docs.rs/ratatui/latest/ratatui/widgets/index.html)｜[TestBackend](https://docs.rs/ratatui/latest/ratatui/backend/struct.TestBackend.html)｜[GitHub](https://github.com/ratatui/ratatui)
- crossterm：[crates.io](https://crates.io/crates/crossterm)｜[event 模块](https://docs.rs/crossterm/latest/crossterm/event/index.html)｜[KeyboardEnhancementFlags](https://docs.rs/crossterm/latest/crossterm/event/struct.KeyboardEnhancementFlags.html)｜[README](https://github.com/crossterm-rs/crossterm/blob/master/README.md)
- ratatui-textarea：[crates.io](https://crates.io/crates/ratatui-textarea)｜[docs.rs](https://docs.rs/ratatui-textarea/latest/ratatui_textarea/)｜[依赖](https://crates.io/api/v1/crates/ratatui-textarea/0.9.5/dependencies)｜[仓库](https://github.com/ratatui/ratatui-textarea)
- tui-textarea-2：[crates.io](https://crates.io/crates/tui-textarea-2)｜[依赖](https://crates.io/api/v1/crates/tui-textarea-2/0.14.1/dependencies)
- tui-markdown：[crates.io](https://crates.io/crates/tui-markdown)｜[docs.rs](https://docs.rs/tui-markdown/latest/tui_markdown/)｜[依赖](https://crates.io/api/v1/crates/tui-markdown/0.3.15/dependencies)｜[仓库](https://github.com/joshka/tui-markdown)
- pulldown-cmark：[crates.io](https://crates.io/crates/pulldown-cmark)
- ratatui-markdown：[crates.io](https://crates.io/crates/ratatui-markdown)｜[docs.rs](https://docs.rs/ratatui-markdown/latest/ratatui_markdown/)
- tui-realm：[crates.io](https://crates.io/crates/tuirealm)｜[依赖](https://crates.io/api/v1/crates/tuirealm/4.1.0/dependencies)｜[stdlib 组件](https://docs.rs/tui-realm-stdlib/latest/tui_realm_stdlib/components/index.html)｜[仓库](https://github.com/veeso/tui-realm)
- cursive：[crates.io](https://crates.io/crates/cursive)｜[docs.rs](https://docs.rs/cursive/latest/cursive/)｜[仓库](https://github.com/gyscos/cursive)
- iocraft：[crates.io](https://crates.io/crates/iocraft)｜[docs.rs](https://docs.rs/iocraft/latest/iocraft/)｜[仓库](https://github.com/ccbrown/iocraft)
- tokio：[crates.io](https://crates.io/crates/tokio)
- 仓库内依据：[tui.py](../../src/qagent/tui.py)｜[cli.py](../../src/qagent/cli.py)｜[agent.py](../../src/qagent/agent.py)｜[feishu.py](../../src/qagent/feishu.py)｜[test_tui.py](../../tests/test_tui.py)｜[test_feishu.py](../../tests/test_feishu.py)｜[README.md](../../README.md)｜[DEVELOPMENT.md](../../docs/DEVELOPMENT.md)｜[CONSTRAINTS.md](../../docs/CONSTRAINTS.md)｜[pyproject.toml](../../pyproject.toml)
