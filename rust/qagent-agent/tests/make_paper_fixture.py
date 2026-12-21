"""Regenerate the shared paper state fixtures for the agent differential.

Uses the original Python `qagent.paper` with the synthetic base calendar/histories from
`tests/test_paper.py` (no network, no real prices), renames the session id to a fixed
32-hex id, and writes `tests/fixtures/paper-home/paper/<id>.json` plus a completed copy
(two steps already advanced). The same state file is copied into each side's temp home by
`tests/differential.py` and `agent-driver`.
"""

import json
import tempfile
from pathlib import Path

import pandas as pd

from qagent import paper

HERE = Path(__file__).resolve().parent
FIXTURE = HERE / "fixtures" / "paper-home"
SID = "00000000000000000000000000000001"


def main():
    import shutil

    shutil.rmtree(FIXTURE, ignore_errors=True)
    (FIXTURE / "paper").mkdir(parents=True, exist_ok=True)
    calendar = pd.bdate_range("2023-08-01", "2024-03-01")
    frames = {}
    for number, symbol in enumerate(paper.SYMBOLS):
        values = [10 + i * (.02 if number < 2 else -.01) for i in range(len(calendar))]
        frame = pd.DataFrame({"Open": values, "High": [x + 1 for x in values],
                              "Low": [x - 1 for x in values], "Close": values,
                              "Volume": 1000.0}, index=calendar)
        frame.attrs.update(adjust="hfq", source="synthetic fixture")
        frames[symbol] = frame
    with tempfile.TemporaryDirectory() as tmp:
        home = Path(tmp)
        created = paper.create_session(home, "2024-01-01", "2024-01-02",
                                       histories=frames, calendar=calendar)
        old = home / "paper" / f"{created['session_id']}.json"
        state = json.loads(old.read_text(encoding="utf-8"))
        state["session_id"] = SID
        target = FIXTURE / "paper" / f"{SID}.json"
        target.write_text(json.dumps(state, ensure_ascii=False, separators=(",", ":"), allow_nan=False),
                          encoding="utf-8")
        # Completed session: advance both evaluation dates (execute/hold), then snapshot.
        old.unlink()
        paper._save(home / "paper" / f"{SID}.json", state)
        paper.step_session(home, SID, "hold", "等待首次信号")
        paper.step_session(home, SID, "execute", "按固定策略执行")
        completed = json.loads((home / "paper" / f"{SID}.json").read_text(encoding="utf-8"))
    completed_home = FIXTURE / ".." / "paper-home-completed"
    completed_home.mkdir(parents=True, exist_ok=True)
    (completed_home / "paper").mkdir(exist_ok=True)
    (completed_home / "paper" / f"{SID}.json").write_text(
        json.dumps(completed, ensure_ascii=False, separators=(",", ":"), allow_nan=False),
        encoding="utf-8")
    print("wrote", FIXTURE, "and", completed_home, "session", SID)


if __name__ == "__main__":
    main()
