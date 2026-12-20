# `hostid` changelog

## 0.1.0 — unreleased

- First implementation (M5.8, batch 5). Prints the host's numeric identifier as eight lower-
  case hexadecimal digits plus a newline, exactly as GNU coreutils 9.4 does: `%08x` of
  glibc's `gethostid` (`/etc/hostid`, else the host name's IPv4 address with its 16-bit halves
  swapped, else 0), exit 0.
- The identifier comes from `RunCtx::host_id()` (api-0.122), which the core computes; the
  applet makes no syscall, reads no file and resolves no name (spec card §6, 04 §7). Elsewhere
  than Linux the core returns `Unsupported` and the applet reports it (exit 1). Test hook
  `GVNIX_TEST_HOSTID=HEX` (1-8 hex digits) pins the value; a malformed value is the core's own
  error (`hostid: GVNIX_TEST_HOSTID: want 1-8 hex digits`, exit 1), so a mistyped test never
  reads the real system.
- `--help` and `--version` are the only options (spec card §2/§3): `--help`/`--version` print
  and exit 0 inside the option loop as glibc does; there are no short options (`-h`, `-V`,
  `-a` are `invalid option`); any operand is `extra operand ‘…’`, exit 1, naming the first
  one. Unambiguous long abbreviations (`--h`, `--ve`) are accepted, `--` ends options.
- Reuses upstream uutils coreutils `hostid`'s `uumain` tail (mask to 32 bits, `{result:0>8x}`);
  the mask is gone only because the core's value is already a `u32`, and upstream's own
  `gethostid()` is not copied (04 §7 keeps the file read and the name resolution out). See
  UPSTREAM.md.
- Actions: one action, `hostid.read` (class `Read`, no resources — nothing is opened).
  Schema: `gvnix.text@1` with only `line` present (`lineno` absent); plan lowering `opaque`, no
  pushdown (there is one row and one field).
- Tests: 6 golden text cases, 22 errors cases, 11 structured, 11 pipeline and 52 edge cases, a
  22-case GNU differential matrix, and all 3 upstream uutils tests ported (0 excluded), plus
  the fuzz targets G9 runs.