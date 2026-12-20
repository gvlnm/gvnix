# `to` upstream reuse record (08 §1.1)

Upstream: fresh

gvnix-native: there is no GNU or uutils `to` (spec card §1.1). The rows are the stage input
(`StageIo`'s `open_operands`, `.schema()`, `.rows()`, `take_current()`), the formats are the
core's (`gvnix_applet_api::formats`: `encoder`, `compress_writer`, `FinishWrite::finish()`),
and the file is `ctx.fs()`. Nothing is encoded by hand, and no `serde_json`/`csv` crate is
used (spec card §11: no extra dependencies).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `run` | — | fresh | gvnix-native sink: rows in, the core's encoder's bytes out |
| `args` | — | fresh | the card's flags; `--help`/`--version` printed from the applet |
| `plan` / `schema` | — | fresh | the text schema with an all-absent mask, an opaque lowering |
| `actions` | — | fresh | one `to.write` (class Write) on `FILE`, `--force` as its attribute |
| `temp_for`, `Temp`, `Out` | — | fresh | a temporary file in the target's directory, renamed at the end (spec card §7.2) |
| encoders, compressors | `gvnix-formats` via `gvnix_applet_api::formats` | core API, not copied | the contract is the core's encoder (04 §8) |

## Excluded upstream tests

| Test | Reason |
|---|---|

## Upstream bugs found

None.