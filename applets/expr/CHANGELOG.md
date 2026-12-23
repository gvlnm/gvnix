# `expr` changelog

## 0.1.1 — regression tests for the uutils CVEs

- Golden cases `cve-2026-35378-and-in-parens` and `cve-2026-35378-or-in-parens`
  (docs/etc/cve1.md): `expr \( 0 \& 1 / 0 \)` prints 0 (exit 1) and
  `expr \( 1 \| 1 / 0 \)` prints 1 (exit 0) — inside parentheses the unused side
  of `&`/`|` is not evaluated, so `1 / 0` never runs, as in GNU 9.4 (uutils evaluated
  it and died on the division). Expectations are GNU's; no code change was needed
  (the row passed on 0.1.0).

## 0.1.0 — unreleased

- Initial implementation.
