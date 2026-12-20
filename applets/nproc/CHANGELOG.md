# `nproc` changelog

## 0.1.0 — unreleased

- First implementation (M5.8). Prints the number of processing units available to the current
  process, matching GNU coreutils 9.4 exactly: the affinity-limited count by default,
  `_SC_NPROCESSORS_CONF` with `--all`, `OMP_NUM_THREADS` replacing the count when it parses,
  `OMP_THREAD_LIMIT` capping it before `--ignore=N` is subtracted, and a result that never
  falls below 1. A count too large for `u64` saturates to `18446744073709551615`; a
  `--ignore=` value too large is the number error GNU gives (`invalid number: ‘…’: Value too
  large for defined data type`, exit 1), and so is `x`, `-1`, `1K`, `1e3`, `0x10` or a trailing
  space in `--ignore=`.
- `--all`, `--ignore=N` (attached or separate value), `--help` and `--version` are supported;
  unambiguous long abbreviations (`--a`, `--ig=2`) are accepted, options are recognised
  anywhere, `--` ends them, and any operand is `extra operand ‘…’`. There are no short
  options: `-a`, `-h` and `-V` are `invalid option`, exit 1, as in GNU 9.4.
- The counts come from `RunCtx::cpus()` (api-0.107) and the two OpenMP variables from
  `ctx.env`; the applet makes no syscall, reads no `/proc` or `/sys`, and never consults a
  cgroup quota (spec card §6).
- Reuses upstream uutils coreutils `nproc`'s counting (`uumain`'s body and `omp_num_threads`)
  with GNU's number grammar and GNU's cap-before-subtract order; `command()` starts from
  upstream `uu_app()`. See UPSTREAM.md, including the four measured places where upstream
  differs from GNU and gvnix follows GNU.
- Actions: one action, `nproc.read` (class `Read`, no resources — nothing is opened). Schema:
  `gvnix.text@1` with only `line` present (`lineno` absent); plan lowering `opaque`, no
  pushdown (there is one row and one field).
- Tests: 33 golden text cases, 37 errors cases, 17 structured, 12 pipeline and 78 edge cases,
  a 378-case GNU differential matrix over 6 environments, all 7 upstream uutils tests ported
  (0 excluded), and the fuzz targets G9 runs.
