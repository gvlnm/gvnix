# `expr` notes

## Known differences from GNU

None.

## Deliberate deviations (approved by Claude)

- The spec card §11 also lists `num-traits`, but the applet never needs it: `u64::try_from(&BigInt)`
  replaces upstream's `Zero`/`ToPrimitive` uses, and `xtask lint-applet` does not allow the crate.
  It was removed from `Cargo.toml`; behaviour is unchanged.
- `xtask lint-applet expr` reports one finding: `fancy-regex` is not in the lint's dependency
  allow-list even though card §11 names it. Left in place for Claude's merge-time allow-list
  change (precedents: `865a82e1`, `db5fed5a`, `fc5000fd`).

## G10 timing (bench waived; recorded per card §10)

Measured 2026-12-06, 500 runs each, wall clock divided by 500:

| expression | GNU coreutils 9.4 (reference image) | gvnix (`gvnix-dev`, debug build) |
|---|---|---|
| `expr 1 + 1` | ~1.4 ms (start-up bound) | ~6.0 ms (debug build) |
| `expr "$(printf '%01000d' 0)" : '\(0*\)'` | ~1.4 ms | ~8.1 ms (debug build) |

Both are start-up bound: the evaluation itself is a handful of operations even for the
1000-digit case. The gvnix numbers come from a **debug** binary, so they are an upper bound;
the point of the record is that neither expression scales with input size in a way a bench
would show.

## Open questions for review

None.

## Known limitation (Claude, G12 round 2, 2026-12-07)

The back-reference fallback in a UTF-8 codeset stands each invalid byte in for a private-use
character U+10FF80..U+10FFFF. A subject or pattern that holds one of those characters as
valid UTF-8 is read as the invalid byte it stands for (`.` does not match it, a capture
prints one byte). These characters are unassigned private use; not worth a new mapping for
0.1.
