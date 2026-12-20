# `truncate` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/truncate` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/truncate` — `truncate.rs`, 580 lines, of which
486 before its own `mod tests`; `Cargo.toml`; `locales/en-US.ftl`; and
`vendor/uutils-coreutils/tests/by-util/test_truncate.rs`, 616 lines, 49 test functions — 44 at
the top level, 2 in its `mod diagnostics`, 3 in its `mod fifo`).

Behaviour reference: GNU coreutils 9.4 — the pinned container (`cargo xtask gnu-run
truncate -- …`, `cargo xtask gnu-diff truncate`, `cargo xtask golden truncate
--record-from-gnu`). `src/truncate.c` is quoted from the 9.4 source where a line explains a
rule; every message and exit status in the port was read off the container, not off the C.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uu_app()` | `truncate.rs:181-245` | **adapted** (`args::command`) | Same five in-scope options with upstream's spellings, value names and help strings (`-c/--no-create`, `-o/--io-blocks`, `-r/--reference=RFILE`, `-s/--size=SIZE`), `infer_long_args(true)` for GNU's abbreviation of long options (`--io` for `--io-blocks`, unit-tested), `disable_help_flag`/`disable_version_flag` with plain `--help`/`--version` flags added, because GNU's optstring is `"cors:"` — `-h` and `-?` are *invalid options*, measured `invalid option -- 'h'`. `-s`/`-r` take `ArgAction::Append` rather than `Set`: glibc lets an option repeat and keeps the last value (measured `truncate -r a -r b -s +1 c` uses `b`), where clap 4 refuses a repeated `Set` argument. |
| `uumain`'s option handling | `truncate.rs:153-179` | **not used; fresh `args::scan`** (`args.rs`) | Upstream reads `ArgMatches`, which keeps values but not the order the options arrived in, and cannot say at which argument a *value* was refused. `truncate.c:265-372` reads and validates `-s` inside the loop (`xstrtoimax` at `:293`, the multiple-modifier check at `:296-301`) and exits there, before a later `-Q` is seen; measured `truncate -s abc -Q` prints only `Invalid number: ‘abc’`. `scan` replays that loop over `ParseCtx::args` (04 §2), which is also what makes `-s 5 a -s 10 b` size both files to 10 (options are not permuted ahead of operands). |
| `TruncateMode` and `is_relative` | `truncate.rs:27-36, 130-151` | **reused, renamed** (`upstream::truncate::Mode`) | The six cases are GNU's six: `SIZE`, `+SIZE`, `-SIZE`, `<SIZE`, `>SIZE`, `/SIZE`, `%SIZE`. The unit test `is_relative_covers_every_modifier` is upstream's `is_relative`. |
| `TruncateMode::to_size` | `truncate.rs:57-125` | **adapted** (`upstream::truncate::Mode::to_size`) | Same six arms and the same `saturating_sub` for `-` (card §7 pitfall 3, `truncate -s -99` on 8192 gives 8093 and a reduction past 0 ends at 0). Two changes, both measured: the arithmetic is exact in `u128`, and the ceiling is the greatest length a file can take, so `-s 9223372036854775807` reaches `ftruncate` and answers `File too large` while `-s +9223372036854775807` is `overflow extending size of file ‘f’` with the file left alone — upstream instead answers `Invalid number: …: Value too large for defined data type` for both. Round-up is `div_ceil(n) * n`, which keeps a length already a multiple of `n` (measured `%4` on a 4-byte file leaves 4, upstream's `test_round_up_already_aligned`). |
| `SizeCalculationError` | `truncate.rs:38-41` | **reused** (`upstream::truncate::CalcError`) | Both arms: `DivisionByZero` (`/0`, `%0`) and `Overflow`. Which one `run` prints, and where, is under `run()` below. |
| `parse_mode_and_size`, `is_modifier` | `truncate.rs:430-520` | **adapted, with uutils' size grammar replaced by GNU's** (`upstream::truncate::parse_size_arg`) | The mode/modifier/sign reading is upstream's, including `multiple relative modifiers specified` as one message for `<+1`, `/-2`, `>+3` (measured, with the Try line, exit 1) and the way an invalid *second* modifier character is reported with the modifier consumed but the rest of the argument after it (`-s <<1` → `Invalid number: ‘<1’`). The number itself is *not* parsed by `uucore::parser::parse_size` (04 §1 forbids a `uucore` dependency, and the copy is wrong for GNU as well): uutils accepts `0x10`, `0b1010`, a leading `=`, `b` as 512, lowercase `p`/`q`/`r`/`y`/`z` and a `B` after a binary prefix (`1KIb`), all of which the reference refuses. The port parses what `xstrtoimax` accepts, with the suffix table `truncate.c:262` gives it (`kmgtKMGTPEZYRQ0`, no `b`, and `KB`/`MB`… decimal), and space may sit before the argument and between a modifier and its number (the modifier is `truncate.c`'s, and `xstrtoimax` skips what follows it) but never between a sign and its number and never around a unit (measured: ` 1K`, `<\t1`, `% 4` accepted; `- 1`, `+ 1`, `1 K`, `1K ` refused) — see `upstream/truncate.rs` `// gvnix:` marks and `tests/golden/*`. |
| `file_truncate`, `truncate`, `do_file_truncate` | `truncate.rs:247-428` | **not used; fresh `run::truncate_one`** | Upstream's file operations are its own `OpenOptions::new().write(true).create(create)` and `File::set_len`; the port goes through `AuthFs::open_write` and `WriteHandle::set_len` (04 §4). The observable sequence is the reference's: open (creating unless `-c`), read the length and `st_blksize` from the handle's metadata, scale `-o`, compute, `set_len`. A FIFO or socket is refused before the open, because the core's `WriteOpts` has no `O_NONBLOCK` and the stage would wait for a reader that never arrives; the reference's `O_NONBLOCK` open answers `ENXIO` and that is the line printed (upstream's `truncate.rs:253-257` notes the same hazard). |
| `io_block_size`, `sane_blksize_from_metadata` | `truncate.rs:260-271` | **adapted** (`run::sane_blksize`) | `-o` multiplies by `st_blksize` of the operand, falling back to 512 when the metadata carries none. The multiply is checked and answers `overflow in N * M byte blocks for file ‘F’` per file, after the open — measured: `truncate -o -s 9223372036854775807 newf` leaves an empty `newf` and exits 1. Upstream's `sane_blksize_from_path` parent-directory fallback has no role here: the length comes from the handle the run already holds. |
| upstream's `-r` stat | `truncate.rs:330-345` | **adapted** (`run::run`) | The reference is stat'ed once, before the operands, following symlinks; a failed stat ends the whole run with `cannot stat ‘RFILE’: …` (measured: it does, even with `-c` and even when a `-s` would have made the operand's own size irrelevant), and `-o -r ref -s +1` adds one block to the *reference's* length, not the operand's (measured with a 9-byte reference and a 5-byte operand: 4105). |
| upstream's `TruncateError` / `locales/en-US.ftl` | `truncate.rs` error enum, 40 fluent messages | **not used; fresh `ErrRecord`s and message strings** | Every message the reference prints is spelled out at its call site with the quoting `quote_name` gives (04 §2's diagnostics rules), so `truncate: ` prefixes, `‘…’` for a value named in a usage error and shell-escaped always-quoted operands (`quoteaf`) are the ones measured. `ErrRecord`s carry `path` and `errno` for `--jsonl` (04 §8). |
| upstream's own unit tests | `truncate.rs:486-580` (`test_to_size`, `test_scale_mode_by_io_block_size`, `test_round_up_*`) | **ported as `to_size_is_the_references_arithmetic`, `o_counts_the_size_in_the_files_block_size`, `each_mode_sizes_a_file_as_gnu_does`** | Same arithmetic; the expected values are the reference's where the two disagree (see `to_size` above). |
| upstream tests | `test_truncate.rs` (49 functions) | **ported under the same names** (`tests/uutils.rs`, 48 of them) | `cargo xtask uutils-tests truncate`: 49 upstream tests, 48 ported, 1 excluded. The ported bodies are upstream's, with the five message spellings of "Upstream bugs found" 1 and 2 corrected to the reference's and the `#[cfg_attr(wasi_runner, ignore = …)]` attributes dropped (WASI is not a target of this build; the pinned reference is Linux, spec card §6). The rows not ported are in the section below. |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_snippet_counts_the_mode_character_before_the_size` (`mod diagnostics`) | It is upstream's `feat_diagnostics` feature, not a behaviour of the reference: it runs `--size=+2Zx` with `terminal_sim_stderr()` and asserts a caret snippet at `truncate:1:19` and the upstream-only phrase `not a known unit`. GNU 9.4 answers that size with one line, `truncate: Invalid number: ‘+2Zx’`, which is what `truncate` prints and what the ported `test_plain_message_when_stderr_is_a_pipe`, the errors goldens and `args::tests` pin. `gvnix-applet-api` has no terminal simulation and 04 §2 gives no diagnostic richer than `message (strerror)`, so the feature has no counterpart here to test. The test is `#[cfg(all(feature = "feat_diagnostics", not(wasi_runner)))]` upstream, so upstream's own default CI does not run it either. |

## Upstream bugs found

1. **`test_error_filename_only` asserts clap's words.** Upstream expects
   `stderr_contains("error: the following required arguments were not provided:")`, which is
   clap's message for a missing required argument. The reference asks in its own sentence —
   recorded as `truncate: you must specify either ‘--size’ or ‘--reference’` in
   `tests/golden/errors.yaml:truncate-no-size` — and the ported test asserts that. The exit code upstream pins (1) is the reference's and is kept; note that
   GNU has no exit-2 path at all, so a usage error is a 1 in both programs.
2. **Five tests quote a value with the ASCII apostrophe.** `test_invalid_numbers`,
   `test_truncate_bytes_size`, `test_empty_size`, `test_sign_as_a_size` and
   `diagnostics::test_plain_message_when_stderr_is_a_pipe` spell the refused size in `'…'`;
   the reference quotes a *value* with `quote()` — U+2018/U+2019 in a UTF-8 locale (`‘abc’`,
   measured, and recorded in `tests/golden/errors.yaml:truncate-bad-number`). The port asserts
   the reference's quotes. (An *operand* in a per-file line is `quoteaf`'d, which is shell-escape
   quoting and does give ASCII `'…'` — `cannot open 'a/b' for writing: …`. Both styles are
   therefore present in this file, and they are the reference's, not a mixture.)
3. **`test_truncate_non_utf8_paths` writes a fixture the test never truncates.** It makes the
   file with `at.write(&file_name.to_string_lossy(), "test content")`, which names a file whose
   two non-UTF-8 bytes have become U+FFFD, and then runs
   `truncate -s 10 <the real byte name>` — a name that does not exist, so the run *creates* it
   and succeeds, which is what the assertion says but not the path the fixture put on disk.
   `test_reference_non_utf8_path` has the same shape and is saved by creating the reference
   with `truncate -s +5KB` itself, so it does compare the byte-exact name. Both are ported
   unchanged: they pass either way, and inventing a stricter fixture would be a difference
   from upstream for no gain. The byte-exact path *reading* is pinned by the applet's own
   `upstream::truncate::tests` and the errors goldens (`<prog>` quoting of an odd name).
