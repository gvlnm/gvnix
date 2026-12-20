# `triage` upstream reuse record (08 §1.1)

Upstream: fresh — gvnix-native (spec card §1.1). There is no `triage` command in GNU coreutils
or uutils: routing is gvnix's own stage (the front end of the `Route` plan node, 02 §6), built
on the core's API (`Input::rows` / `Output::emit_values`), with no code adapted from anywhere.
G5 is n/a (card §9): round-trip and spec tests instead.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `run` | — | fresh | pass-through of rows: `Input::rows` → `Output::emit_values` (side rows via `side_row`, api-0.24); no upstream exists |
| `describe` | — | fresh | the upstream schema passes through (`input[0]` when the edge carries rows, else `gvnix.text@1`); lowering is the core's `Route` node, not the applet's |
| `args` | — | fresh | `--mode` only (`first` in the pilot); `--mode=all|goto`, `--matcher=*` are F8 and refused (card §3) |
| routing itself | — | not implemented here | the core's reserved options (`--out_*`, `--err_*`, `--port`, `--routes`, 04 §8); the applet never parses them |

## Excluded upstream tests

None: there is no upstream to port tests from (card §1.1 "Tests: none"); `tests/uutils.rs`
is empty for that reason.

## Upstream bugs found

None.