#!/usr/bin/env python3
"""Guard the hand-extended generated files of rust/trajectory.

`rust-anything refresh` regenerates src/pyconv.rs, src/lib.rs and
python/trajectory/__init__.py from the unmodified bridge templates, silently dropping
the exact-type codec, the RecursionError mapping and the Python-signature wrappers.
Run this after any refresh: without --restore it fails when a file drifted; with
--restore it copies the protected versions back and verifies them.
"""
import hashlib, os, shutil, sys
CRATE = os.path.dirname(os.path.abspath(__file__))
OVERRIDES = os.path.join(CRATE, "generated-overrides")
FILES = ["src/pyconv.rs", "src/lib.rs", "python/trajectory/__init__.py"]
def digest(path):
    return hashlib.sha256(open(path, "rb").read()).hexdigest()
def main():
    restore = "--restore" in sys.argv[1:]
    ok = True
    for rel in FILES:
        saved = os.path.join(OVERRIDES, rel.replace("/", "__") + ".txt")
        live = os.path.join(CRATE, rel)
        if not os.path.exists(saved):
            print("MISSING override", rel); ok = False; continue
        if restore and digest(live) != digest(saved):
            shutil.copyfile(saved, live)
            print("restored", rel)
        if digest(live) != digest(saved):
            print("DRIFT", rel, digest(live)[:12], "!=", digest(saved)[:12]); ok = False
        else:
            print("ok", rel, digest(live)[:12])
    sys.exit(0 if ok else 1)
if __name__ == "__main__":
    main()
