# `triage` changelog


## 0.2.0 — 2026-12-08

- Renamed from `route` (owner 2026-12-08): `route` is the routing-table command of
  net-tools, the BSDs, macOS and Windows, and gvnix may want a compatible one later. The
  action is `triage.read`, the golden cases `triage-*`; behaviour is unchanged.

## 0.1.0 — unreleased

- Initial implementation: a pass-through routing stage. `run` emits every input row
  unchanged (`emit_values`; a byte stream arrives as `gvnix.text@1` rows and leaves as
  them); `describe` passes the upstream schema through. The routing itself is the core's
  reserved options (`--out_<P>=`, `--err_<P>=`, `--port`, `--routes`, 04 §8) — never
  parsed by the applet. `--mode=first` is the pilot's only mode; `--mode=all|goto` and
  `--matcher=radix|aho|regexset|hash` are F8, visible in `--help`, refused by `parse`.