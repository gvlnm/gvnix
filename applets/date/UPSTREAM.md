# `date` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/date` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/date`)

## What is reused instead of upstream's `src/uu/date`

Nothing was vendored. `date`'s two hard parts — reading a `-d`/`-f` string and formatting an
instant — are core APIs here: `gvnix_applet_api::gnu::parse_gnu_date` (gnulib `parse-datetime.y`,
its documented pilot subset) and `gvnix_applet_api::gnu::format_gnu_time` (gnulib `nstrftime` with
GNU's flags, widths and `%N`/`%s`/`%q`), and the zone model is the core's `Tz` (04 §1.1, §Helpers).
Upstream re-implements all three in Rust — `date.rs` alone is 1469 lines of parser shims, locale
month tables, `FIXED_OFFSET_ABBREVIATIONS` and epoch/`%O`/extended-year substitutes — and 04 §0
("Applets must not change a core or support API to suit themselves") means the core's versions win
where they cover the same ground.

What did come from upstream is its **tables**, because a table cannot be argued about: the ISO-8601
and RFC-3339 format strings and their `FMT` value names (`upstream/format.rs`, from `date.rs:984`
`make_format_string` and the `Iso8601Format`/`Rfc3339Format` enums), and the option-name set. Each
row was then checked against the reference with `cargo xtask gnu-run date -- …`; the two places
where upstream and GNU differ are in the "Upstream bugs found" section below.

## Approach per function

| Function / item | Upstream file | Approach | Reason |
|---|---|---|---|
| `uumain` (control flow: resolve the instant → choose the format → print once per date) | `src/uu/date/src/date.rs:344` | adapted | The order of the checks follows GNU's `main` (date.c:381-663) instead: glibc's option loop, then the mutual-exclusion checks of date.c:489-540, then `print_date` per date. Where upstream and GNU differ, GNU wins (08 §1). |
| `uu_app` (clap definitions) | `date.rs:681` | fresh | Option *syntax* is glibc's, not clap's: `-Iseconds` takes its value from the rest of the cluster (`INLINE_SHORT_VALUES`, api-0.45), a repeated `-u` is accepted (`ArgAction::Count`), `--date --utc` takes `--utc` as the value, and `-q`/`--fB` must print glibc's wording. The command exists only to be introspected by the core's `OptTable` (04 §2). |
| `make_format_string`, `Iso8601Format`, `Rfc3339Format` | `date.rs:984`, `date.rs:169-214` | adapted (verbatim strings) → `src/upstream/format.rs` | The format strings themselves are GNU's (date.c:120-140) and match upstream byte for byte. What is *not* upstream's: how a value is matched (`argmatch`, so `-Imin` is `minutes` and `-Ix` prints the table) and `--rfc-3339` without a value being invalid (glibc requires it). |
| `escape_invalid_bytes` | `date.rs:233` | fresh → `src/bytes.rs` | Upstream escapes non-UTF-8 bytes into the format string; here a `+FORMAT` must survive to `format_gnu_time` byte for byte, so the argument is mapped into the Private Use Area and back (lossless), which is also what makes `%5é` count bytes. See NOTES.md "Decisions", 4. |
| `strip_parenthesized_comments`, `parse_military_timezone_with_offset` | `date.rs:259`, `date.rs:297` | not used | Both are upstream shims in front of `parse_datetime` for forms the core's parser puts outside its pilot (parenthesis comments, `m9`). Refusing them is the applet's job (`RunError::Unsupported`, 04 §3.1) — card §3 puts "free-form `-d` strings beyond the `parse_gnu_date` pilot subset" out of scope. |
| `substitute_epoch_seconds`, `strip_o_modifier`, `substitute_extended_year`, `surrogate_year`, `format_date_with_locale_aware_months` | `date.rs:800-1010` | not used | The core's `format_gnu_time` handles `%s`, the `%O` modifier, years above 9999 and `%-d`-style flags itself (they are in the reference's own strftime), which the golden case `date-fmt-all-directives` and the edge suite show. Locale-aware month names are out of scope: the card §7.2 pins the C-locale default format. |
| `FIXED_OFFSET_ABBREVIATIONS`, `TZ_ABBREV_CACHE`, `ohos_system_zone` | `date.rs:1011-1041`, `date.rs:43` | not used | `%Z`, `%z` and `TZ=` go through the core's `Tz`, whose abbreviation table is GNU's (`CEST`/`CET`, not the IANA name). |
| `get_clock_resolution` (4 platform cfgs) | `date.rs:1260-1290` | not used | The `%-N` rewrite is not a clock read in GNU: it is `adjust_resolution` (date.c:166-190) on the *format*, applied when a resolution option is given. Ported in `args.rs` from date.c, and pinned by the golden case `date-fmt-resolution-N`. |
| `set_system_datetime`, `convert_for_set` | `date.rs:1299-1347` | not used (yet) | No core API for the clock (CONTRACT_REQUEST.md §1). `-s` parses and plans `date.set_clock` (card §5), and `run()` refuses with `Unsupported` meanwhile; `--set`'s value is still parsed as a date so the usage errors match GNU. |
| `DebugOptions` (`--debug`) | `date.rs:125` | not used | Out of scope (card §3): `parse()` returns `UsageError::unsupported("--debug")`. |
| `--resolution` | `date.rs:78` | not used | Not in card §2's in-scope table. Treated like §3's other out-of-scope options: visible in `--help`, refused. NOTES.md, "Refusals". |

## Excluded upstream tests

`cargo xtask uutils-tests date` requires every test of `tests/by-util/test_date.rs` (161 of them)
to be ported to `tests/uutils.rs` (116 are — one of them, `test_date_set_mac_unavailable`, is
behind upstream's macOS `#[cfg]`, so 115 run on Linux) or listed here (45). Each reason names the measured
difference; "the reference" means GNU coreutils 9.4 in the pinned container, and every claim below
was measured with `cargo xtask gnu-run date -- …` or with the two wrappers
`applets/date/tests/tools/gref` and `…/uref`, which run the reference and our binary with the
same pinned clock.

| Test | Reason |
|---|---|
| `test_extra_operands` | upstream expects `extra operand 'extra'`; the reference quotes with U+2018/U+2019 (measured: `extra operand ‘extra’`), which is what we print. The behaviour is pinned by the golden case `date-err-extra-operand` and by the gnu-diff row `["-d","@0","x"]`. |
| `test_bad_format_option_missing_leading_plus_after_d_flag` | same: the reference prints `the argument ‘q’ lacks a leading '+'` with U+2018/U+2019; upstream's string leaves the operand unquoted. Pinned by the golden case `date-lacks-leading-plus`. |
| `test_date_format_without_plus` | same quoting difference around `invalid date ‘%s’`. |
| `test_date_invalid_utf8_byte_rejected` | same quoting difference around `invalid date ‘\340’`; the octal escape itself matches. |
| `test_date_file_invalid_utf8_line` | same quoting difference around `invalid date ‘Hello\377x’`. Pinned by the golden case `date-f-invalid-utf8-line`. |
| `test_date_file_invalid_utf8_line_continues` | same quoting difference; the "rest of the file is still printed" half is pinned by `date-f-bad-line`. |
| `test_date_stdin_invalid_utf8_line` | same quoting difference. |
| `test_invalid_long_option` | upstream asserts clap's `unexpected argument '--fB'`; the reference prints `unrecognized option '--fB'`, which is what we print (gnu-diff row `["--fB"]`, golden case `date-unknown-long`). |
| `test_invalid_short_option` | upstream asserts clap's `unexpected argument '-w'`; the reference prints `invalid option -- 'w'` (gnu-diff row `["-w"]`, golden case `date-unknown-short`). |
| `test_date_for_dir_as_file` | upstream prints its own `expected file, got directory '/'`; the reference prints `/ : read error: Is a directory` (measured), which is what we print. |
| `test_date_email_multiple_aliases` | upstream accepts `--rfc-email --rfc-822 --rfc-2822` together; the reference says `multiple output formats specified` (measured; gnu-diff row `["-R","-R"]`, golden cases `date-two-formats*`). |
| `test_date_empty_tz_time` | with `TZ` set to the empty string the reference prints `Thu Jan 1 00:00:00 Universal 1970` (measured), not `UTC`; we match the reference. |
| `test_date_tz` | first row is the same empty-`TZ`/`Universal` difference; the other rows need zoneinfo names (see `test_date_tz_various_formats`). |
| `test_date_tz_abbreviation_australian_timezones` | upstream expects `… 14:53:01 AWST` to parse; the reference rejects it (`invalid date ‘2021-03-20 14:53:01 AWST’`, measured) and so do we, with the same verdict. |
| `test_date_tz_abbreviation_with_day_of_week` | upstream expects `Sat 20 Mar 2021 14:53:01 AWST` to parse; the reference rejects it (measured). Both the weekday/month names and `AWST` are involved. |
| `test_date_format_modifier_huge_width_fails_without_abort` | upstream expects exit 1 for `+%18446744073709551615c`; the reference exits 0 and prints the padded field (measured, output redirected to `/dev/null`), as do we. |
| `test_date_format_modifier_parseable_huge_width_fails_without_hanging` | same: `+%8888888888888s` exits 0 in the reference (measured); the message it asserts (`format modifier width '…' is too large for specifier`) is upstream's own and the reference never prints it. |
| `test_date_debug_basic` | `--debug` is out of scope (card §3): we refuse it. The refusal is pinned by the golden case `date-debug` and the gnu-diff row `["--debug"]`. |
| `test_date_debug_various_formats` | `--debug` out of scope (card §3). |
| `test_date_debug_midnight_warnings` | `--debug` out of scope (card §3). |
| `test_date_debug_with_multiple_inputs` | `--debug` out of scope (card §3); the `-f`/`-` multi-input half is pinned by `date-f-stdin`, `date-f-bad-line` and the pipeline suite. |
| `test_date_debug_with_flags` | `--debug` out of scope (card §3). |
| `test_date_debug_current_time` | `--debug` out of scope (card §3). |
| `test_date_resolution` | `--resolution` is not in card §2's in-scope table, so it is refused like the §3 options (NOTES.md, "Refusals"); its half that is in scope — the `%-N` resolution rewrite — is pinned by the golden case `date-fmt-resolution-N` and the unit test `resolution_rewrite`. |
| `test_date_set_permissions_error` | `-s` needs a clock API the core does not have (CONTRACT_REQUEST.md §1), so the applet refuses it; upstream asserts the OS diagnostic (`cannot set date: …`). |
| `test_date_set_hyphen_prefixed_values` | same: `--set "-1 hour"`-style values are parsed as dates (the usage errors match GNU) but the clock cannot be set. |
| `test_date_string_human` | its first row is `-d 'last monday'`: weekday names are outside the core parser's pilot (its own module doc; card §3), so we answer `Unsupported` where the reference answers a date (measured: `last monday` → 1766966400). |
| `test_date_whitespace_between_items` | needs `-d 'Jan 23 2026 1:00AM'`: month names are out of the pilot; the reference accepts it (measured). The `1:00AM` half is in the pilot and passes in `test_date_input_hhmm_ampm`. |
| `test_date_rejects_input_that_cannot_take_a_timezone` | every input needs month/weekday names or a second zone word; the reference's verdict is `invalid date` (measured for `Jan 23 6:00PM GMT-1 EST`) and ours is `not supported` — both exit 1, different wording. |
| `test_date_leap_year_arithmetic_overflow` | needs `M/D/Y` dates (`02/29/2000`), which the core's parser puts out of its pilot; the reference accepts it (measured: 951782400). The relative-year arithmetic itself is exercised by `test_date_month_subtraction_keeps_day`, which is ported and passes. |
| `test_date_embedded_timezone_conversion` | needs the `TZ="…"` prefix item, out of the core's pilot (its module doc names it); the reference accepts it (measured: `TZ="CET-1" 1970-01-01 00:00` → -3600). |
| `test_date_ignores_unrecognized_trailing_tokens` | needs `-d '8 j'`, where the reference ignores the unknown token (measured: 1767254400) and the core refuses. Upstream keeps this test `#[ignore]`d for the same reason (parse_datetime#279). |
| `test_date_military_timezone_j_variations` | needs `J`, which the core refuses; the reference treats it as a plain word and answers today's midnight (measured: `date -d J +%s` → 1767225600). Card §3 puts such forms outside the pilot. |
| `test_date_military_timezone_j_with_time` | same for `8j` (measured: the reference answers 1767254400). |
| `test_date_parenthesis_comment` | parenthesis comments are out of the core's pilot (its module doc; card §3); the reference accepts `-d '('` (measured). |
| `test_date_tz_various_formats` | asserts conversions for `TZ=America/Vancouver` and friends. The reference container has no tzdata, so the reference itself answers `+0000` there (measured with `TZ=America/New_York date +%z`); the core models POSIX-style `TZ` values, which is pinned by the golden cases `date-tz-env`, `date-tz-env-utc0`, `date-tz-env-half`. |
| `test_date_tz_with_relative_time` | same: it needs `TZ=America/Vancouver` to mean -0800. |
| `test_date_utc_vs_local` | same: it compares `-u` against `TZ=America/New_York`, which is UTC in the reference. |
| `test_date_utc_time` | same: it needs `TZ=Asia/Taipei` to mean +0800. |
| `test_date_format_x_locale_aware` | locale-dependent: `%x` under `LC_ALL=fr_FR.UTF-8`. The card §7.2 pins the C-locale format; the C half of the test is ported and passes. |
| `test_locale_month_names` | locale-dependent: `%B` in French. Month-name translation is not part of the applet (the core's strftime uses C names). |
| `test_locale_abbreviated_month_names` | locale-dependent: `%b` in French. |
| `test_locale_day_names` | locale-dependent: `%A` in French. |
| `test_locale_calendar_conversions` | locale-dependent: the Solar Hijri/Ethiopian/Thai calendars behind `fa_IR.UTF-8` and friends. |
| `test_relative_weekdays` | needs `-d 'next monday'` (weekday names, out of the pilot) and builds its expected dates with jiff's calendar. |

## Upstream bugs found (for the next round, to report upstream)

Measured against the reference, the pinned upstream differs from GNU coreutils 9.4 in these places;
the ported tests follow the reference, so the upstream tests that assert otherwise are listed above.

1. `date --rfc-3339` with no value: upstream treats it as `seconds`; the reference reports
   `option '--rfc-3339' requires an argument` (glibc's `r::` requires the value), and so do we.
2. A repeated `--rfc-email`/`--rfc-822`/`--rfc-2822`: upstream prints one date; the reference says
   `multiple output formats specified` (argmatch counts every occurrence).
3. `TZ=""`: upstream prints `UTC`; the reference prints `Universal` (glibc's name for the UTC zone
   when `TZ` is set but empty).
4. A `+FORMAT` field width that does not fit: upstream exits 1 with `format modifier width '…' is
   too large for specifier '%s'`; the reference pads and exits 0 (glibc's strftime has no such
   check). Upstream's own tests carry `#[ignore]` markers for #5-#7 below, which are the same kind
   of finding.
5. `AWST` and `Sat … AWST`: upstream parses them; the reference says `invalid date`.
6. `-d '8 j'`, `-d J`: the reference ignores an unrecognised token; upstream refuses (marked
   `#[ignore]` upstream, parse_datetime#279).
7. Bare timezone abbreviations as a whole date (`-d EST`): the reference answers "now in that zone";
   upstream refuses (marked `#[ignore]` upstream, parse_datetime#280). The ported
   `test_date_tz_abbreviation_utc_gmt` covers the forms both accept.
