# `true` changelog

## 0.1.0 — unreleased

- Initial implementation (spec card `docs/applets/true.md`, milestone M5.8).
- `VERBATIM_ARGS` applet (04 §8, as `echo`): every argument is data, so `true --bogus`,
  `true -x` and `true a b` print nothing and exit 0, and gvnix options work only after the
  `--gvnix` marker.
- `--help`/`--version` are recognised only as the sole argument (GNU's `argc == 2` test, no
  abbreviation, no `-h`/`-V`); `--help` is GNU 9.4's text byte for byte, `--version` is
  gvnix's banner (NOTES.md, "Deliberate deviations").
- One action, `true.run` (Read, no resources); `gvnix.text@1` with `line` present; `opaque`
  lowering.
- Upstream: `uumain`'s decision adapted in `src/upstream/uumain.rs` (UPSTREAM.md); all 7
  tests of `tests/by-util/test_true.rs` ported to `tests/uutils.rs` (2 adapted, 0 excluded).
- Golden cases: the 6 required ids of spec card §8 plus 8 more (pitfalls, `VERBATIM_ARGS`);
  `cargo xtask gnu-diff true` 16/16 identical.
