"""User-only controls and terminal entry points."""
import argparse
import json
import os
import sys
from pathlib import Path

from .agent import backtest_report, clean, client_from_env, model_config, probe_tools, run_research


def parser():
    root = argparse.ArgumentParser(prog="qagent")
    sub = root.add_subparsers(dest="command", required=True)
    ask = sub.add_parser("ask")
    ask.add_argument("question")
    ask.add_argument("--file", action="append", default=[])
    chat = sub.add_parser("chat")
    chat.add_argument("--file", action="append", default=[])
    chat.add_argument("--plain", action="store_true", help="使用简易行模式（管道输入自动启用）")
    for command in (ask, chat):
        command.add_argument("--no-thinking", action="store_true", help="隐藏接口返回的推理内容")
        command.add_argument("--portfolio", help="本次本地会话持仓 JSON，含 cash 和 positions")
    sub.add_parser("allocation", help="查看固定 ETF 策略目标和调仓日期")
    plan = sub.add_parser("plan", help="按明确持仓生成调仓清单，无需模型")
    plan.add_argument("--cash", type=float, required=True)
    plan.add_argument("--position", action="append", default=[], metavar="CODE:QUANTITY:AVAILABLE")
    plan.add_argument("--fee-bps", type=float, default=5)
    plan.add_argument("--min-fee", type=float, default=5)
    sub.add_parser("review", help="核对原方案后各标的价格变化").add_argument("id")
    backtest = sub.add_parser("backtest")
    backtest.add_argument("--symbols", nargs="+", required=True)
    backtest.add_argument("--start", required=True)
    backtest.add_argument("--end", required=True)
    backtest.add_argument("--lookback", type=int, choices=[20, 60, 120], default=60)
    backtest.add_argument("--top-k", type=int, choices=[1, 2], default=2)
    backtest.add_argument("--rebalance", choices=["daily", "weekly"], default="weekly")
    backtest.add_argument("--initial-cash", type=float, default=100000)
    paper = sub.add_parser("paper", help="固定 ETF 历史虚拟盘与逐步决策记录").add_subparsers(dest="action", required=True)
    create_paper = paper.add_parser("create", help="从现有数据源建立历史回放账户（请求网络）")
    create_paper.add_argument("--start", required=True)
    create_paper.add_argument("--end", required=True)
    create_paper.add_argument("--initial-cash", type=float, default=100000)
    create_paper.add_argument("--source", choices=["akshare", "tencent"], default="akshare",
                              help="明确选择后复权日线来源，不自动切换")
    paper.add_parser("list")
    paper.add_parser("status").add_argument("id")
    step_paper = paper.add_parser("step", help="手动推进一次虚拟交易日")
    step_paper.add_argument("id")
    step_paper.add_argument("--action", dest="paper_action", choices=["execute", "hold"], required=True)
    step_paper.add_argument("--summary", required=True, help="简短公开决策理由")
    run_paper = paper.add_parser("run", help="由现有受限 Agent 逐日操作虚拟盘（请求模型）")
    run_paper.add_argument("id")
    run_paper.add_argument("--steps", type=int, default=1, help="本次最多生成 1–150 条连续决策记录")
    export_paper = paper.add_parser("export", help="导出已产生的记录，不含未来数据")
    export_paper.add_argument("id")
    export_paper.add_argument("--limit", type=int, default=150)
    episode = sub.add_parser("episode", help="调查、交易、持仓管理和复盘的完整机会生命周期").add_subparsers(dest="action", required=True)
    create_episode = episode.add_parser("create", help="冻结明确标的、历史行情与可得材料")
    create_episode.add_argument("--start", required=True)
    create_episode.add_argument("--end", required=True)
    create_episode.add_argument("--symbols", nargs="+", default=["510300"])
    create_episode.add_argument("--initial-cash", type=float, default=100000)
    create_episode.add_argument("--source", choices=["akshare", "tencent"], default="tencent")
    create_episode.add_argument("--event", required=True, help="当时已经发现的候选机会线索")
    create_episode.add_argument("--hypothesis", required=True, help="需要调查、支持或证伪的初始假设")
    create_episode.add_argument("--source-packet", help="用户指定的来源JSON；默认使用2024秋季官方资料包")
    for command in ("status", "export", "assess"):
        episode.add_parser(command).add_argument("id")
    run_episode = episode.add_parser("run", help="现有单Agent逐时研究、自主交易，并在结束后复盘")
    run_episode.add_argument("id")
    run_episode.add_argument("--steps", type=int, default=60)
    run_episode.add_argument("--stream", action="store_true", help="使用现有流式工具接口")
    run_episode.add_argument("--continue-after-partial", action="store_true", help="保留缺口并继续下一时点，已执行日不重做")
    memory = sub.add_parser("memory").add_subparsers(dest="action", required=True)
    add_memory = memory.add_parser("add")
    add_memory.add_argument("text")
    add_memory.add_argument("--category", choices=["preference", "project", "decision", "method", "constraint", "general"], default="general")
    edit = memory.add_parser("edit")
    edit.add_argument("id")
    edit.add_argument("text")
    for name in ("delete", "approve", "reject", "state", "export"):
        memory.add_parser(name).add_argument("id")
    for name in ("list", "pending"):
        memory.add_parser(name)
    runs = sub.add_parser("runs").add_subparsers(dest="action", required=True)
    runs.add_parser("list")
    runs.add_parser("show").add_argument("id")
    sub.add_parser("doctor").add_argument("--online", action="store_true")
    return root


def output(value):
    value = clean(value)
    print(value if isinstance(value, str) else json.dumps(value, ensure_ascii=False, indent=2))


def write_report(home, result, display=True):
    folder = home / "reports"
    folder.mkdir(parents=True, exist_ok=True)
    # Store IDs must never become paths supplied by models.
    run_id = str(result["run_id"])
    if not run_id or any(ch not in "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-" for ch in run_id):
        raise ValueError("无效的运行 ID")
    path = folder / f"{run_id}.md"
    path.write_text(clean(result["report"]), encoding="utf-8")
    if display:
        output(result["report"])
        print(f"\n运行: {run_id} | {result['status']} | {path}")
        for warning in (result.get("working_memory") or {}).get("warnings", []):
            output("[记忆维护] " + warning)


def doctor(online=False):
    config = model_config()
    presence = {"LLM_BASE_URL": bool(config["base_url"]), "LLM_MODEL": bool(config["model"]),
                "LLM_API_KEY": bool(config["api_key"])}
    output({"python": sys.version.split()[0], "configuration_present": presence,
            "configuration_source": config["source"], "model": config["model"]})
    if not all(presence.values()):
        return 1
    if online:
        client = client_from_env()
        try:
            probe_tools(client, config["model"])
        finally:
            client.close()
        output("工具调用能力验证成功。")
    return 0


def _chat_help():
    print("可直接问现在选什么、持仓怎么调。命令: /portfolio JSON 设置本次持仓 | /portfolio 查看 | /portfolio clear 清除 | /new 新会话 | /sessions 列出会话 | /resume ID 切换会话 | /open ID 查看报告 | /context 查看上轮注入 | /state 查看会话摘要和状态 | /memory 待确认记忆 | /approve ID | /reject ID | /thinking on|off | /exit")


def _chat_sessions(store):
    runs = store.list_runs()
    if not runs:
        print("暂无历史会话。")
        return
    print("最近会话:")
    for run in runs[:12]:
        question = run["question"].replace("\n", " ")[:52]
        print(f"  {run['id'][:8]}  {run['status']:<9}  {question}")


def _chat_run(store, prefix):
    matches = [run for run in store.list_runs() if run["id"].startswith(prefix)]
    if len(matches) != 1:
        raise ValueError("会话 ID 不唯一或不存在")
    return store.get_run(matches[0]["id"])


def _chat_open(store, prefix):
    run = _chat_run(store, prefix)
    result = run.get("result") or {}
    report = result.get("report") if isinstance(result, dict) else None
    print(report or json.dumps(result, ensure_ascii=False, indent=2))
    return run


def _position(value):
    try:
        symbol, quantity, available = value.split(":")
        return {"symbol": symbol, "quantity": int(quantity), "available_quantity": int(available)}
    except ValueError:
        raise ValueError("--position 格式为 CODE:QUANTITY:AVAILABLE，例如 510300:1000:1000") from None


def _direct_plan(args, store, home):
    from .planning import persist_plan, plan_rebalance, render_plan, review_plan, validate_portfolio
    run_id = store.create_run(f"{args.command} {getattr(args, 'id', '')}".strip(), kind=args.command)
    try:
        if args.command == "review":
            reviewed = review_plan(store, args.id)
            report = f"## 原方案价格核对\n\n原运行：{args.id}\n\n{reviewed['note']}\n\n"
            if reviewed.get("data"):
                report += "| 标的 | 原参考价 | 最新可得价 | 价格变化 | 报价时间 |\n| --- | ---: | ---: | ---: | --- |\n"
                for row in reviewed["data"]:
                    report += f"| {row['symbol']} | {row['reference_price']:.3f} | {row['latest_price']:.3f} | {row['price_change']:.2%} | {row.get('quote_time') or '未知'} |\n"
            report += "\n" + "\n".join("- " + text for text in reviewed.get("warnings", []))
            status = "completed" if reviewed["status"] == "success" else "partial"
            result = {"run_id": run_id, "status": status, "report": report,
                      "review": reviewed, "plan_reviews": [reviewed]}
        else:
            portfolio = None
            if args.command == "plan":
                portfolio = validate_portfolio({"cash": args.cash, "positions": [_position(p) for p in args.position],
                    "fee_bps": args.fee_bps, "min_fee": args.min_fee})
            plan = persist_plan(store, plan_rebalance(portfolio))
            status = "partial" if plan["status"] in ("data_blocked", "quotes_blocked", "needs_input", "expired") else "completed"
            result = {"run_id": run_id, "status": status, "report": render_plan(plan), "action_plans": [plan]}
        store.finish_run(run_id, clean(result), status=status)
        write_report(home, result)
        return 0 if status == "completed" else 1
    except BaseException as exc:
        store.finish_run(run_id, {"error": type(exc).__name__},
            status="cancelled" if isinstance(exc, KeyboardInterrupt) else "failed")
        raise


def main(argv=None):
    # Redirected Windows consoles default to the ANSI code page (cp1252 on CI and
    # some shells), which cannot encode the Chinese help/error text. The npm launcher
    # already runs Python in UTF-8 mode; make direct console-script invocations
    # ("uv run qagent --help") behave the same without touching StringIO test captures.
    for stream in (sys.stdout, sys.stderr):
        reconfigure = getattr(stream, "reconfigure", None)
        if reconfigure is None:
            continue
        try:
            if (getattr(stream, "encoding", "") or "").lower().replace("-", "") != "utf8":
                reconfigure(encoding="utf-8", errors="replace")
        except (OSError, ValueError):
            pass
    # Like Reasonix, a bare executable opens the interactive session. Explicit
    # subcommands remain available for scripts and automation.
    if argv is None:
        argv = sys.argv[1:]
    if not argv:
        argv = ["chat"]
    args = parser().parse_args(argv)
    store = None
    try:
        if args.command == "doctor":
            return doctor(args.online)
        from .store import Store
        home = Path(os.environ.get("QAGENT_HOME", str(Path.home() / ".qagent"))).expanduser().resolve()
        store = Store(home)
        if args.command == "episode":
            from . import episode
            from .episode_runner import export_episode, run_episode
            from .trajectory import assess_episode
            if args.action == "create":
                sources = None
                if args.source_packet:
                    path = Path(args.source_packet).expanduser().resolve(strict=True)
                    if path.stat().st_size > 2_000_000:
                        raise ValueError("来源包超过大小上限")
                    sources = json.loads(path.read_text(encoding="utf-8"))
                creation_id = store.create_run("trade research episode creation", kind="episode_create")
                try:
                    result = episode.create_episode(home, args.start, args.end, symbols=args.symbols,
                        initial_cash=args.initial_cash, history_source=args.source, sources=sources,
                        opportunity={"event": args.event, "hypothesis": args.hypothesis,
                                     "discovery_scope": "user_supplied_research_lead"})
                    result["creation_run_id"] = creation_id
                    store.finish_run(creation_id, clean(result), status="completed")
                except BaseException as exc:
                    store.finish_run(creation_id, {"error": type(exc).__name__, "start": args.start,
                        "end": args.end, "symbols": args.symbols, "source": args.source},
                        status="cancelled" if isinstance(exc, KeyboardInterrupt) else "failed")
                    raise
            elif args.action == "status":
                result = episode.observe_episode(home, args.id)
            elif args.action == "export":
                result = export_episode(home, args.id)
            elif args.action == "assess":
                result = assess_episode(episode.episode_trajectory(home, args.id))
            else:
                result = run_episode(store, args.id, steps=args.steps,
                                     continue_after_partial=args.continue_after_partial, stream=args.stream)
            output(result)
            return int(isinstance(result, dict) and result.get("status") in ("partial", "failed"))
        if args.command == "paper":
            from . import paper
            if args.action == "create":
                creation_id = store.create_run("paper account creation", kind="paper_create")
                try:
                    result = paper.create_session(home, args.start, args.end, args.initial_cash, history_source=args.source)
                    result["creation_run_id"] = creation_id
                    store.finish_run(creation_id, clean(result), status="completed")
                except BaseException as exc:
                    store.finish_run(creation_id, {"error": type(exc).__name__, "start": args.start,
                        "end": args.end, "history_source": args.source},
                        status="cancelled" if isinstance(exc, KeyboardInterrupt) else "failed")
                    raise
            elif args.action == "list":
                result = paper.list_sessions(home)
            elif args.action == "status":
                result = paper.status_session(home, args.id)
            elif args.action == "step":
                result = paper.step_session(home, args.id, args.paper_action, args.summary)
            elif args.action == "export":
                result = paper.get_trajectory(home, args.id, limit=args.limit)
                from .memory import _atomic_write
                folder = home / "paper" / "exports"
                folder.mkdir(parents=True, exist_ok=True)
                path = folder / f"{args.id}.json"
                _atomic_write(path, json.dumps(clean(result), ensure_ascii=False, indent=2, allow_nan=False) + "\n")
                result = {"path": str(path), "session_id": args.id, "exported_steps": len(result["items"])}
            else:
                from .paper_runner import run_session
                result = run_session(store, args.id, steps=args.steps)
            output(result)
            return int(isinstance(result, dict) and result.get("status") in ("partial", "failed"))
        if args.command in ("allocation", "plan", "review"):
            return _direct_plan(args, store, home)
        if args.command in ("ask", "chat"):
            from .planning import parse_portfolio
            portfolio = parse_portfolio(args.portfolio) if args.portfolio is not None else None
            allowed = [str(Path(p).expanduser().resolve(strict=True)) for p in args.file]
            if args.command == "chat" and not args.plain and sys.stdin.isatty() and sys.stdout.isatty():
                from .tui import ResearchApp
                ResearchApp(home, allowed, show_thinking=not args.no_thinking, portfolio=portfolio).run()
                return 0
            show_thinking = not args.no_thinking
            def progress(kind, value):
                if kind == "context":
                    output(f"[上下文] 模型 {value['model']}；已批准记忆 {value['memory_characters']} 字符"
                           f"（截断：{value['memory_truncated']}）；前轮摘录 {value['previous_characters']} 字符"
                           f"（截断：{value['previous_truncated']}）；商业方法 {value.get('business_framework_characters', 0)} 字符；"
                           f"待确认记忆 {value.get('pending_memory_count', 0)} 条；授权文件 {value['authorized_files']} 个；工具 {len(value['tools'])} 个。"
                           f"摘要 {value.get('summary_characters', 0)} 字符（{value.get('summary_method', 'none')}），压缩 {value.get('summary_compacted_turns', 0)} 轮。")
                    for warning in value.get("memory_warnings", []):
                        output("[记忆维护] " + warning)
                elif kind == "request":
                    purpose = "压缩会话摘要" if value.get("purpose") == "memory_compression" else "等待模型"
                    output(f"[请求 {value['round']}] 消息 {value['characters']} 字符（非 token 数）；工具结果 {value['tool_results']} 条；{purpose}…")
                elif kind == "reasoning" and show_thinking:
                    output("[模型推理 · 接口返回内容，非核验结论]\n" + value)
                elif kind == "tool":
                    output("[调用工具] " + value)
            if args.command == "ask":
                result = run_research(args.question, store, allowed_files=allowed, on_progress=progress, portfolio=portfolio)
                write_report(home, result)
                return 0 if result["status"] == "completed" else 1
            active = None
            print("┌─ qagent 研究会话 ───────────────────────────────────────┐")
            print("│ 输入问题，或输入 /help 查看会话命令。                    │")
            print("└──────────────────────────────────────────────────────────┘")
            config = model_config()
            output(f"模型：{config['model']} | 配置来源：{config['source']}")
            print("/context 查看上轮初始上下文；/thinking off 隐藏推理。推理在每次模型请求完成后显示。")
            while True:
                try:
                    label = active["id"][:8] if active else "new"
                    question = input(f"qagent [{label}]> ").strip()
                except EOFError:
                    break
                if question in ("/exit", "/quit"):
                    break
                if not question:
                    continue
                if question in ("/help", "/?"):
                    _chat_help()
                    continue
                if question == "/new":
                    active = None
                    portfolio = None
                    print("已切换到新会话。")
                    continue
                if question == "/portfolio":
                    output(portfolio or "尚未提供持仓。示例：/portfolio {\"cash\":10000,\"positions\":[]}")
                    continue
                if question.startswith("/portfolio "):
                    value = question.split(None, 1)[1].strip()
                    try:
                        portfolio = None if value == "clear" else parse_portfolio(value)
                        print("已清除本次持仓。" if portfolio is None else "已设置本次本地持仓；新会话会清除。")
                    except ValueError as exc:
                        output("持仓未更改：" + str(exc))
                    continue
                if question == "/sessions":
                    _chat_sessions(store)
                    continue
                if question == "/context":
                    output((active.get("result") or {}).get("context", "这条旧记录未保存上下文。") if active else "尚无请求；首轮发送后可查看。")
                    continue
                if question == "/state":
                    output((active.get("result") or {}).get("working_memory", "这条旧记录没有会话状态；继续提问后会建立。")
                           if active else "新会话尚无摘要或状态；发送问题后会建立。")
                    continue
                if question == "/memory":
                    output(store.memory_list("pending"))
                    continue
                if question.startswith(("/approve ", "/reject ")):
                    command, prefix = question.split(None, 1)
                    matches = [item for item in store.memory_list("pending") if item["id"].startswith(prefix.strip())]
                    if len(matches) != 1:
                        raise ValueError("待确认记忆 ID 不存在或不唯一")
                    output((store.memory_approve if command == "/approve" else store.memory_reject)(matches[0]["id"]))
                    continue
                if question in ("/thinking on", "/thinking off"):
                    show_thinking = question.endswith(" on")
                    print("推理显示已" + ("开启。" if show_thinking else "关闭。"))
                    continue
                if question.startswith("/open "):
                    active = _chat_open(store, question.split(None, 1)[1].strip())
                    portfolio = None
                    continue
                if question.startswith("/resume "):
                    active = _chat_open(store, question.split(None, 1)[1].strip())
                    portfolio = None
                    print(f"已切换到会话 {active['id'][:8]}；下一条问题恢复会话摘要与状态，持仓需重新提供。")
                    continue
                if question.startswith("/"):
                    print("未知命令，输入 /help 查看可用命令。")
                    continue
                previous = None
                if active and isinstance(active.get("result"), dict):
                    previous = {"question": active["question"], "answer": active["result"].get("report", "")}
                result = run_research(question, store, allowed_files=allowed, previous=previous, on_progress=progress,
                                      portfolio=portfolio, parent_run_id=active["id"] if active else None)
                active = store.get_run(result["run_id"])
                write_report(home, result)
        elif args.command == "memory":
            action = args.action
            if action in ("list", "pending"):
                result = store.memory_list(status="pending" if action == "pending" else "approved")
            elif action == "add":
                result = store.memory_add(clean(args.text), category=args.category)
            elif action == "edit":
                result = store.memory_edit(args.id, clean(args.text))
            elif action == "state":
                result = (store.get_run(args.id).get("result") or {}).get("working_memory",
                    "这条旧记录没有会话状态；恢复会话并继续提问后会建立。")
            elif action == "export":
                from .memory import export_memory
                result = export_memory(store, args.id)
            else:
                result = getattr(store, f"memory_{action}")(args.id)
            output(result)
        elif args.command == "runs":
            output(store.list_runs() if args.action == "list" else store.get_run(args.id))
        elif args.command == "backtest":
            from .backtest import run_backtest
            params = {k: v for k, v in vars(args).items() if k != "command"}
            run_id = store.create_run("momentum_rotation", kind="backtest")
            try:
                result = run_backtest(**params, store=store, run_id=run_id)
                store.finish_run(run_id, clean(result), status="completed")
                write_report(home, {"run_id": run_id, "status": "completed", "report": backtest_report(result)})
            except BaseException as exc:
                store.finish_run(run_id, {"error": type(exc).__name__}, status="cancelled" if isinstance(exc, KeyboardInterrupt) else "failed")
                raise
        return 0
    except KeyboardInterrupt:
        print("已取消。", file=sys.stderr)
        return 130
    except Exception as exc:
        detail = str(exc) if isinstance(exc, (ValueError, FileNotFoundError)) else type(exc).__name__
        print("错误: " + clean(detail), file=sys.stderr)
        return 1
    finally:
        if store is not None:
            store.close()
