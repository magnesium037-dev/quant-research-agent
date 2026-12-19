# Load pandas before rust-anything pins datetime.datetime: pandas' C extension recurses
# without bound when `datetime.datetime` is already a patched subclass at import time.
try:
    import pandas  # noqa: F401
except Exception:
    pass
