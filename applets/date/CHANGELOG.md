# `date` changelog

## 0.1.1 — the run's zone is read, not guessed (api-0.92)

`TZ=America/New_York date` printed UTC times. That was the pilot's fixed-offset `Tz`, which the
core replaced in api-0.92 (`docs/CHANGELOG.md`, 04 §Helpers' `Tz` and `parse_gnu_date` rows).
This release reads the zone through that.

- **The zone** (`run.rs::zone`) is `ctx.tz()` (`crates/gvnix-applet-api/src/ctx.rs:503`), which
  reads `TZ`, `TZDIR` and `/etc/localtime` as glibc 2.39 does — zone files, POSIX strings with
  DST rules, glibc's fallbacks for an unusable name — and `-u` stays `Tz::utc()` (date.c:484-490
  `TZ=UTC0`). So the same instant is `2026-07-01 08:00:00 -0400 EDT` in New York in July and
  `2026-01-15 07:00:00 -0500 EST` in January (goldens `date-tz-ny-july`, `date-tz-ny-january`),
  half-hour and unusual zones print their own offsets and abbreviations (`date-tz-kolkata`,
  `date-tz-lord-howe-dst`, `date-tz-dublin-winter`/`-summer`), a POSIX string works without any
  file (`date-tz-posix-string-summer`/`-winter`), and a name with no zone file keeps glibc's
  answer, offset 0 with the last component as the abbreviation (`date-tz-name-nowhere`).
- **Every date string is read in that zone**: `-d`/`--date`, each `-f` line and the `-s` string go
  through `gnu::parse_gnu_date_zoned` (`crates/gvnix-applet-api/src/gnu/date.rs:223`), and
  `args.rs::parse` asks the same function for its out-of-scope check — with the run's zone, so a
  `TZ="…"` prefix is no longer answered `not supported by gvnix yet`: it names the zone the rest of
  the string is read in (`date-d-tz-prefix-kolkata`, and the same prefix over a `TZ` in the
  environment in `date-d-tz-prefix-overrides-run-zone`), an unquoted `TZ=` word is not a prefix at
  all and stays GNU's `invalid date` (a gnu-diff row, and unit-tested), an unsupported
  form behind a prefix is still refused (`date-d-tz-prefix-out-of-pilot`), and `-s` with a prefix
  is refused for its *clock* effect only (`date-refused-set-tz-prefix`).
- **A DST gap and a repeated hour are the reference's.** `parse_gnu_date_zoned` carries GNU's
  `mktime_ok` (`lib/parse-datetime.y:2260-2280`): `TZ=America/New_York date -d '2026-03-08
  02:30'` is `invalid date`, `2026-11-01 01:30` resolves to the daylight side unless the string
  names a side, and `2026-01-15 12:00 EDT` is `invalid date` in the local zone's summer. Same
  through `-f` (`date-f-tz-gap-lines`: the bad line is reported, the good line prints) and across
  a transition for a relative day (`date-d-tz-relative-tomorrow`).
- **`in_range` uses the offset at that instant** (`Tz::offset_at`, `gnu/tz.rs:131`) rather than a
  single offset for the zone, so a zone with DST moves the `time '…' is out of range` boundary at
  each of its transitions.
- **The POSIX operand** `MMDDhhmm[[CC]YY][.ss]` builds a `gnu::CivilTime` and converts it with
  `Tz::local_to_utc(t, None)` (`gnu/tz.rs:159`) — GNU's `mktime` with `tm_isdst = -1`, which is
  what lib/posixtm.c:180-205 rejects when the fields do not read back — so `TZ=America/New_York
  date 0308023026` is `invalid date` (golden `date-posix-operand-gap-ny`). The `.60` leap-second
  rule and the current-year rule are unchanged.
- **Tests.** 230 golden text cases (22 new, every one recorded from the reference with
  `env: { TZ: … }` against the pinned `vendor/tzdata/2026f`, which the reference container is
  given as `/usr/share/zoneinfo`), 40 errors cases (38 → 40: `TZ="UTC" 2020-01-01` leaves the
  refused list because api-0.92 moved it in scope, and two cases now show that `-s` and the POSIX
  operand are refused only for their clock effect), a 204-row differential matrix (181 → 204)
  identical in all 204 rows, and 48 unit tests (46 → 48) that read the same strings through
  `ctx.tz()` with `TZDIR` pinned. Line coverage 96.5 %.
- **Two artifacts of the test runner are recorded as measurements, not as goldens.** The reference
  runs under libfaketime; with `TZ=America/New_York`, `date -u` answers
  `2026-01-15 07:00:00 -0500 EST` there and `2026-01-15 12:00:00 +0000 UTC` in the same image
  without `LD_PRELOAD`, and its first `mktime` answers the *standard* side of a repeated hour
  under faketime where glibc (and we) answer the daylight side. Pinning either would be pinning
  the runner. NOTES.md names both, and the pairs are pinned by unit tests instead.
- **Records**: NOTES.md's deviation 6 ("a zone name in `TZ` is not resolved") and
  CONTRACT_REQUEST.md §2 close with api-0.92; the `TZ="…"` prefix is off the out-of-pilot list in
  USAGE.md and NOTES.md. A new core gap is asked in CONTRACT_REQUEST.md §3: api-0.92's
  `gnu/tz.rs`/`tzfile.rs` do not build for the three cross targets gate G1 checks, which makes
  every applet gate red until the core answers it.

## 0.1.0 — unreleased

- First implementation (M5). Prints an instant the way GNU coreutils 9.4's `date` does, through
  the core's own GNU code: `gnu::parse_gnu_date` for `-d`/`-f`/`-s` strings and
  `gnu::format_gnu_time` for every `+FORMAT` (spec card §2, 04 §Helpers). The applet adds GNU's
  command line — `argmatch` for `-I[FMT]` and `--rfc-3339=FMT` (the two `time_spec` tables, so
  `-Imin` is `minutes` while `--rfc-3339=min` is invalid and the "Valid arguments are:" list comes
  out in the table's order), the mutual-exclusion and operand checks in date.c's order, the
  second usage line's `[MMDDhhmm[[CC]YY][.ss]]` operand, `adjust_resolution`'s `%-N` rewrite, and
  the `struct tm` range check that produces `time ‘…’ is out of range`.
- Options are declared in GNU's `long_options` order so the core's option check gives glibc's
  messages and ambiguity lists: `invalid option -- 'q'`, `unrecognized option`, `option requires
  an argument`, `option '--debug' doesn't allow an argument`, and `multiple output formats
  specified` without a `Try` line, as GNU's plain `error (EXIT_FAILURE, 0, …)` is. Usage errors
  exit 1 (`USAGE_EXIT`), because date.c's are `usage (EXIT_FAILURE)`. `-u` is a countable flag
  (a repeated `-u` is valid); `-I`'s value is inline only (`INLINE_SHORT_VALUES`, api-0.45).
- `--help` prints GNU 9.4's own help text byte for byte, recorded from the reference; `--version`
  names gvnix, as every other applet does.
- `-f` streams: one line read, parsed, printed and passed on before the next (date.c's
  `batch_convert`), with a bad line reported in position and the run ending at status 1; `-f -`
  is the stage input and GNU's name for it in diagnostics. `-r` reads the mtime through the
  policy filesystem. Writing stops when the next stage stops reading.
- A `+FORMAT` that is not valid UTF-8 is carried through a Private Use Area mapping and back, so
  no byte is lost or replaced (04 §7): `date -u +%<FF>` prints `%\377`, and a field width counts
  a multi-byte literal's bytes, as the reference's does.
- Schema `coreutils.date@1` (`time`, `text`, both always present, card §4); one row per printed
  date, and the applet's `TextFormatter` writes the row's own `text`, so text and structured
  modes cannot drift. `time` is `null` only for an instant outside what nanoseconds can count
  (`-d @99999999999999`), with its text still printed. Plan lowering `opaque`; actions exactly
  the card's §5 four rows (`date.read` Read; `date.set_clock` Admin on `clock`).
- Refused, each with the reason and a measurement in NOTES.md: `-s`/`--set` and the POSIX operand
  do not set the clock (the core has no clock API; CONTRACT_REQUEST.md §1), `--debug` (card §3),
  `--resolution` (not in card §2), and the `-d`/`-s` strings outside the parser's pilot (month and
  weekday names, `M/D/Y`, `TZ="…"` prefixes, comments, `J`, unknown trailing tokens) as
  `UsageError::unsupported`, which is what 04:342 asks.
- Reuses no vendored upstream code: the parser, formatter and zone model are the core's, and
  upstream's own `src/uu/date` re-implements them (UPSTREAM.md records the decision per function).
  What was taken from upstream is its tables of format strings, cross-checked against GNU.
- Tests: 95 golden text cases, 38 errors cases, 24 structured cases (sql/select/routing/error
  records), 11 pipeline cases (middle stage, early close, bounded memory, cancellation, panic
  isolation), the 166 generated edge cases, and a 174-row GNU differential matrix that is
  identical to the reference in all 174 — every option alone and combined, both `FMT` tables with
  their `argmatch` prefixes, the strftime directive/flag/width table, the `struct tm` boundaries,
  the option-syntax errors and `--help`. 116 of upstream's 161 `test_date.rs` tests are ported
  (115 run here; one is macOS-only), the other 45 listed with their reason. 46 unit tests.

### Review round 1 (follow-up 1)

The review found no defect in the behaviour; its own differential
(a differential script, 141 cases against the host's GNU 9.4 with the host's
tzdata) ends at `141 cases, 11 differ`, all 11 already documented. What this round changed:

- Merged `origin/main` for **api-0.61**, which answers NOTES.md open question 6: the core's
  ambiguity list now leaves out aliases of the first match, as glibc does. The four prefix rows
  `--r`, `--rf`, `--rfc`, `--rfc-` are in the matrix (178 rows, all identical); the row that had
  been removed for that difference is gone from the file with the note that says why.
- `tests/tools/gref` had no `trap`: an interrupted run left its directory, and one held a 2 GiB
  `out` (`/tmp/gref.s9Gwwr`). It now traps `EXIT` (removes the directory) and `INT`/`TERM`/`HUP`
  (exits 130), and the container's run.sh sets `ulimit -f` to cap what one run may write.
- The session's `/tmp` scratch (46 entries) was checked one by one and removed; from this round on
  scratch lives under `target/scratch/` or in a `mktemp -d` the same command removes.
- NOTES.md records the review's answers to all six open questions, marks item 7 fixed by api-0.61,
  and names the review's own differential; PR.md gained its "Review round 1" section and names the
  real base (branch from main at `6fa7095`, api-0.60 + 23, now on api-0.61).
