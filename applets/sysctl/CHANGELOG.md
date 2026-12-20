# `sysctl` changelog

## 0.1.1 (job 365): procps getopt_long compatibility (release sweep 12a)

- The six divergences of the sweep, all in option parsing (measured against procps-ng
  4.0.4 in the reference container): `--de` (`--deprecated`) and `--dr` (`--dry-run`,
  claimed) resolve; `--d` and `--v` are ambiguous with the possibilities in procps'
  `long_options` order (`'--deprecated' '--dry-run'`, `'--values' '--version'`); and
  every option-table error (unknown long/short, missing argument, ambiguous) prints its
  message on stderr and the whole usage text on **stdout**, exit 0, no Try line — the
  core's new `AppletImpl::USAGE_ON_STDOUT` (api-0.146) with `USAGE_EXIT = 0` and
  `usage_hint`. `--deprecated` now also lifts the listing's hide of the two deprecated
  keys. The `-N`/`-q` conflict keeps its message, Try line and exit 1 (it is procps'
  own post-loop check, not an option-table error).

## 0.1.0 (merged)

- Initial implementation.
- G12 round 4: `-N` on a named key lists it from the stat without opening the file
  (procps' order; a root-only key like `kernel.cad_pid` no longer fails).
- G12 round 4: `-N` listings (named keys, `-a`, directory operands) are rows — `key`
  set, value not computed — so `--emit`, `--select` and `--sql` see them; `-b` stays
  raw bytes and refuses `--sql`/`--select`/`--emit`/routed output with a usage error.
