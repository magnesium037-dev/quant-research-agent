"""Opt-in real-model validation using explicitly synthetic ETF histories.

No network request or credential read occurs without --online. Credentials are
read only in this process; runtime artifacts belong in QAGENT_HOME or a temporary
directory. This validates integration, never trading performance.
"""
import argparse
from contextlib import closing, contextmanager
from datetime import datetime, timezone
import json
import os
from pathlib import Path
import tempfile
import time


MODEL = "inkstone:qwen3.8-27b"
QUESTION = (
    "这是合成行情的接口验收。请依序调用 paper_observe、get_trading_framework、"
    "get_historical_cases（可用空query，limit为一），读取结果后选择一次 paper_step。"
    "若程序方案为rebalance，选execute，否则选hold。case_ids只能用本轮实际检索结果；"
    "没有结果就用空列表。决策摘要与最终回答只写简短公开理由、反证、失效条件；"
    "不列任何数字、日期或收益，也不要索取或保存私有思维链。推进后结束。"
)


def synthetic_histories():
    """A business-day fixture, not an exchange calendar or real market prices."""
    import pandas as pd
    from qagent.paper import SYMBOLS

    calendar = pd.bdate_range("2023-08-01", "2024-10-01")
    histories = {}
    for number, symbol in enumerate(SYMBOLS):
        prices = [10 + i * (.02 if number < 2 else -.005) for i in range(len(calendar))]
        frame = pd.DataFrame({"Open": prices, "High": [x + .1 for x in prices],
                              "Low": [x - .1 for x in prices], "Close": prices,
                              "Volume": 1000.0}, index=calendar)
        frame.attrs.update(adjust="hfq", source="synthetic integration fixture")
        histories[symbol] = frame
    return calendar, histories


@contextmanager
def process_config(api_key, base_url, model):
    values = {"LLM_API_KEY": api_key, "LLM_BASE_URL": base_url, "LLM_MODEL": model}
    previous = {name: os.environ.get(name) for name in values}
    os.environ.update(values)
    try:
        yield
    finally:
        for name, value in previous.items():
            if value is None:
                os.environ.pop(name, None)
            else:
                os.environ[name] = value


def check(condition, label):
    if not condition:
        raise ValueError("Validation failed: " + label)


def validate_online(home, model, api_key, base_url, steps=2):
    from qagent.agent import client_from_env, probe_tools, run_research
    from qagent.paper import create_session, get_trajectory, status_session
    from qagent.store import Store

    home = Path(home).resolve()
    home.mkdir(parents=True, exist_ok=True)
    calendar, histories = synthetic_histories()
    evaluation = calendar[calendar >= "2024-01-08"][:steps]
    created = create_session(home, evaluation[0].date().isoformat(), evaluation[-1].date().isoformat(),
                             histories=histories, calendar=calendar)
    session_id = created["session_id"]
    runs, reports = [], []
    with process_config(api_key, base_url, model):
        client = client_from_env()
        try:
            probe_tools(client, model)
            with closing(Store(home)) as store:
                for _ in range(steps):
                    before = status_session(home, session_id)
                    result = run_research(QUESTION, store, client=client, model=model, paper_session_id=session_id)
                    reports.append(result["report"])
                    saved = store.get_run(result["run_id"])
                    events = [event["payload"] for event in saved["events"] if event["kind"] == "tool"]
                    names = [event["name"] for event in events]
                    case_events = [event for event in events if event["name"] == "get_historical_cases"]
                    case_count = sum(len(event["result"].get("items", [])) for event in case_events)
                    after = status_session(home, session_id)
                    generation = (after.get("last_step") or {}).get("generation", {})
                    checks = {
                        "completed_report": result["status"] == "completed",
                        "one_step_only": after["completed_steps"] == before["completed_steps"] + 1,
                        "next_session_execution": (after["last_step"] or {}).get("execution_date") == before["observation"]["next_session_date"],
                        "observed_method_cases_and_step": all(name in names for name in ("paper_observe", "get_trading_framework", "get_historical_cases", "paper_step")),
                        "nonempty_case_retrieval": case_count > 0,
                        "inputs_read_before_decision": "paper_step" in names and all(name in names and names.index(name) < names.index("paper_step") for name in ("paper_observe", "get_trading_framework", "get_historical_cases")),
                        "program_report_rendered": "程序记录的模拟结果" in result["report"],
                        "persisted_report_matches": saved["result"]["report"] == result["report"],
                        "memory_exports_exist": all((home / "memory" / (result["run_id"] + suffix)).is_file() for suffix in (".json", ".md")),
                        "nonnegative_cash": after["account"]["cash"] >= 0,
                        "nonnegative_positions": all(quantity >= 0 for quantity in after["account"]["positions"].values()),
                        "no_approved_memory": not store.memory_list(),
                        "trusted_generation_metadata": generation.get("run_id") == result["run_id"] and generation.get("model") == model and bool(generation.get("protocol_id")) and bool(generation.get("prompt_version")),
                    }
                    runs.append({"run_id": result["run_id"], "status": result["status"], "tools": names,
                                 "case_items_seen": case_count,
                                 "as_of_before": before["observation"]["as_of"],
                                 "as_of_after": after["observation"]["as_of"],
                                 "action": (after["last_step"] or {}).get("action"),
                                 "outcome": (after["last_step"] or {}).get("outcome"),
                                 "fill_count": len((after["last_step"] or {}).get("fills", [])),
                                 "model_requests": len(result.get("token_usage", [])),
                                 "reported_total_tokens": sum(item.get("total_tokens", 0) for item in result.get("token_usage", [])),
                                 "checks": checks})
                    if not all(checks.values()):
                        break
        finally:
            client.close()

    state = status_session(home, session_id)
    trajectory = get_trajectory(home, session_id, limit=2000)
    export_dir = home / "paper_validation"
    export_dir.mkdir(exist_ok=True)
    export_path = export_dir / (session_id + "-trajectory.json")
    export_path.write_text(json.dumps(trajectory, ensure_ascii=False, indent=2), encoding="utf-8")
    report_path = export_dir / (session_id + "-reports.md")
    report_path.write_text("# 真实模型接口验收：合成行情\n\n行情和日历为合成 fixture；这些结果只证明工程链路。\n\n" + "\n\n---\n\n".join(reports), encoding="utf-8")
    check(json.loads(export_path.read_text(encoding="utf-8")) == trajectory, "trajectory export round-trip")
    secret_absent = all(api_key.encode("utf-8") not in path.read_bytes() for path in home.rglob("*") if path.is_file())
    check(secret_absent, "credential must not be persisted")
    success = len(runs) == steps and all(all(run["checks"].values()) for run in runs)
    summary = {"status": "passed" if success else "failed", "validated_at": datetime.now(timezone.utc).isoformat(),
               "model": model, "real_model_api": True, "market_data": "synthetic integration fixture",
               "calendar": "synthetic business days; not an exchange calendar", "session_id": session_id,
               "snapshot_id": state["snapshot_id"], "requested_steps": steps, "completed_steps": state["completed_steps"],
               "tool_calling_probe": "passed", "runs": runs, "trajectory_export_round_trip": True,
               "credential_absent_from_runtime_files": secret_absent, "performance_claim": False,
               "real_market_150_step_replay": False,
               "artifacts": {"reports": str(report_path), "trajectory": str(export_path),
                             "validation": str(export_dir / (session_id + "-validation.json"))}}
    (export_dir / (session_id + "-validation.json")).write_text(json.dumps(summary, ensure_ascii=False, indent=2), encoding="utf-8")
    return summary


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--online", action="store_true", help="Explicitly authorize real model API requests")
    parser.add_argument("--gateway-state", type=Path, help="Read only the apiKey field in this process")
    parser.add_argument("--base-url", default="http://127.0.0.1:18789/v1")
    parser.add_argument("--model", default=MODEL)
    parser.add_argument("--home", type=Path, help="Runtime directory; otherwise QAGENT_HOME or a temporary directory")
    parser.add_argument("--steps", type=int, choices=(1, 2), default=2)
    args = parser.parse_args(argv)
    if not args.online:
        print(json.dumps({"status": "skipped", "reason": "Pass --online to make real API requests", "network_requests": 0}))
        return 0
    started = time.monotonic()
    try:
        check(args.model != "auto" and not args.model.startswith("demo:"), "pin a real model ID")
        api_key = os.environ.get("LLM_API_KEY")
        if args.gateway_state is not None:
            api_key = json.loads(args.gateway_state.read_text(encoding="utf-8"))["apiKey"]
        check(isinstance(api_key, str) and bool(api_key), "process credential is missing")
        runtime_home = args.home or (Path(os.environ["QAGENT_HOME"]) if os.environ.get("QAGENT_HOME") else None)
        if runtime_home is None:
            with tempfile.TemporaryDirectory(prefix="qagent-expert-paper-") as folder:
                summary = validate_online(Path(folder), args.model, api_key, args.base_url, args.steps)
        else:
            summary = validate_online(runtime_home, args.model, api_key, args.base_url, args.steps)
        summary["elapsed_seconds"] = round(time.monotonic() - started, 2)
        print(json.dumps(summary, ensure_ascii=False, indent=2))
        return 0 if summary["status"] == "passed" else 1
    except Exception as exc:
        # Provider exceptions can contain credentials or response bodies.
        print(json.dumps({"status": "failed", "error_type": type(exc).__name__,
                          "status_code": getattr(exc, "status_code", None),
                          "elapsed_seconds": round(time.monotonic() - started, 2)}, ensure_ascii=False))
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
