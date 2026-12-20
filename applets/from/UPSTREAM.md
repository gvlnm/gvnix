# `from` upstream reuse record (08 §1.1)

Upstream: fresh

gvnix-native: there is no GNU or uutils `from`. The applet is a byte copy (the operand loop
of `cat`'s fast path, reached through `StageIo::open_operands`); the formats are the core's
(`gvnix-formats`, `gvnix-runner::decode`).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `run` | — | fresh | gvnix-native |
| `args` | — | fresh | gvnix-native |

## Excluded upstream tests

| Test | Reason |
|---|---|

## Upstream bugs found

None.
