# Input corpus (06 §6)

Committed (small): `empty`, `one-line`, `no-trailing-nl`, `crlf`, `utf8-multibyte`,
`invalid-utf8`, `nul-bytes`, `csv-sample`, `jsonl-sample`.

Generated on demand by `cargo xtask corpus` into `target/ubox-corpus/` (deterministic, not
committed): `random-1mib`, `numbers-1e6`, `long-line-64mib`, `1g-lines`, and `tree/` (symlinks, a
FIFO, an unreadable entry, names with spaces, newlines, a leading `-`, and invalid UTF-8).
Golden cases refer to any item as `{corpus:<name>}`.
