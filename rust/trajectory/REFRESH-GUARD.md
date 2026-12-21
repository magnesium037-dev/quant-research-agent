# Refresh guard (N2)

`rust-anything refresh` regenerates `src/pyconv.rs`, `src/lib.rs` and
`python/trajectory/__init__.py` from the stock bridge templates and silently drops the
port-specific enhancements stored in `generated-overrides/`:

- `src/pyconv.rs`: exact int/float subclass markers, `$decimal`, `$fraction`, `$date`,
  `$datetime`, `$range`, `$npint`, `$npfloat`, `$frozenset`, and depth guards;
- `src/lib.rs`: the `RecursionError` mapping for the depth guards;
- `python/trajectory/__init__.py`: Python-signature wrappers (exact argument-binding
  errors and docstrings).

After any `refresh`, run `python refresh-guard.py` (fails with `DRIFT`) or
`python refresh-guard.py --restore` to put the protected files back, then rebuild and
run `diff`/`gate` again.
