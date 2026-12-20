# `shred` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/shred` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/shred` — `shred.rs`, 910 lines, of which 34 in
its own `mod tests`; and `vendor/uutils-coreutils/tests/by-util/test_shred.rs`, 30 test
functions — 27 at the top level, 3 in its `mod diagnostics`).

Behaviour reference: GNU coreutils 9.4 — the pinned container (`cargo xtask gnu-run shred
-- …`, `cargo xtask gnu-diff shred`, `cargo xtask golden shred --record-from-gnu …`) and the
unpacked `coreutils-9.4` sources cited below (`src/shred.c`, `lib/randint.c`, `lib/randread.c`,
`lib/human.c`, `lib/quotearg.c`, `lib/argmatch.c`, `lib/xstrtol.c`, `lib/xdectoint.c`,
`lib/stat-size.h`). Every message, exit status and pass name in the port was read off the
container, not off the C or off upstream.

Commands used: `cargo xtask upstream shred --tests`, `cargo xtask uutils-tests shred`
(25 ported, 5 excluded below), `cargo xtask gnu-diff shred`, `cargo xtask golden shred
--record-from-gnu …`, and a large number of `cargo xtask gnu-run shred -- …` measurements
(each claim of the form "measured" below is one of those) plus `strace -f -e trace=read,
write,lseek,openat` on the reference for the small-file double pass and the random-source
consumption.

## Why the pass engine is GNU's, not upstream's

`shred`'s observable behaviour *is* its pass schedule: which pattern each pass writes, in
which order, how many bytes of the random source each pass consumes, and what `-v` prints.
Upstream builds that out of `create_standard_pass_sequence` / `create_test_compatible_sequence`
(`src/uu/shred/src/shred.rs:513-620`), which shuffle a fixed 22-entry `PATTERNS` table
(`:62-92`) with `rand::StdRng`, and `BytesWriter::fill_from_rng` (`:185-246`), which reads the
random source afresh per pass. GNU builds the same schedule out of `genpattern` over its own
`patterns[]` table (`src/shred.c:676-699`) plus a Bresenham scatter, choosing patterns with
gnulib's `randint_choose` (`lib/randint.c`), and shares **one** buffered `randread` source
across all passes and all operands (`lib/randread.c`). The two are measurably different, and
the card (§1.1) says GNU wins:

* **Different sequences.** Measured with `cargo xtask gnu-run shred -- -v -n 20 -s 4096
  --random-source=Us f` (a 102 400-byte source of `0x55`): GNU prints `random aaaaaa b6db6d
  249249 999999 000000 111111 444444 ffffff 888888 random 333333 666666 555555 db6db6 924924
  bbbbbb 492492 6db6db random`; upstream's `StdRng` shim prints `random ffffff 924924 888888
  db6db6 777777 492492 …` (the sequence its `test_shred_twenty_passes_with_known_random_source`
  pins). Different schedules, so GNU wins and the algorithm is ported afresh in
  `crate::passes::genpattern`.
* **Different source consumption.** GNU's `randint`/`randread` share one source, so a large
  source is drained by `-n >= 6` and the run then reports `‘rsff’: end of file` (measured with
  `strace`: 4100 reads for `-n 6..8` on a 3-byte target, exit 1). Upstream's `BytesWriter`
  reads afresh per pass and never hits the end on small pass counts. Ported afresh in
  `crate::passes::RandRead`.
* **Different name obfuscation.** GNU's `wipename`/`incname` (`src/shred.c:987-1103`) is a
  big-endian base-64 counter over GNU's `nameset`, with `RENAME_NOREPLACE` renames and a
  parent-directory `fsync`. Upstream's `FilenameIter` (`:108-146`) obfuscates differently. GNU
  wins; ported afresh in `crate::passes::incname` and `crate::run::wipename`.
* **Different block arithmetic.** GNU's `do_wipefd`/`dopass` (`src/shred.c:815-956`,
  `:394-620`) size passes from `ST_BLKSIZE` round-up, `i_size` and the `--exact` meaning;
  upstream's `split_on_blocks`/`OPTIMAL_IO_BLOCK_SIZE` (`:751-770`) are its own. GNU wins;
  ported afresh in `crate::run`.

So `src/run.rs` and `src/passes.rs` follow `src/shred.c` and the gnulib libraries step by
step, and keep upstream's *names* for the one part that is upstream's (`RemoveMethod`).
Everything that is pure and identical is copied verbatim into `src/upstream/shred.rs`.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `RemoveMethod` | `shred.rs:100-105` | **verbatim** (`upstream::shred::RemoveMethod`) | The one enum both implementations share: GNU's `enum remove_method` (`src/shred.c:112-118`) and upstream's `RemoveMethod` are the same four cases. `Debug`/`Default`/`Eq` are added for the args struct (`AppletImpl::Args` must be `Clone`); the default is GNU's `remove_none` (`src/shred.c:1166`). |
| `uu_app()` / the option list | `shred.rs:321-415` | **adapted** (`args::command`) | GNU's optstring `"fn:s:uvxz"` and `long_opts[]` (`src/shred.c:147-160`) drive `command()`. Upstream declares `WIPESYNC` (`-u`) and `REMOVE` (`--remove`) as **two separate arguments**; GNU has **one** option (`-u` is `--remove` with no value, `--remove=HOW` carries the method), so the port has one `REMOVE` arg with `num_args(0..=1).require_equals(true)`. Upstream has **no handling of a `-` operand**; GNU shreds stdout for `-` (`src/shred.c:1264`), which the port does through `Output::target_meta()`/`is_terminal()` (`run.rs`). `--help`/`--version` are plain flags with GNU 9.4's texts (`help_text()` is byte-for-byte the reference's; `version_text()` is gvnix's own — see NOTES.md "Deliberate deviations"). `-n`/`-s`/`--remove`/`--random-source` are `ArgAction::Append` with `value_parser!(OsString)` and no clap default, because GNU validates them inside its loop (below), not in clap. |
| the option loop | `uumain` (`shred.rs:247-319`) | **not used; fresh `args::scan`** (`args.rs`) | Upstream reads `ArgMatches`, which keeps values but not the order options arrived in and cannot say *which* argument a value was refused on. `src/shred.c:1166-1240` reads and validates inside the loop (`xdectoumax` for `-n`, `xnumtoumax` for `-s`, the `STREQ` guard for `--random-source`, `XARGMATCH` for `--remove`) and exits there. `scan` replays that loop over `ParseCtx::args` (04 §2) with glibc's `getopt` semantics (`OPTIONS_IN_ORDER`), which is also what makes `shred -n abc --help` print the `-n` error. |
| `-n` value parsing | upstream `-n` handling | **not used; fresh `size::parse_count`** | GNU's `xdectoumax (optarg, 0, MIN(ULONG_MAX, SIZE_MAX/sizeof(int)), "", "invalid number of passes", 0)` (`src/shred.c:1180-1182`) is decimal-only, no suffix, and answers `invalid number of passes: ‘…’` (with `Value too large for defined data type` on overflow). Upstream uses clap's integer parser. Measured: `-n 08`/`-n 007` accepted, `-n 4k`/`-n 0x2`/`-n -1` refused, `-n 4611686018427387903` parses then fails at runtime with `memory exhausted` (the `vec![0i32; num]` allocation in `genpattern`). |
| `-s` value parsing | `get_size` (`shred.rs:417-467`) | **not used; fresh `size::parse_size`** | GNU's `xnumtoumax (optarg, 0, 0, OFF_T_MAX, "cbBkKMGTPEZYRQ0", "invalid file size", 0)` (`src/shred.c:1226-1228`) with gnulib's `__xstrtol` suffix table (`lib/xstrtol.c:130-243`): `b`/`B`×512/1024, `c`, `E`/`G`/`k`/`M`/`P`/`Q`/`R`/`T`/`Y`/`Z`, `0b`/`0x`/`0o` radix prefixes. Upstream uses `uucore::parser::parse_size_u64` (forbidden by 04 §1, and wrong for GNU: it accepts `08`, `1m`, `1g`, `1 k` which the reference refuses — measured). The port's `SIZE_SUFFIXES = "cbBkKMGTPEZYRQ0"` and the radix/space rules are `__xstrtol`'s, measured against the reference case by case. |
| pass schedule | `create_standard_pass_sequence`, `create_test_compatible_sequence` (`shred.rs:513-620`) | **not used; fresh `passes::genpattern`** | See "Why the pass engine is GNU's". The port transcribes `genpattern` (`src/shred.c:394-620`'s pattern walk plus the Bresenham scatter) over GNU's `patterns[]` (`:676-699`), choosing with `passes::RandInt::choose` = gnulib's `randint_genmax` (`lib/randint.c`). Random passes are marked `-1`; the wrap in the rejection loop is `wrapping_sub` (marked `// gvnix:`). |
| random-source reading | `BytesWriter::fill_from_rng` (`shred.rs:185-246`) | **not used; fresh `passes::RandRead`** | See "Why the pass engine is GNU's". One buffered source (`passes::RandRead`) shared across all passes and operands, as gnulib's `randread` does; the built-in source is gvnix's `Rng`, not GNU's ISAAC (marked `// gvnix:` in `RandRead`). Read failures are `run::randread_error`: `‘…’: end of file` on EOF, `‘…’: read error: <strerror>` otherwise, with `QuoteStyle::Locale` quoting and `stop = true` so later operands are untouched (GNU's `error (exit_failure, …)`). |
| name obfuscation | `FilenameIter` (`shred.rs:108-146`) | **not used; fresh `passes::incname` + `run::wipename`** | See "Why the pass engine is GNU's". `incname` is GNU's big-endian base-64 counter over `nameset` (`src/shred.c:987-1009`); `wipename` is `wipename` (`:1037-1103`) — the shrinking-name rename loop, the `%s: renamed to %s` / `removed` verbose lines. `AuthFs::rename` has no `RENAME_NOREPLACE` (verified by grep across `crates/`), so `wipename` probes existence with `ctx.fs().metadata(&target, false)` before each rename; a race could still overwrite (NOTES.md). The parent-dir `fsync` of GNU's `dir_fd` is skipped — `AuthFs` has no directory sync (NOTES.md). |
| block/size arithmetic | `split_on_blocks`, `OPTIMAL_IO_BLOCK_SIZE` (`shred.rs:57, 751-770`) | **not used; fresh `run`** | GNU's `do_wipefd` sizes each pass from `ST_BLKSIZE` round-up, `i_size` and `--exact` (`src/shred.c:815-956`); the card §7 pitfall 2 (a 2-byte file is rounded to 4096 before `-u`, and `-x -s 10` gives exactly 10) is that arithmetic. `ST_BLKSIZE` is ported as GNU's `stat-size.h` rule with a `DEV_BSIZE = 512` fallback over `FileMeta::blksize`; a stdout target uses `DEV_BSIZE` because the output port reports no `st_blksize`. |
| pass-name formatting | `pass_name` (`shred.rs:436-441`) | **not used; fresh `passes::passname`** | GNU's `passname` (`src/shred.c:701-712`) prints three bytes as `%02x%02x%02x` or `random`; the `0x1xxx`/`0x0xxx` pattern families are indistinguishable in `-v` output, so the port prints GNU's three bytes. |
| the file loop and per-file work | `uumain`'s operand loop, `wipefile`, `wipefd`, `do_wipefd`, `dopass`, `dorewind`, `dosync` (`shred.rs:247-319` and GNU `src/shred.c:957-1146`, `:394-956`) | **not used; fresh `run`** | Upstream's file operations are its own `OpenOptions`/`File`; the port goes through `AuthFs::open_write` and `WriteHandle` (04 §4). The contract gives an applet **no file descriptor, no `seek`/`pwrite` and no directory sync**, so each pass is written from offset 0 with a fresh handle (GNU's `dorewind`), `set_len(0)` for `-u`, and `sync()` after each pass. The `-f` recovery is `ctx.fs().set_mode(p, 0o200, true)` on `EACCES` (GNU's `chmod(name, S_IWUSR)`), and a failed chmod lets the chmod's errno stand (the `FIXME` at `src/shred.c:1112`). GNU's `O_DIRECT`/`try_without_directio`/bad-sector `lseek` retries have no counterpart in gvnix (NOTES.md). |
| verbose progress | upstream's `-v` | **not used; fresh `run::human_readable` + `vline`** | GNU's `dopass` prints `pass i/n (name)...` and, after a 5 s threshold, `off/size pct%` with `human_readable` (`src/shred.c:520-625`, `lib/human.c`) under `human_autoscale | human_SI | human_base_1024 | human_B`, `human_floor` for the offset and `human_ceiling` for the size. The port's `human_readable` is integer-only (no floats), letter table `KMGTPEZYRQ`, always printing the `.0` fraction and the `iB` suffix, sized for those flags. The 5 s threshold uses `RunCtx::now()` in whole seconds (`div_euclid(1_000_000_000)`), so goldens stay deterministic while each pass finishes under 5 s. `-v` lines go through `io.err().line()` with an explicit `shred: ` prefix (the text port does not prepend the program name, unlike `ErrRecord`), and leave the status untouched, matching GNU's `error (0, 0, …)`. |
| schema / plan | — | **fresh** (`schema.rs`, `plan.rs`) | Card §4: `schema()` is plain `Schema::text()`; `with_present()` masks to `["line"]` (field activation `always | line`); `describe()` returns `PlanFragment::opaque()`, `Supports::default()`, `OutputKind::Bytes` (plan lowering `opaque`, pushdown `None`). |
| actions | — | **fresh** (`actions.rs`) | Card §5: `shred.write` always, `shred.delete` on `-u`/`--remove`, `shred.set_mode` on `-f`/`--force`, each `Action::paths(&operands)` (which skips `-`, the output port). One unit test per row. |
| upstream's own unit tests | `shred.rs:876-910` (`test_align_non_exact_control_values`, `test_align_non_exact_cycle`, `test_align_exact_cycle`) | **not ported** | They test `split_on_blocks`' alignment, which the port replaces with GNU's `do_wipefd`/`dopass` size rules (see the block/size row). The GNU round-up behaviour is pinned by the card §7 pitfall 2 goldens (`shred-exact`) and `run`'s own tests instead. |
| upstream tests | `test_shred.rs` (30 functions) | **ported under the same names** (`tests/uutils.rs`, 25 of them) | `cargo xtask uutils-tests shred`: 30 upstream tests, 25 ported, 5 excluded below. The ported bodies are upstream's, with the message spellings of "Upstream bugs found" corrected to the reference's and the `wasi_runner`/`feat_diagnostics` cfgs dropped (WASI and the diagnostics feature are not targets of this build; the pinned reference is Linux, spec card §6). The rows not ported are in the section below. |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_random_source_regular_file` | It asserts uutils' `StdRng` output: the exact file bytes after `-vn3` with a fixed source (`many_bytes[(4096*2)..(4096*3)]`) and an all-`random` pass schedule. GNU's `randint`/`randread` consume the source differently (one shared buffer, a Bresenham-scattered schedule), so neither the bytes nor — in general — the schedule match; the pass-name behaviour it probes is covered by `shred-verbose-passes` and the `gnu-diff` matrix instead. |
| `test_shred_twenty_passes_with_known_random_source` | Its 20-entry `expected_passes` list is uutils' `StdRng` schedule (`ffffff 924924 888888 …`), measured above to differ from GNU's (`aaaaaa b6db6d 249249 …`). gvnix follows GNU, so the list is GNU's, not upstream's; GNU's schedule is pinned by `gnu-diff` and the `shred-verbose-passes` golden, not by this test. |
| `test_shred_nineteen_passes_first_and_last_are_random` | Same reason: it pins uutils' `StdRng` pass order for `-n 19`. GNU's first/last-pass behaviour under a fixed source is covered by the `gnu-diff` matrix and the verbose goldens. |
| `test_snippet_points_at_the_unknown_unit` (`mod diagnostics`) | It is upstream's `feat_diagnostics` feature, not a behaviour of the reference: it runs `-s 4vv` with `terminal_sim_stderr()` and asserts a caret snippet (`not a known unit`, a box-drawn annotation). GNU 9.4 answers that size with one line, `shred: invalid file size: ‘4vv’`, which is what the port prints and what `test_plain_message_when_stderr_is_a_pipe`, the errors goldens and `args::tests` pin. `gvnix-applet-api` has no terminal simulation and 04 §2 gives no diagnostic richer than `message (strerror)`. The test is `#[cfg(all(feature = "feat_diagnostics", not(wasi_runner)))]` upstream, so upstream's own default CI does not run it either. |
| `test_snippet_underlines_a_size_with_no_number` (`mod diagnostics`) | Same as above: the `feat_diagnostics` caret snippet for `--size=vv`, which gvnix has no counterpart to render. |

## Upstream bugs found

1. **Three tests pin uutils' `StdRng` pass schedule, not GNU's.**
   `test_shred_twenty_passes_with_known_random_source`,
   `test_shred_nineteen_passes_first_and_last_are_random` and
   `test_random_source_regular_file` assert the exact pattern order and file bytes that
   uutils' `rand::StdRng` produces. Measured against the reference with a fixed
   `--random-source`, GNU's `genpattern`/`randint` schedule is different (see "Why the pass
   engine is GNU's"), so these three are excluded rather than ported; GNU's schedule is
   pinned by `gnu-diff` and the verbose goldens.
2. **The size-error messages quote a value with the ASCII apostrophe.**
   `diagnostics::test_plain_message_when_stderr_is_a_pipe` (and upstream's size diagnostics
   generally) spell the refused size in `'…'`; the reference quotes a *value* with `quote()` —
   U+2018/U+2019 in a UTF-8 locale (`lib/quotearg.c:1047`, `quote_quoting_options = {
   locale_quoting_style, … }`), measured as `shred: invalid file size: ‘4vv’`. The ported test
   asserts the reference's quotes. (An *operand* in a per-file line is `quotef`'d, which is
   shell-escape quoting and gives a different spelling; both styles are the reference's, not a
   mixture.)
3. **`-u` and `--remove` are two arguments upstream, one option in GNU.** Upstream's `uu_app`
   declares `WIPESYNC` (`-u`) and `REMOVE` (`--remove`) separately and gives `-n` a clap
   `default_value("3")`; GNU has one option (`-u` = `--remove` with no value), no clap default
   (the default of 3 is applied in the run, `src/shred.c:1167`), and refuses a repeated
   `--random-source` with different values (`src/shred.c:1216-1219`). The port follows GNU;
   see the `uu_app()` row.