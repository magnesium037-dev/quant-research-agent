"""Reset the per-case `../qhome` for rust-anything app recording (`--db-reset`).

Fixture-backed app cases keep `QAGENT_HOME=../qhome` (outside the case folder) so the
per-case SQLite file is not byte-compared. Most such cases start from an empty home; the
`review` fixture cases need the archived plan database, which this script copies from
`rust/qa-app-fixtures/review-home/research.db` when the case fixture's first run id is a
review run. Existing cases do not carry `app-fixture.json`, so this is a no-op for them
(apart from clearing an unused `../qhome`).
"""
import json
import pathlib
import shutil


def main():
    cwd = pathlib.Path.cwd()
    home = cwd.parent / "qhome"
    if home.exists() and not home.parent.name.startswith("rust-anything-app-"):
        raise SystemExit(
            f"refusing to reset {home}: not inside a rust-anything run directory"
        )
    shutil.rmtree(home, ignore_errors=True)
    fixture = cwd / "app-fixture.json"
    if not fixture.exists():
        return
    try:
        document = json.loads(fixture.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return
    episode_seed = document.get("episode_seed")
    episode_ids = document.get("episode_ids") or []
    if isinstance(episode_seed, str) and episode_seed and episode_ids:
        source = cwd / episode_seed
        if source.exists():
            # Use the state's own episode_id when present: `episode_ids` fixes the
            # `decide_episode` step uuid sequence, which may differ from the seeded episode id
            # (e.g. `--continue-after-partial` with two decision steps).
            seed_episode_id = episode_ids[0]
            try:
                state = json.loads(source.read_text(encoding="utf-8"))
                if isinstance(state.get("episode_id"), str) and state["episode_id"]:
                    seed_episode_id = state["episode_id"]
            except (OSError, ValueError):
                pass
            target = home / "episodes" / f"{seed_episode_id}.json"
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source, target)
    paper_seed = document.get("paper_seed")
    paper_session_id = document.get("paper_session_id")
    if (
        isinstance(paper_seed, str)
        and paper_seed
        and isinstance(paper_session_id, str)
        and paper_session_id
    ):
        source = cwd / paper_seed
        if source.exists():
            target = home / "paper" / f"{paper_session_id}.json"
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source, target)
    run_ids = (document.get("store") or {}).get("run_ids") or []
    if not run_ids:
        return
    first = str(run_ids[0])
    if first.startswith("run-review"):
        home_name = "review-home"
    elif first.startswith("run-mem"):
        home_name = "memory-home"
    elif first.startswith("mem-"):
        home_name = "memory-home"
    else:
        return
    source = (
        pathlib.Path(__file__).resolve().parents[1]
        / "rust"
        / "qa-app-fixtures"
        / home_name
        / "research.db"
    )
    home.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, home / "research.db")


if __name__ == "__main__":
    main()
