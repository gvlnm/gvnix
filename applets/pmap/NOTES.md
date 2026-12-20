# `pmap` notes

## Known differences from GNU

- **The structured data rows of `-d`, `-X` and `-XX` carry the default fields only.**
  A row's fields are `pid, address, kbytes, rss, dirty, mode, mapping` — the schema's
  (`gvnix.pmap@1`). The per-mapping smaps numbers `-X`/`-XX` print (Pss, Swap, Locked,
  the page sizes, …) are not in the schema, so they reach the text output as the
  reference's own rows and never as fields you can `--select`. `-x` is the exception:
  `rss` and `dirty` do join the rows (card §4.1). The text output is unaffected: the
  `-X`/`-XX` columns are byte-for-byte procps's — and that is pinned, not derived: the
  goldens `pmap-live-x`/`-xx`/`-qx`/`-qxx`/`-extended`/`-device` compare against
  `/usr/bin/pmap` (procps-ng 4.0.4) captured over a stopped `sleep 600` whose `/proc`
  files live in `tests/fixtures/pmap/proc-live/31337` (review round 2, job 316 item 1).
- **In the C locale the header keeps valid UTF-8 where procps prints `?`.** A command
  line argument's bytes go through `utf8_chunks`: valid characters stay, every byte of an
  invalid sequence becomes its own `?` (procps's `escape_str` in a UTF-8 locale; review
  round 2, job 316 item 2 — `bad\xffarg` prints `bad?arg`, a truncated `\xe2\x82`
  prints `??`, goldens `pmap-header-invalid-utf8` and `pmap-header-truncated-utf8`).
  procps consults the locale: for the argument `a\xe2\x82b\xffc😀d`, `LC_ALL=C`
  `/usr/bin/pmap` prints `a??b?c????d` (a `?` per non-ASCII byte) while gvnix has no
  locale and prints procps's UTF-8-locale form `a??b?c😀d` under any `LC_ALL`
  (measured 2026-12-09: `LC_ALL=C gvnix pmap -q <pid>`). The UTF-8-locale behaviour is
  the one pinned.
- **`-A -1` as two tokens does not read the `-1` as the value.** glibc's getopt lets a
  missing-argument option swallow the next token, `-` included; our option table treats
  `-1` as an option and fails. The single-token forms work: `-A-1` and `-A=-1`
  (negation, `ULONG_MAX`), matching `strtoul`'s wrapping. Measured against the
  reference with `cargo xtask gnu-run`.
- **Whole-file reads: a very large `/proc/<pid>/maps`/`smaps` fails or costs memory.**
  The core's only `/proc` reader is `RunCtx::proc_read`, which reads a file whole and
  caps it at 16 MiB (api-0.131); there is no streaming reader. Measured (job 293
  review, item 10):
  - a process with 30,000 mappings has a 23.8 MB `smaps` — past the cap, so
    `-x`/`-X` fail where procps (which streams line by line) succeeds;
  - a process with 20,000 mappings peaks at 58 MB RSS for the whole file in memory,
    against procps's 3.8 MB — `bounded_memory: true` holds for every normal process
    (maps are usually tens of kB) but not for these.
  The fix is a streaming `/proc` reader in the core (a `ReadHandle` over a sysfs/proc
  file); until then these two cases are recorded here.

## Deliberate deviations (approved by Claude)

- **The four rc-file options stay refused** (card §3: `-c`, `-C`, `-n`, `-N` are out of
  scope; they would read or write `~/.pmaprc`). gvnix refuses them with
  `config files are not supported`, exit 1 — but only after the reference's own earlier
  checks have run (job 293 item 9, pmap.c 1107-1141): `-n`/`-N` together with `-p`/`-q`
  say `options -p, -q are mutually exclusive with -n, -N`, `-n`/`-N` with a PID say
  `too many arguments`, and a missing value says `argument missing`, all before the
  refusal. The refusals are golden `pmap-rc-refused`; the earlier checks are gnu-diff
  rows.
- **The bench row is `pmap -x 1`.** Card §10 asks for `pmap -x` against a 2000-mapping
  fixture process, but the bench harness (06 §G10, `xtask/src/bench.rs`) runs both sides
  on the live system with the same argv and mounts no fixture `/proc` — there is no way
  to hand a fixture process to a bench container, and no other applet does either. pid 1
  is the one pid the bench container always has, both sides read the same bytes, and the
  ratio is what the row measures. Approved by Claude in review round 1 (2026-12-09);
  the card's 2000-mapping line needs an xtask change to express.
- **The structured `mapping` value carries no display padding.** The row's value is
  `[ anon ]`/`[ stack ]`, while procps's text line pads bracketed mappings with two
  leading spaces; the text formatter puts the padding back, so the text output is
  unchanged (job 293 nit).

## Open questions for review

None.