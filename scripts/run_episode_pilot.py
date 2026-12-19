"""Opt-in real-market, real-model episode pilot with resumable immutable runs.

Without --online this executes only synthetic tests, opens no credential file,
and makes no network request.
No gateway setup, model selection fallback, or automatic liquidation is performed.
"""

import argparse
from contextlib import contextmanager
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time


PROJECT = Path(__file__).resolve().parents[1]
MODEL = "inkstone:qwen3.8-27b"
BASE_URL = "http://127.0.0.1:18789/v1"
QUESTION = (
    "研究510300在当前历史时点的政策与行情证据。实际调查官方材料并计算行情，"
    "比较入场、持有、增减仓、退出或等待中与账户适用的选择，自主决定。"
    "记录具体事实、机制、反证、风险预算和失效条件；有前次判断就说明变化和取舍。"
    "不要预知未来或为了做成样本而强行交易。只推进当前一天，成交由程序计算。"
)
REVIEW_QUESTION = (
    "回放区间已结束。先读取程序结果和此前完整决策，逐项复核机会假设、买卖与持仓管理，"
    "核对费用和执行偏差，并解释四项预登记反事实。区分证据、判断、运气和市场共同波动，"
    "提交完整复盘。尚有持仓就如实说明未完成退出，不自行批准样本质量。"
)


@contextmanager
def process_config(api_key, model=MODEL):
    values = {"LLM_API_KEY": api_key, "LLM_BASE_URL": BASE_URL, "LLM_MODEL": model}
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


def write_new(path, payload):
    """Do not overwrite a previous failure or run artifact."""
    with path.open("x", encoding="utf-8") as handle:
        handle.write(json.dumps(payload, ensure_ascii=False, indent=2, allow_nan=False))


def new_home():
    parent = Path.home() / ".qagent" / "validation"
    parent.mkdir(parents=True, exist_ok=True)
    for number in range(1, 1000):
        home = parent / f"trade-episode-20261023-pilot{number:02d}"
        if not home.exists():
            return home
    raise ValueError("No unused validation directory")


def archive_sources(home, cache):
    source_file = PROJECT / "src" / "qagent" / "knowledge" / "episode_pilot_sources.json"
    target = home / "research_sources" / "episode_pilot"
    target.mkdir(parents=True, exist_ok=True)
    source_copy = target / "sources.json"
    # A resume uses the original evidence package even if repo research changed.
    payload = json.loads((source_copy if source_copy.exists() else source_file).read_text(encoding="utf-8"))
    rows = payload["sources"]
    if len(rows) != 8 or sum(len(row["facts"]) for row in rows) != 38:
        raise ValueError("Pilot source count differs from reviewed eight-source, 38-fact package")
    checks = []
    for row in rows:
        destination = target / (row["id"] + ".md")
        source = destination if destination.exists() else cache / destination.name
        data = source.read_bytes()
        if hashlib.sha256(data).hexdigest() != row["extract_sha256"]:
            raise ValueError("Source extract hash mismatch")
        if not destination.exists():
            shutil.copyfile(source, destination)
        checks.append({"source_id": row["id"], "extract_sha256": row["extract_sha256"],
                       "url": row["url"], "available_at": row["available_at"], "verified": True})
    if not source_copy.exists():
        shutil.copyfile(source_file, source_copy)
    return payload, checks


def export_attempt(home, identity, store, runs, source_checks, attempt_id, model=MODEL):
    from qagent.episode import episode_trajectory
    from qagent.trajectory import assess_episode, render_episode

    trajectory = episode_trajectory(home, identity)
    assessment = assess_episode(trajectory)
    folder = home / "episode_validation"
    prefix = folder / f"{identity}-{attempt_id}"
    write_new(prefix.with_suffix(".json"), trajectory)
    with prefix.with_suffix(".md").open("x", encoding="utf-8") as output:
        output.write(render_episode(trajectory))
    summary = {"episode_id": identity, "home": str(home), "model": model,
        "created_at": datetime.now(timezone.utc).isoformat(), "real_model_api": True,
        "market_data": "Tencent Finance hfq OHLCV", "calendar": "existing AKShare exchange calendar",
        "source_extracts": source_checks, "point_in_time_archive_verified": False,
        "runs_this_attempt": runs, "assessment": assessment,
        "steps_completed": trajectory["result"]["steps_completed"],
        "lifecycle_open": trajectory["result"]["lifecycle_open"],
        "program_result": trajectory["program_result"],
        "artifacts": {"trajectory_json": str(prefix.with_suffix(".json")),
                      "trajectory_markdown": str(prefix.with_suffix(".md"))},
        "limitations": ["Post-hoc selected window; no capability or profitability inference.",
                         "Historical model training contamination is unknown.",
                         "A decision day is not an independent full-lifecycle episode.",
                         "Evidence availability is conservative timestamp filtering, not historical archive proof."]}
    write_new(folder / f"{identity}-{attempt_id}-validation.json", summary)
    return summary


def online(args):
    import httpx
    from qagent.agent import client_from_env, run_research
    from qagent.episode_runtime import PROMPT_VERSION
    from qagent.episode import create_episode, observe_episode
    from qagent.store import Store

    model = args.model
    home = (args.home or new_home()).resolve()
    if home.exists() and args.episode_id is None:
        raise ValueError("Use a new home or --episode-id to resume; prior runs are preserved")
    home.mkdir(parents=True, exist_ok=True)
    folder = home / "episode_validation"
    folder.mkdir(exist_ok=True)
    attempt_id = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")
    print(json.dumps({"event": "initializing", "home": str(home), "model": model}, ensure_ascii=False), flush=True)
    package, source_checks = archive_sources(home, args.source_cache)
    identity = args.episode_id
    if identity is None:
        created = create_episode(home, "2024-09-26", "2024-10-22", symbols=["510300"],
            history_source="tencent", sources=package,
            opportunity={"trigger": "9月24日官方金融政策组合公布，检查其与9月25日已见价格和成交量的联系。",
                         "hypothesis": "金融条件改善可能支持宽基风险偏好；需求、资金落地和价格过快重估可能反驳。",
                         "research_question": "当时官方政策与行情是否支持承担510300风险，何种新证据要求调整或退出？"})
        identity = created["episode_id"]
        write_new(folder / "episode_identity.json", {"episode_id": identity, "home": str(home),
                  "as_of": created["as_of"], "snapshot_id": created["snapshot_id"]})
    print(json.dumps({"event": "episode_ready", "episode_id": identity,
                      "state": observe_episode(home, identity)}, ensure_ascii=False), flush=True)
    # Credential content is never returned, written, or included in exceptions.
    api_key = json.loads(args.gateway_state.read_text(encoding="utf-8"))["apiKey"]
    if not isinstance(api_key, str) or not api_key:
        raise ValueError("Process credential missing")
    runs = []
    store = Store(home)
    client = None
    try:
        with process_config(api_key, model):
            # The 27B local gateway may spend more than the normal 45 seconds
            # on a research decision. Keep this pilot-specific, with no retry.
            client = client_from_env().with_options(timeout=httpx.Timeout(180.0, connect=10.0), max_retries=0)
            actual_models, model_errors = [], []
            # Also separate a preceding diagnostic/resume request from this run.
            last_started = [time.monotonic()]
            original_create = client.chat.completions.create
            def audited_create(**kwargs):
                if args.thinking_budget is not None:
                    kwargs["extra_body"] = dict(kwargs.get("extra_body") or {},
                                                enable_thinking=True, thinking_budget=args.thinking_budget)
                if last_started[0] is not None:
                    delay = args.min_request_interval - (time.monotonic() - last_started[0])
                    if delay > 0:
                        print(json.dumps({"event": "model_throttle", "seconds": round(delay, 2)}), flush=True)
                        time.sleep(delay)
                last_started[0] = time.monotonic()
                try:
                    result = original_create(**kwargs)
                except Exception as exc:
                    model_errors.append(safe_model_error(exc))
                    raise
                if kwargs.get("stream"):
                    return audited_stream(result, actual_models, model_errors)
                actual_models.append(getattr(result, "model", None))
                return result
            client.chat.completions.create = audited_create
            for _ in range(args.max_days + 1):
                before = observe_episode(home, identity)
                review = before["status"] == "completed"
                if not review and sum(not row["review"] for row in runs) >= args.max_days:
                    break
                def progress(kind, value):
                    if kind == "request":
                        print(json.dumps({"event": "model_request", "as_of": before["as_of"],
                            "round": value.get("round"), "review": review}), flush=True)
                    elif kind == "tool_end" and value.get("failed"):
                        print(json.dumps({"event": "tool_failed", "as_of": before["as_of"],
                            "tool": value.get("name")}), flush=True)
                started = time.monotonic()
                actual_models.clear()
                model_errors.clear()
                # Actual SDK type establishes trusted model-run provenance.
                result = run_research(REVIEW_QUESTION if review else QUESTION, store, client=client, model=model,
                    episode_session_id=identity, on_progress=progress, stream=True)
                saved = store.get_run(result["run_id"])
                events = [row["payload"] for row in saved["events"] if row["kind"] == "tool"]
                errors = [{"tool": row["name"], "error": row["result"]["error"]}
                          for row in events if isinstance(row["result"], dict) and "error" in row["result"]]
                after = observe_episode(home, identity)
                last = after.get("last_decision") or {}
                entry = {"run_id": result["run_id"], "review": review, "as_of": before["as_of"],
                         "status": result["status"], "steps_before": before["steps_completed"],
                         "steps_after": after["steps_completed"], "action": last.get("decision", {}).get("action"),
                         "summary": last.get("decision", {}).get("reasoning_summary", "")[:100],
                         "configured_model": model, "response_models": list(actual_models),
                         "model_errors": list(model_errors), "prompt_version": PROMPT_VERSION,
                         "step_prompt_version": last.get("generation", {}).get("prompt_version"),
                         "transport": "sdk_stream",
                         "inference_parameters": {"max_tokens": 8192, "enable_thinking": True if args.thinking_budget is not None else "provider_default",
                                                  "thinking_budget": args.thinking_budget},
                         "usage": result["usage"], "tools": [row["name"] for row in events],
                         "errors": errors, "seconds": round(time.monotonic() - started, 2)}
                write_new(folder / f"{result['run_id']}-run.json", result)
                write_new(folder / f"{result['run_id']}-tools.json", {"run_id": result["run_id"], "events": events})
                with (folder / f"{result['run_id']}-report.md").open("x", encoding="utf-8") as output:
                    output.write(result["report"])
                runs.append(entry)
                print(json.dumps(entry, ensure_ascii=False), flush=True)
                if result["status"] != "completed" or errors:
                    break
                if review:
                    break
                if after["steps_completed"] != before["steps_completed"] + 1:
                    break
        summary = export_attempt(home, identity, store, runs, source_checks, attempt_id, model)
    finally:
        if client is not None:
            client.close()
        store.close()
    for path in home.rglob("*"):
        if path.is_file() and api_key.encode("utf-8") in path.read_bytes():
            raise ValueError("Credential persistence check failed")
    print(json.dumps({"event": "exported", "episode_id": identity,
        "steps_completed": summary["steps_completed"], "lifecycle_open": summary["lifecycle_open"],
        "assessment": summary["assessment"], "artifacts": summary["artifacts"]}, ensure_ascii=False), flush=True)
    return 0 if runs and all(run["status"] == "completed" and not run["errors"] for run in runs) else 1


def safe_model_error(exc):
    """Record diagnosis without returning any provider body or credential text."""
    body = getattr(exc, "body", {})
    error = body.get("error", body) if isinstance(body, dict) else {}
    message = str(error.get("message", "")).lower() if isinstance(error, dict) else ""
    headers = getattr(getattr(exc, "response", None), "headers", {})
    retry_after = headers.get("retry-after") if headers else None
    retry_after = retry_after if retry_after is not None and str(retry_after).replace(".", "", 1).isdigit() else None
    allowed_codes = {"rate_limit_exceeded", "insufficient_quota", "tokens", "requests", "rate_limit_error", "upstream_error"}
    mentions = [word for word in ("timeout", "context", "token", "tool", "rate", "quota", "upstream", "rpm", "tpm", "daily", "per minute", "per day")
                if word in message]
    mentions += [label for text, label in (("超时", "timeout_zh"), ("中断", "interrupted_zh"), ("额度", "quota_zh")) if text in message]
    return {"exception": type(exc).__name__, "http_status": getattr(exc, "status_code", None),
            "error_code": error.get("code") if isinstance(error, dict) and error.get("code") in allowed_codes else None,
            "error_type": error.get("type") if isinstance(error, dict) and error.get("type") in allowed_codes else None,
            "retry_after_seconds": retry_after,
            "mentions": mentions}


def audited_stream(stream, actual_models, model_errors):
    """Observe only model IDs, and close normal, failed, or cancelled streams."""
    seen_models = set()
    try:
        for chunk in stream:
            actual = getattr(chunk, "model", None)
            if actual is not None and actual not in seen_models:
                actual_models.append(actual)
                seen_models.add(actual)
            yield chunk
    except Exception as exc:
        model_errors.append(safe_model_error(exc))
        raise
    finally:
        stream.close()


def probe_online(args):
    """Two real requests with one harmless tool; never touches an account."""
    import httpx
    from qagent.agent import client_from_env

    api_key = json.loads(args.gateway_state.read_text(encoding="utf-8"))["apiKey"]
    tool = {"type": "function", "function": {"name": "pilot_probe", "description": "Return probe token",
        "parameters": {"type": "object", "properties": {"token": {"type": "string", "enum": ["ok"]}},
                       "required": ["token"], "additionalProperties": False}}}
    diagnostic = {"event": "two_round_probe", "configured_model": args.model, "responses": [],
                  "inference_parameters": {"max_tokens": 2048, "enable_thinking": True if args.thinking_budget is not None else "provider_default",
                                           "thinking_budget": args.thinking_budget}}
    extra = {"extra_body": {"enable_thinking": True, "thinking_budget": args.thinking_budget}} if args.thinking_budget is not None else {}
    client = None
    started = time.monotonic()
    try:
        with process_config(api_key, args.model):
            client = client_from_env().with_options(timeout=httpx.Timeout(180.0, connect=10.0), max_retries=0)
            if args.model not in {item.id for item in client.models.list().data}:
                raise ValueError("Explicit model is not in the current authenticated gateway directory")
            diagnostic["authenticated_directory_match"] = True
            messages = [{"role": "user", "content": "Call pilot_probe with token ok. Do not explain."}]
            first_started = time.monotonic()
            first = client.chat.completions.create(model=args.model, messages=messages, tools=[tool], max_tokens=2048, **extra)
            diagnostic["responses"].append({"model": first.model, "phase": "tool"})
            message = first.choices[0].message
            calls = message.tool_calls or []
            if len(calls) != 1 or calls[0].function.name != "pilot_probe" or json.loads(calls[0].function.arguments) != {"token": "ok"}:
                raise ValueError("Probe did not call expected harmless tool")
            assistant = {"role": "assistant", "content": message.content or "", "tool_calls": [
                {"id": calls[0].id, "type": "function", "function": {"name": calls[0].function.name,
                    "arguments": calls[0].function.arguments}}]}
            if getattr(message, "reasoning_content", None) is not None:
                assistant["reasoning_content"] = message.reasoning_content
            messages += [assistant, {"role": "tool", "tool_call_id": calls[0].id, "content": "{\"token\":\"ok\"}"},
                         {"role": "user", "content": "The tool succeeded. Reply only ok; no more tools."}]
            delay = args.min_request_interval - (time.monotonic() - first_started)
            if delay > 0:
                print(json.dumps({"event": "probe_throttle", "seconds": round(delay, 2)}), flush=True)
                time.sleep(delay)
            second = client.chat.completions.create(model=args.model, messages=messages, tools=[tool], max_tokens=2048, **extra)
            diagnostic["responses"].append({"model": second.model, "phase": "reply"})
            if not second.choices[0].message.content or second.choices[0].message.tool_calls:
                raise ValueError("Probe did not finish after tool return")
            diagnostic["status"] = "passed"
    except Exception as exc:
        diagnostic.update(status="failed", error=safe_model_error(exc))
    finally:
        if client is not None:
            client.close()
    diagnostic["seconds"] = round(time.monotonic() - started, 2)
    if args.home:
        folder = args.home / "episode_validation"
        folder.mkdir(parents=True, exist_ok=True)
        write_new(folder / ("probe-" + datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ") + ".json"), diagnostic)
    print(json.dumps(diagnostic, ensure_ascii=False), flush=True)
    return 0 if diagnostic["status"] == "passed" else 1


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--online", action="store_true")
    parser.add_argument("--probe-tools", action="store_true", help="Only a harmless two-request model diagnostic")
    parser.add_argument("--model", default=MODEL, help="Explicit fixed model ID; never auto-selects a fallback")
    parser.add_argument("--thinking-budget", type=int,
                        help="Explicit Qwen3.8 thinking-token budget; leaves thinking enabled")
    parser.add_argument("--home", type=Path)
    parser.add_argument("--episode-id")
    parser.add_argument("--max-days", type=int, default=30)
    parser.add_argument("--min-request-interval", type=float, default=30.0,
                        help="Seconds between real model request starts; no automatic retries")
    parser.add_argument("--gateway-state", type=Path,
        default=Path(os.environ.get("QAGENT_GATEWAY_STATE",
                                   str(Path.home() / ".qagent" / "gateway-state.json"))))
    parser.add_argument("--source-cache", type=Path,
        default=Path.home() / ".qagent" / "research_sources" / "episode_pilot")
    args = parser.parse_args(argv)
    if not args.online:
        return subprocess.run([sys.executable, "-m", "unittest", "discover", "-s", "tests", "-p",
                               "test_episode_integration.py", "-v"], cwd=PROJECT, check=False).returncode
    if not 1 <= args.max_days <= 120:
        parser.error("--max-days must be 1..120")
    if not 0 <= args.min_request_interval <= 30:
        parser.error("--min-request-interval must be 0..30 seconds")
    if args.model == "auto" or args.model.startswith("demo:"):
        parser.error("Pin a real model ID")
    if args.thinking_budget is not None and (not 1 <= args.thinking_budget <= 32768 or not args.model.startswith("bailian:qwen3.8")):
        parser.error("--thinking-budget requires a verified Bailian Qwen3.8 ID and 1..32768")
    try:
        if args.probe_tools:
            return probe_online(args)
        return online(args)
    except Exception as exc:
        # Provider exception text may contain request bodies or credentials.
        print(json.dumps({"event": "pilot_failed", "error_type": type(exc).__name__}), flush=True)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
