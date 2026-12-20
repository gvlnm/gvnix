# `touch` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/touch` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/touch` — `touch.rs` (1066 lines),
`error.rs` (54); the tests in `vendor/uutils-coreutils/tests/by-util/test_touch.rs`,
1260 lines, 66 test functions).

Reference: GNU coreutils 9.4 — the pinned container (`cargo xtask gnu-run touch -- …`,
`cargo xtask gnu-diff touch`, `cargo xtask golden touch --record-from-gnu`) and the
unpacked 9.4 sources, quoted by file and line: `src/touch.c` (438 lines). Every quoted
line was read in that tree.

Commands used: `cargo xtask upstream touch --tests` (66 upstream test functions),
`cargo xtask uutils-tests touch` (66 upstream tests, 63 ported, 3 excluded,
0 unaccounted — the rows adapted from four of the ported tests are listed under
"Upstream bugs found"), `cargo xtask gnu-diff touch` (all cases identical),
`cargo xtask golden touch` (the generated rows of that suite included),
`cargo xtask coverage touch` (94.1%).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uu_app()` | `touch.rs:270-383` | **reused with the I/O adapted** (08 §1.1 approach 3; `args::command`) | Kept: the whole in-scope table (all of upstream's options are in scope — only the *values* of `-d` are piloted), every short/long spelling and help string, `infer_long_args(true)`, `disable_help_flag(true)` (GNU's optstring has `h` for `no-dereference` and no `v`: measured `touch -v f` → `invalid option -- 'v'`), and `--help`/`--version` with no short forms. Changed: GNU's `longopts` order (`touch.c:81-91`, help and version last) instead of upstream's, because the core prints its ambiguity list in declaration order (04 §2); `args_override_self(true)` so a repeated option is one value, as glibc's single variable is (`touch -c -c f`); `allow_hyphen_values` on the value-taking options, because glibc reads the next word for a `required_argument` option even a hyphen-leading one (measured: `touch -d -5 f` reads the date `-5`). |
| `uumain`'s option loop | `touch.rs:203-268` | **adapted** (`args::scan` + `Opt`, `args.rs:294-392`) | `ArgMatches` keeps values, not the order the options came in, and it cannot answer when a *value refusal* happened: the reference reads `-t` and `--time` **inside** the loop and stops there on a bad value (`touch.c:309-315`, `:320-322`), before any later option is read and before the operand check. The port re-runs glibc's `getopt` loop over the raw argument bytes (`ParseCtx.args`, 04 §2) as a list of occurrences, so a refused value exits exactly where the reference's does (`args::parse`, the `Opt::Timestamp`/`Opt::Time` arms). `-f` reads nothing, as GNU's `case 'f': break;` does (`touch.c:293`). |
| `Options`, `ChangeTimes`, `determine_atime_mtime_change` | `touch.rs:60-125, 546-572` | **adapted** (`args::TouchArgs`, `args.rs:38-86`; the mask logic in `parse()`) | Same fields and the same OR semantics of `-a`/`-m`/`--time` (`CH_ATIME`/`CH_MTIME`), plus `date_set` — "did `-t` appear", the fact the reference's post-loop conflict check needs (`touch.c:338-339`: `-t` with `-r` or `-d` is `cannot specify times from more than one source`, then `usage (EXIT_FAILURE)`: status 1 with the Try line, measured). |
| `is_timestamp`, `get_year`, `all_digits`, `shr2`, `is_first_filename_timestamp` | `touch.rs:153-200` | **not used; fresh `parse_stamp` + `Stamp`** (`args.rs:394-510`) | The reference's `-t` grammar is its `posixtime` with `PDS_LEADING_YEAR \| PDS_CENTURY \| PDS_SECONDS` (`touch.c:309-317`), and a value it cannot read — grammar or calendar (its comment at `touch.c:404-407`: the implementation rejects every date `localtime` would fail on) — is `invalid date format ‘…’` and exit 1, inside the loop, before any operand is touched. The port splits the same rule: `parse_stamp` reads the grammar inside the loop (`args::parse`, the `Opt::Timestamp` arm, `args.rs:656-664`), and `Stamp::resolve` does the calendar round-trip against the run's clock and zone at run time (`run::resolve_times`); the split is invisible — a refused value is the same message, exit 1, nothing created (unit tests `a_bad_stamp_is_the_references_line`, `a_stamp_the_calendar_refuses_is_an_error_record`; goldens `touch-err-stamp-month`, `touch-err-stamp-out-of-range`, `touch-err-stamp-secs-61`, and the two-digit-year rule, spec card §7 pitfall 2, the ported `test_touch_2_digit_years_*`). |
| `timestamp_to_filetime`, `filetime_to_zoned`, `build_timestamps`, `Timestamp`/`Timestamps` | `touch.rs:143-151, 650-667` | **not used** | File times are `i64` nanoseconds reached through `AuthFs::set_times` (04 §1: `filetime` is not a dependency of this applet); the tests carry the same two fields in a local `FileTime` (`tests/uutils.rs`). |
| `touch`, `touch_file`, `create_without_truncate`, `update_times`, `set_times_by_path`, `try_futimens_via_write_fd` | `touch.rs:385-710` | **not used; fresh `run()`/`touch_one`/`touch_stdout`/`resolve_times`** (`run.rs`) | Upstream's file operations are its own `open`/`utimensat`/`futimens` chain; the port goes through the core's fs services (`AuthFs`), where the observable behaviours are what have to match, each measured against the reference: a missing operand is created empty, `truncate: false`, unless `-c` or `-h` (and `-c` on a missing operand is exit 0, silent — spec card §7 pitfall 3, `touch.c:129,198`); an existing file, reached directly or through a symlink, is never truncated (the unit test `a_missing_file_is_created_with_the_runs_clock` and the ported `test_touch_does_not_truncate_symlink_target`); a dangling symlink's target is created by `touch` itself (ported `test_touch_through_dangling_symlink_creates_target`); the three diagnostics are `failed to get attributes of` (`touch.c:350`), `cannot touch` (`:194`) and `setting times of` (`:200`), each with the system's errno text, reported per operand in order and the run continuing (`run::report`; goldens `touch-missing-parent`, `touch-multi-operand-then-missing`). |
| the `-d` value | `touch.rs:754-830` (`parse_date`, its `jiff`/`strtime` parse) | **not used; the core's `parse_gnu_date_ts`** (docs/04's gnulib pilot) | The out-of-scope verdict comes from the lexer: a form the core reports as `Unsupported` is refused as `UsageError::unsupported("-d <value>")` with the Try line and exit 1 (spec card §3, measured). The same refusal is given to the values the pilot parses but that cannot be `i64` nanoseconds — year 0 and far dates; see "Upstream bugs found" 3. |
| the `-r` reference | `touch.rs`'s `-r` handling | **adapted** (`run::resolve_times`, `run.rs:105-200`) | The reference is stat'ed before anything else is read for, with `lstat` when `-h` (`touch.c:345-350`), a failed stat is `failed to get attributes of …` and stops the run, and the reference's two times are the times set. The ported `test_touch_reference`, `test_touch_reference_dangling` and `test_touch_reference_symlink_with_no_deref` pin the three sides. |
| the `-` operand | `touch.rs`'s stdout handling | **adapted** (`run::touch_stdout`) | `-` is the file open as stdout, by its real path (the port resolves fd 1); it is created like any other missing operand unless `-c`, and `touch -h -` touches nothing and exits 0 (the ported `test_touch_dash`, `test_touch_dash_updates_stdout_file`, `test_touch_changes_time_of_file_in_stdout`). |
| the obsolete two-operand form | `touch.rs`'s `is_first_filename_timestamp` | **adapted** (`run::obsolete_time`, `run::obsolete_warning`) | The `MMDDhhmm[YY]` form is valid only when there are two or more operands and the run's `_POSIX2_VERSION` is below 200112 (`touch.c:392-417`); the pinned reference build's default is at least 200112 (measured: `touch 01011200 f` touches both files), so the form is inert there and reachable only through `_POSIX2_VERSION=199209` with `POSIXLY_CORRECT`, which is where the `warning: 'touch …' is obsolete` line goes unless `POSIXLY_CORRECT` is set — the ported `test_obsolete_posix_format` and its `_with_year` sibling pin both. |
| the error text | `error.rs` | **not used; fresh** (`run::report`, `ErrRecord`) | The reference's diagnostics are the three lines above with errno's text; the port builds `ErrRecord`s so `errno` and `code` are carried (04 §8) and renders them through the applet's text formatter. |
| upstream tests | `test_touch.rs` (66) | **ported under the same names** (63, `tests/uutils.rs`) + one of the port's own | The ported suite adds `test_touch_zone_offset` (no upstream row): the fixed-offset half of a `-d` date with `TZ=UTC-8` — POSIX inverts the sign, so that is a zone eight hours *east* of UTC (04, the core's `Tz`). The three rows not ported are under "Excluded upstream tests". |

## Notes on the date value

* `-d` reaches the core's gnulib pilot (`parse_gnu_date_ts`); the pilot's range is the
  range of `i64` nanoseconds, so a value the pilot parses but that is not representable
  (year 0, far dates) is refused the way an out-of-scope form is (spec card §3) —
  measured on both sides, see "Upstream bugs found" 3.
* A date with a zone but no time — `-d a` (military zone A, UTC+1), `-d now` — is
  midnight in that zone, and both the port and the reference truncate "now" to that
  midnight (measured: at 2026-01-01 08:30 UTC, `touch -d a f` → mtime
  2025-12-31 23:00 UTC in both).
* The zone of `-t` and of a zone-less date is the run's `TZ`, read by the core's
  `Tz::parse`; a string the zone model does not read (DST rule strings, zoneinfo
  names — 04, F-later) falls back to UTC, which is where
  `test_touch_mtime_dst_fails` diverges (see "Excluded upstream tests").
* The reference quotes a refused *value* in the locale style (U+2018/U+2019) and a
  *file name* in the file style; the ported tests assert each as the reference spells
  it (see "Upstream bugs found" 4).

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_touch_mtime_dst_fails` | It expects `touch -m -t 202003080200` to fail under `TZ=EST+5EDT,M3.2.0/2,M11.1.0/2`: 02:00 on 2020-03-08 does not exist in that zone's DST rules. The core's zone model is fixed-offset only (04; the ported `test_touch_set_date_without_leading_zeroes` is likewise ignored), so the port reads that `TZ` as UTC and the command succeeds. Measured both ways: the reference prints `touch: invalid date format ‘202003080200’` and exits 1; the port sets mtime 2020-03-08 02:00:00 UTC and exits 0. The TZ-Variable DST-rule grammar is a later milestone, so the failing side is not implementable in the pilot. |
| `test_touch_trailing_slash_windows` | `#[cfg(windows)]` only: it never runs in upstream's POSIX CI either. The port builds for UNIX with the pinned Linux reference (spec card §6, the five `src/platform/` files), and the POSIX trailing-slash semantics are covered by the ported `test_touch_trailing_slash` and `test_touch_trailing_slash_no_create`. |
| `test_touch_dash_unsupported` | `#[cfg(wasi_runner)]` only: it asserts the WASI-specific refusal `touch: touch - (stdout) is not supported on WASI`. The port's host build supports `-` — the ported `test_touch_dash`, `test_touch_dash_updates_stdout_file` and `test_touch_changes_time_of_file_in_stdout` pin that behaviour — so there is no counterpart to port on this target. |

## Upstream bugs found

1. **`test_touch_set_date_wrong_format` asserts uutils' own wording.** Upstream expects
   `stderr_contains("Unable to parse date: 2005-43-21")` — uutils' `error.rs` text. The
   reference reports `touch: invalid date format ‘2005-43-21’` and exits 1
   (`touch.c:312-313`); the ported test asserts the reference's line.
2. **`test_touch_trailing_slash` asserts uutils' own wording.** Upstream expects
   `cannot touch 'no-file/'`. The reference reports the failed create through the same
   diagnostic a failed update gets — measured `touch no-file/` → `touch: setting times
   of 'no-file/': No such file or directory`, exit 1 (`touch.c:200`) — and the port
   asserts that line. (`cannot touch` is the reference's diagnostic for the other
   create failures, e.g. a directory it cannot write (`touch.c:194`) — the ported
   `test_touch_permission_denied_error_msg`.)
3. **`test_touch_set_date_year_zero` cannot pin the value upstream pins.** Upstream (a
   regression for its #11804) asserts that `-d 0000-01-01` succeeds and the year-0 mtime
   is read back, through `jiff`, which has no 32-bit limit. What the value on disk is
   belongs to the file system, not to the date: measured, the pinned GNU 9.4 on ext4
   stores the 32-bit inode limit — `touch -d 0000-01-01` → mtime -2147483648
   (1901-12-13 20:45:52 UTC), `touch -d 3000-01-01` and `touch -d 2500-01-01` →
   15032385535 (2446-05-10 22:38:55) — while the same GNU on tmpfs stores the true
   -62167219200 and 32503680000. (`date -d 0000-01-01` prints the true value on both,
   which is what makes it a storage limit rather than a parsing one; NOTES.md records
   the measurements.) The applet now hands the instant to the file system as seconds,
   so it agrees with GNU on either file system; the fixture directory of a ported test
   is on whichever file system the run happens to use, so the port asserts what no
   32-bit overflow can break — success, a created file, and both times far before the
   epoch. The two exact values are pinned by the applet's own
   `run::tests::a_date_the_file_system_clamps_is_written_as_the_clamp`.
4. **The invalid-date rows quote the value with the ASCII single quote.** Upstream's
   `test_touch_set_date_wrong_format`, `test_touch_invalid_date_format`,
   `test_touch_invalid_timestamp_leading_multibyte_char` and
   `test_touch_invalid_timestamp_reports_original_input` spell the value in `'…'`; the
   reference quotes a value in the locale style, U+2018/U+2019 (`‘…’`, `touch.c:312-313`
   `quote()`), and the port follows it (goldens `touch-bad-date`, `touch-err-stamp-*`).
