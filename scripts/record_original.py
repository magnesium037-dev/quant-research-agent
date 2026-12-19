"""CLI launcher used by rust-anything app recording.

Uses the repository's locked Python environment without installing the package
or relying on an absolute PYTHONPATH in recorded cases.
"""
import sys
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / ".venv" / "Lib" / "site-packages"))
sys.path.insert(0, str(ROOT / "src"))

from qagent.cli import main


if __name__ == "__main__":
    raise SystemExit(main())
