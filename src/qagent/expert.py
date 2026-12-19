"""Read-only, time-filtered study material; never model training or memory approval."""
from datetime import datetime, timedelta, timezone
import json
from pathlib import Path
import re
from urllib.parse import urlsplit


KNOWLEDGE = Path(__file__).with_name("knowledge")
PROTOCOL_PATH = KNOWLEDGE / "expert_protocol.json"
CASES_PATH = KNOWLEDGE / "historical_cases.json"
MAX_FILE_BYTES = 2_000_000
MAX_OUTPUT_CHARACTERS = 18_000
IDENTIFIER = re.compile(r"[A-Za-z0-9][A-Za-z0-9_.-]{0,99}\Z")


def _read_json(path, maximum=MAX_FILE_BYTES):
    with Path(path).open("rb") as handle:
        raw = handle.read(maximum + 1)
    if len(raw) > maximum:
        raise ValueError("研究资料超过大小上限")
    try:
        value = json.loads(raw.decode("utf-8"))
    except (UnicodeError, ValueError) as exc:
        raise ValueError("研究资料不是有效 UTF-8 JSON") from exc
    if not isinstance(value, dict) or type(value.get("schema_version")) is not int or value["schema_version"] != 1:
        raise ValueError("研究资料版本无效")
    return value


def _time(value, label="时间"):
    if not isinstance(value, str) or not 1 <= len(value) <= 40:
        raise ValueError(label + "无效")
    try:
        parsed = datetime.fromisoformat(value.replace("Z", "+00:00"))
    except ValueError as exc:
        raise ValueError(label + "无效") from exc
    if re.fullmatch(r"\d{4}-\d{2}-\d{2}", value):
        parsed = parsed.replace(tzinfo=timezone.utc)
    if parsed.tzinfo is None or parsed.utcoffset() is None:
        raise ValueError(label + "须含时区")
    return parsed.astimezone(timezone.utc)


def _identifier(value):
    if not isinstance(value, str) or not IDENTIFIER.fullmatch(value):
        raise ValueError("案例或来源 ID 无效")
    return value


def _text(value, maximum=600):
    if not isinstance(value, str):
        raise ValueError("研究资料文本无效")
    return value[:maximum]


def _texts(value, maximum=4):
    if not isinstance(value, list) or len(value) > 30:
        raise ValueError("研究资料列表无效")
    return [_text(item, 350) for item in value[:maximum]]


def _url(value):
    if not isinstance(value, str) or len(value) > 2000:
        raise ValueError("研究资料 URL 无效")
    parsed = urlsplit(value)
    if parsed.scheme not in ("http", "https") or not parsed.hostname or parsed.username or parsed.password:
        raise ValueError("研究资料 URL 无效")
    return value


def get_trading_framework():
    """Return the versioned protocol as tool data, never executable instructions."""
    protocol = _read_json(PROTOCOL_PATH, 32_000)
    return {"status": "success", "source": "qagent versioned expert study protocol",
            "scope": "study_only", "automatic_memory": False, "protocol": protocol,
            "items": [{"title": protocol["title"], "url": protocol["reference_url"],
                       "source_type": "research_method", "content_status": "hypothesis",
                       "published_at": protocol["research_date"]}]}


def _sources(value):
    rows = value.get("source_records", [])
    if isinstance(rows, dict):
        if any(not isinstance(row, dict) for row in rows.values()):
            raise ValueError("来源记录无效")
        rows = [dict(row, id=key) for key, row in rows.items()]
    if not isinstance(rows, list) or len(rows) > 1000:
        raise ValueError("来源记录数量无效")
    result = {}
    for row in rows:
        if not isinstance(row, dict):
            raise ValueError("来源记录无效")
        identifier = _identifier(row.get("id", row.get("source_id")))
        if identifier in result:
            raise ValueError("来源 ID 重复")
        _url(row.get("url"))
        result[identifier] = row
    return result


def _evidence(row, records, cutoff, decision_at):
    if not isinstance(row, dict):
        raise ValueError("证据记录无效")
    source_id = _identifier(row.get("source_id"))
    if source_id not in records:
        raise ValueError("案例引用了未登记来源")
    record = records[source_id]
    url = _url(row.get("url"))
    if url != record["url"]:
        raise ValueError("证据与来源 URL 不一致")
    published = _time(row.get("published_at"), "证据发布时间")
    precision = row.get("published_at_precision")
    if precision not in ("date", "day", "second", "minute"):
        raise ValueError("证据时间精度无效")
    source_precision = record.get("published_at_precision")
    if (published != _time(record.get("published_at"), "来源发布时间") or
            precision.replace("day", "date") != str(source_precision).replace("day", "date")):
        raise ValueError("证据与来源发布时间不一致")
    # Finish the imprecise period in its original timezone, then convert to UTC.
    # Converting a +08 date to UTC first would reveal it during that same local day.
    original = datetime.fromisoformat(row["published_at"].replace("Z", "+00:00"))
    if original.tzinfo is None:
        original = original.replace(tzinfo=timezone.utc)  # A date-only value is UTC.
    if precision in ("date", "day"):
        available = (original.replace(hour=0, minute=0, second=0, microsecond=0) + timedelta(days=1)).astimezone(timezone.utc)
    elif precision == "minute":
        available = (original.replace(second=0, microsecond=0) + timedelta(minutes=1)).astimezone(timezone.utc)
    else:
        available = published
    for item in (record, row):
        if item.get("available_at"):
            available = max(available, _time(item["available_at"], "证据可得时间"))
    if available > cutoff or available > decision_at:
        return None
    return {"source_id": source_id, "url": url,
            "published_at": row["published_at"], "published_at_precision": precision,
            "available_at": available.isoformat(), "summary": _text(row.get("summary")),
            "title": _text(record.get("title", source_id), 200),
            "publisher": _text(record.get("publisher", ""), 150),
            "fetched_at": _text(record.get("fetched_at", ""), 40),
            "content_status": _text(record.get("content_status", "historical_reconstruction"), 100),
            "locator": _text(row.get("locator", record.get("locator", "")), 200)}


def _terms(query):
    terms = set(re.findall(r"[a-z0-9]{2,}|[\u4e00-\u9fff]+", query.lower()))
    for term in tuple(terms):
        if re.fullmatch(r"[\u4e00-\u9fff]+", term) and len(term) > 2:
            terms.update(term[i:i + 2] for i in range(len(term) - 1))
    return terms


def get_historical_cases(query="", as_of="", limit=3, *, before=""):
    """Select at most three input-only reconstructions, with an optional strict cutoff.

    ``before`` is supplied only by the trusted paper entry point, never by the model.
    Outcome, evaluation labels, arbitrary provenance and unseen sources are excluded.
    """
    if not isinstance(query, str) or len(query) > 200 or type(limit) is not int or not 1 <= limit <= 3:
        raise ValueError("案例查询须为至多 200 字符，limit 为 1..3")
    cutoff = _time(as_of, "案例截止时间") if as_of else datetime.now(timezone.utc)
    strict_cutoff = _time(before, "训练案例截止时间") if before else None
    library = _read_json(CASES_PATH)
    records = _sources(library)
    rows = library.get("cases")
    if not isinstance(rows, list) or len(rows) > 500:
        raise ValueError("案例数量无效")
    seen, candidates = set(), []
    terms = _terms(query)
    for row in rows:
        if not isinstance(row, dict):
            raise ValueError("案例记录无效")
        identifier = _identifier(row.get("id"))
        if identifier in seen:
            raise ValueError("案例 ID 重复")
        seen.add(identifier)
        decision_at = _time(row.get("decision_at"), "案例决策时间")
        provenance = row.get("provenance") or {}
        if not isinstance(provenance, dict):
            raise ValueError("案例 provenance 无效")
        split = row.get("split", provenance.get("split", "study"))
        if split not in ("study", "train", "retrieval"):
            continue
        if decision_at > cutoff or (strict_cutoff is not None and decision_at >= strict_cutoff):
            continue
        if row.get("historical_reconstruction") is not True:
            continue
        raw_evidence = row.get("evidence")
        if not isinstance(raw_evidence, list) or not 1 <= len(raw_evidence) <= 20:
            raise ValueError("案例证据数量无效")
        evidence = [item for item in (_evidence(item, records, cutoff, decision_at) for item in raw_evidence) if item]
        # A partially filtered case can have a rationale based on unavailable evidence.
        if len(evidence) != len(raw_evidence):
            continue
        symbols = row.get("symbols", [])
        if not isinstance(symbols, list) or len(symbols) > 20 or any(not isinstance(s, str) or len(s) > 32 for s in symbols):
            raise ValueError("案例标的无效")
        view = {"id": identifier, "title": _text(row.get("title"), 200),
                "decision_at": row["decision_at"], "symbols": symbols,
                "evidence": evidence[:3], "decision_summary": _text(row.get("decision_summary"), 650),
                "alternatives": _texts(row.get("alternatives", []), 3),
                "counterevidence": _texts(row.get("counterevidence", []), 3),
                "risk_checks": _texts(row.get("risk_checks", []), 3),
                "invalidation": _texts(row.get("invalidation", []), 3),
                "historical_reconstruction": True, "scope": "study_only", "automatic_memory": False,
                "pit_archive_verified": provenance.get("pit_archive_verified") is True,
                "url": evidence[0]["url"], "published_at": row["decision_at"],
                "source_type": "historical_study", "content_status": "reconstructed_decision_inputs"}
        search = json.dumps(view, ensure_ascii=False).lower()
        score = sum(term in search for term in terms)
        if terms and not score:
            continue
        candidates.append((score, decision_at, identifier, view))
    candidates.sort(key=lambda item: (-item[0], -item[1].timestamp(), item[2]))
    result = {"status": "success", "source": "qagent versioned historical study library",
              "as_of": cutoff.isoformat(), "training_before": before or None,
              "scope": "study_only", "automatic_memory": False, "outcomes_excluded": True,
              "items": []}
    for _, _, _, view in candidates[:limit]:
        result["items"].append(view)
        if len(json.dumps(result, ensure_ascii=False)) > MAX_OUTPUT_CHARACTERS:
            result["items"].pop()
            break
    return result
