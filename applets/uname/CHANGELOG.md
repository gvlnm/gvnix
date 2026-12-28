# `uname` changelog

## 0.1.3 — Windows

- On Windows, `-o` is `Windows`, and `-v` has the number of the last update, as in `ver`:
  `Build 26200.9457`.
- On macOS, `-o` is `Darwin`. Both were `unknown`.
- Nothing changes on Linux.

## 0.1.2 — Windows (api-0.159)

- `uname` is declared for macOS and Windows too, where it already worked.
- Nothing changes on Linux.

## 0.1.1 — a field a query names is computed without its flag (spec card §4.3)

- Projection pushdown, the §4.3 the spec card gained on 2026-11-14 (applets/USAGE.md §1):
  `describe()` adds every name in `req.fields` that this schema has to the present mask
  (spec card §4.1, last row; a name it does not have stays the core's to report), and
  `run()` fills every field the mask announces — it reads the mask back from
  `io.out().schema()`, so the row can never disagree with what `describe()` published. All
  eight values come from the one `uname(2)` call, so computing another costs nothing.
  `--select`, `--sql` (a `SELECT` or a `WHERE`), an `--out_…` condition and an
  `--emit 'fmt:{nodename}…'` template now all name any field without its flag; before, each
  was refused with `field 'nodename' is not computed by uname with these arguments`.
- The text is unchanged: `text::UnameText` is built from the arguments and prints only the
  fields the flags select, in GNU's order, so `uname --sql "WHERE machine = 'x86_64'"`
  prints exactly what plain `uname` prints. A projection writes its own schema, which the
  core renders — that is the only case where the printed columns follow the query.
- `describe()` now declares `Supports { projection_pushdown: true, filter_pushdown: None }`
  (§4.3: no `WHERE` term can be applied before the one syscall). The lowering stays
  `opaque()` (§4.2).
- Tests: four golden cases (`uname-select-pushdown`, `uname-sql-where-pushdown`,
  `uname-route-pushdown`, `uname-fmt-pushdown`), and unit tests for the mask
  (`plan::tests::a_field_a_query_names_is_computed_too`), the row
  (`run::tests::row_values_fills_every_field_a_query_asked_for`) and the text
  (`text::tests::the_text_never_prints_a_field_only_a_query_asked_for`). The G6 suite is
  16 cases.
- `AppletMeta.version` is `env!("CARGO_PKG_VERSION")`, so Cargo.toml is the one place the
  version lives (as in `ls`, `wc`, `cut`); the version tests read it instead of a literal.

## 0.1.0 — unreleased

- First implementation (M2), from uutils `src/uu/uname` @ `dc1efd89`: `command()` starts
  from its `uu_app()` (the same nine flags, the same ids, the obsolescent `sysname`/
  `release` aliases, `infer_long_args`), and the "which fields, in which order, joined how"
  logic of `UNameOutput`/`display()` is copied into `src/upstream/uname.rs` and adapted to
  byte values. See UPSTREAM.md for every choice. Based on `api-0.11`, then merged `api-0.12`
  to use the core's `RunCtx::uname()` and test hooks (this branch's two contract requests).
- Every in-scope behaviour of spec card §2: `-a`, `-s`, `-n`, `-r`, `-v`, `-m`, `-p`, `-i`,
  `-o`, long forms, GNU's unambiguous abbreviations, the obsolescent `--sysname`/`--release`,
  flag clusters (`-mrs`) and repeats, and GNU's fixed print order (fields, never flags) with
  `-a` omitting an `unknown` `-p`/`-i` while naming one prints it (spec card §7).
- Values come from `uname(2)`; the three fields GNU derives are derived the way the **pinned**
  GNU does: `-p`/`-i` are the machine type (Debian's `80_fedora_sysinfo.patch`, including its
  `i?86` → `i386` rewrite for `-i`) and `-o` is `GNU/Linux` for a glibc build. Upstream's
  `unknown` for `-p`/`-i` is deliberately not followed: GNU's output wins (08 §2).
- Arguments are validated the way glibc + GNU 9.4 `decode_switches` do: long-only
  `--help`/`--version` (GNU has no `-h`/`-V`), options declared in GNU's `long_options`
  order so ambiguity messages list the possibilities in GNU's order, and any operand is
  `extra operand ‘x’` — every usage error exits 1 with GNU's text.
- `-A/--all-labeled` (uutils-only, not GNU 9.4) is not declared at all, so `uname -A` is
  GNU's `invalid option -- 'A'`; the two upstream tests for it are excluded with that reason.
- Schema `coreutils.uname@1` (8 `Str` fields, spec card §4) with the field-activation mask of
  §4.1: default = `kernel_name`, each flag = its own field, `-a` = all. Output is rows; the
  text is one `TextFormatter` that reuses the copied `Output::display()`, so the row path and
  the text path cannot disagree (04 §9.1). Plan lowering `opaque`, no pushdown (§4.2/§4.3).
  `--help`/`--version` describe as text output, because GNU prints its own text there.
- Actions: one action, `uname.read` (class `Read`, no resources — nothing is opened), for
  every argument vector (spec card §5).
- System values come from the core's `ctx.uname()` (api-0.12; this applet's
  `CONTRACT_REQUEST.md` 1, implemented by Claude): no FFI and no test-hook code in the
  applet, and `src/platform/linux.rs` holds only the platform policy — the three fields GNU
  derives. The other four platform files compile with the same signatures and are never
  reached, because `AppletMeta::platforms = PlatformSet::LINUX`.
- Tests: 20 golden text cases and 15 errors cases (all recorded from GNU, pinned against
  kernel changes with the core's `GVNIX_TEST_UNAME` hook), 9 pipeline cases (unread upstream
  edge, early close, bounded memory, pipefail, cancellation, panic isolation), 9 structured
  cases (skipped until M3/M4; the 4 `describe` ones pass today), a 35-row GNU differential
  matrix — **35/35 identical** (`operand: false`, one input, since `uname` reads nothing and
  takes no operand; `-n`/`-a` included now that the reference container has a fixed hostname,
  api-0.12), 46 generated edge cases, and 600 s of fuzzing on both targets. 12 of the 14
  upstream uutils tests are ported with their upstream names; 2 are excluded with reasons.
  Unit coverage 96.1%; the fake-driven tests run the real `run()` through
  `testing::run_env` (api-0.12), and the row is built by one function that both `run()` and
  the tests call.
- G10 is waived by the spec card; the measured timings (×1.1–1.23 of GNU, 3 MiB RSS) are in
  NOTES.md.
