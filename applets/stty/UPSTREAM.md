# `stty` upstream reuse record (08 §1.1)

Upstream: fresh

No upstream was vendored: `cargo xtask upstream stty --tests` says "no vendored upstream
(spec card says fresh / gvnix-native)", and the spec card builds `stty` from GNU's
behaviour as measured, not from a code base. GNU coreutils 9.4's `src/stty.c` was read as
the reference for the table order, the checking pass and the message wording; line numbers
in the sources and tests refer to that file.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| (none) | | | fresh applet; no vendored upstream |

## Excluded upstream tests

| Test | Reason |
|---|---|
| (none) | no vendored upstream; `cargo xtask uutils-tests stty` is n/a |

## Upstream bugs found

None.