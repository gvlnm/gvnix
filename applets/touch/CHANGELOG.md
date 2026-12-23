# `touch` changelog

## 0.1.3 — regression tests for the uutils CVEs (job 382, for 0.1.1)

- Golden cases for the docs/etc/cve1.md rows; no code change: gvnix 0.1.2 already
  behaved like GNU on every row.
  - CVE-2026-35360 (`File::create` with O_TRUNC after the missing check): the text case
    `cve-2026-35360-touch-existing-kept` — touching an existing non-empty file keeps its
    content (recorded from GNU). The golden can only check the outcome; the absence of
    the O_TRUNC open itself is listed for the syscall harness (cve1.md plan step 2).
  - Zellic round-1 findings (no CVE): `zellic-touch-two-months-ago` (text), with the
    clock pinned by `GVNIX_TEST_NOW` as the existing date cases do; `zellic-touch-r-dangling-link` (errors) — `-r` on a dangling link is
    GNU's "failed to get attributes of" with exit 1; `zellic-touch-dev-null` (edge,
    `skip_gnu` with the reason: the harness's libfaketime preload turns touch's
    "set to now" into an explicit instant, which a non-owner cannot set on root-owned
    /dev/null — real GNU and gvnix both exit 0).

## 0.1.2 — review round 3: a run reads its clock once

Review round 3 (job 94, tip `98ccc14`) asked for the three clock-shaped items left in
NOTES.md's "Known differences", now that `ParseCtx` has a clock (api-0.95), and for the
reading to be taken once per run as `touch.c` takes it. All four are done, the notes list is
down to the one item that is the pilot's scope verdict rather than a clock, and `cargo xtask
gnu-diff touch` reports **168 of 168 command lines identical to GNU 9.4** (the golden suites
are 34 text + 33 errors, 39 unit tests).

- **Item 1 — `@` of exactly `i64::MIN` reads as the reference does.** The core's lexer
  accumulated the magnitude of a signed number as a positive and applied the sign after, which
  loses at `i64::MIN`; api-0.94 accumulates towards the number's own sign, as GNU's
  `get_date` does. The applet pins the answer both ways: golden `touch-d-seconds-i64min`,
  recorded from GNU (`-d @-9223372036854775808 far5b` → exit 0, and the file system holds
  its clamp), and a row beside `@9223372036854775807` in
  `run::tests::a_date_the_file_system_clamps_is_written_as_the_clamp`, which compares with a
  control file set to that instant by `utimensat` alone — no constant, so no file system
  named.
  CONTRACT_REQUEST.md §1 answered; the NOTES item is gone.
- **Item 2 — a `-d` value is asked at the stage's clock.** `args::date_value_error` went
  through the parser with the epoch as its base, because `ParseCtx` had no clock; that base
  was chosen to keep relative items from overflowing spuriously, and it is wrong for the ones
  that really do overflow against a real clock. `-d` is now validated with
  `ParseCtx::now()` in the run's zone, so a date the parser refuses is reported where the
  reference reports it — before the operand count (`touch.c:428-431`) — including
  `9223372036854775807 seconds`, which overflows against any 21st-century clock and does not
  at the epoch. Golden `touch-err-date-relative-no-operand`, recorded from GNU (exit 1,
  `invalid date format ‘9223372036854775807 seconds’`, no "Try" line), and two assertions in
  `args::tests`. CONTRACT_REQUEST.md §2 answered; the NOTES item is gone.
- **Item 3 — a `-t` stamp's calendar is asked in the option loop, its year from the clock in
  the run's zone.** Only a stamp that spelled out its whole year used to reach the calendar
  check in `parse()`; a `MMDDhhmm` or `MMDDhhmmYY` stamp waited until `run()` and so answered
  `missing file operand`, or a later bad option's message, where `posixtime` says
  `invalid date format`. `Stamp::fixed_year` is gone: every form is checked in the loop with
  `Stamp::resolve(c.now(), c.tz())`, which is `posixtime`'s own sequence — `time (NULL)` and
  `localtime` for the current year (`lib/posixtm.c:71-79`), then `mktime` and its comparison
  of the fields back (`:168-208`). The year therefore comes from the zone the run reads: with
  the pinned clock, `TZ=America/New_York -t 03080230` is an ordinary half hour of 2025 (its
  year in that zone), while `-t 03090230` is that year's spring-forward hour and is refused.
  Goldens `touch-t-short-year-from-zone`, `touch-err-stamp-short-no-operand`,
  `touch-err-stamp-short-before-bad-option` and `touch-err-stamp-short-dst-gap`, all recorded
  from GNU; `args::tests` and `run::tests` carry the same rows in-process. The NOTES item is
  gone, and the zone section of NOTES records the two rows.
- **Item 4 — one reading of the clock per run.** `args::parse` reads it once
  (`ParseCtx::now()`, api-0.95) and carries it in `TouchArgs::now`; `run()` takes the base of
  a relative date, the year of a year-less stamp, and the value a `-d now` result is compared
  against to be recognised (`touch.c:366-386`) from that field, and never asks `ctx.now()` a
  second time — the reference's `main` takes `current_timespec ()` once, in the same function
  whose option loop had `posixtime` read the clock (`:310-314`), before the operand is
  counted (`:428-431`). `run::tests::one_clock_reading_for_the_check_and_the_store` asks the
  two halves apart on purpose (parse at 2020-01-02 15:30 UTC, `RunCtx` at 2026) and requires
  the year-less stamp, the `+5 days` and the `-d now` to land at the instant `parse()` read.
  A run with no time source is unchanged: it still asks the kernel (`SetTime::Now`,
  `touch.c:420-426`), which is what G8.1 and G8.2 pin.

## 0.1.1 — the review: "now" asked from the system, far dates reaching the file system, the run's zone

Review round 1 (job 78, tip `ecda544`) asked for three changes. Review round 2 (job 87, tip
`e06fcc2`) checked them with a differential that compares exit code, stderr and every entry's
atime and mtime to the nanosecond: **76 of 77 command lines identical to GNU 9.4** (the one
left, `-d @-9223372036854775808`, is the core's date lexer — CONTRACT_REQUEST.md §1) and
**12 of 12 as uid 65534**, and asked for one item of its own, the last below. The version
goes to 0.1.1; the three round-1 items belong to this release, not to 0.1.0.

- **Round 1, item 1 —** the times are asked for as a pair of `SetTime`
  (`Now`, `At { secs, nanos }`, `Keep`) through `AuthFs::set_times_to`, which is spec card
  §7 pitfall 1: with no `-d`/`-t`/`-r`, and with `-d now` when both times are being set,
  the system is asked for its own now (write permission is enough), while an explicit
  instant is passed as a value (ownership is needed) and a time masked out by `-a`/`-m` is
  passed as `Keep`. The `-d now` refinement re-reads the string against a clock two seconds
  off to tell "now" from an instant that happens to equal the run's clock
  (`touch.c:369-386`). Measured as another owner (uid 65534) in the reference container —
  NOTES.md — and pinned on the request side by `run::tests`, since a golden case cannot name
  a uid (`xtask`'s format has no such field; the open question is recorded in NOTES.md).
- **Round 1, item 2 —** a date is carried as seconds and nanoseconds (`gnu::Timestamp`),
  as `touch.c` carries a `struct timespec`, not as `i64` nanoseconds. Nothing outside about
  1677–2262 is refused any more: `-t 999912312359`, `-d 3000-01-01`, `-d 0001-01-01`,
  `-d @999999999999999999` and `@` of `time_t`'s own limits are read and handed to the file
  system, which is what clamps them — ext4 to 1901-12-13 20:45:52 and 2446-05-10 22:38:55,
  a file system without that limit not at all — measured row by row in NOTES.md and recorded
  from GNU as goldens (`touch-t-year-9999`, `touch-d-seconds-i64max`,
  `touch-err-date-seconds-over-i64`, …). The port of upstream's
  `test_touch_set_date_year_zero` follows: pre-epoch and far dates are created, and the
  stored value is the file system's (UPSTREAM.md 3).
- **Round 1, item 4 —** the run's zone is `ctx.tz()` (from `TZ`, `TZDIR`,
  `/etc/localtime`), `-d` goes through `gnu::parse_gnu_date_zoned`, and `-t` builds a
  `gnu::CivilTime` and asks `Tz::local_to_utc(.., None)`, which is `posixtime`'s `mktime`
  with `tm_isdst = -1` and its comparison of the fields back (`lib/posixtm.c:168-208`).
  Named zones, `TZ="…"` prefixes inside a date, a zone's own abbreviations on the ambiguous
  hour, and the refusal of a clock in a DST gap all match the reference now; the named-zone
  difference review round 1 asked to document is closed (measurements in NOTES.md, goldens
  `touch-t-ny-*`, `touch-d-tz-prefix`, `touch-err-stamp-dst-gap`). The `.60` leap second is
  kept. A stamp that names its whole year is calendar-checked in the option loop, where
  `posixtime` checks it, so `touch -t 202602301200` is `invalid date format` rather than
  `missing file operand` and rather than a later bad option's message.
- **Round 2 — the test of the far dates is the file system's, not ext4's.**
  `run::tests::a_date_the_file_system_clamps_is_written_as_the_clamp` expected the two values
  ext4 keeps (`-2147483648`, `15032385535`); those are what *ext4 stores*, not what `touch`
  does, so on tmpfs, xfs or btrfs — another user's private `/tmp`, another machine — the same
  correct applet failed. Each row now names the instant its word means (the `time_t` seconds
  and nanoseconds `utimensat` takes, the same numbers GNU 9.4's `date -u -d` gives) and
  compares two things: the request, that `run()` passes exactly that instant, and the outcome,
  that the times on the applet's file equal those of a control file in the same directory set
  to that instant by `utimensat` alone (`AuthFs::set_times_to` is that call: an applet may not
  depend on `libc`, and std's setter cannot reach these years). The request half is not a
  duplicate: on a file system that clamps, an instant a second off stores exactly what the
  right one does, so the measurement alone cannot see it — measured, with the control one
  second off: green on ext4, red on tmpfs. The `2262-04-11 23:47:16.854775807` row stays
  exact to the nanosecond, since every file system holds it, and the test is green with an
  unmutated applet on ext4 and on tmpfs (`TMPDIR=/dev/shm`). No expectation names a file
  system now (docs/12 §2 rule 5); the two upstream-test ports of far dates are unchanged.

## 0.1.0 — unreleased

- Initial implementation.
- A `-d` form outside the pilot subset is refused as `UsageError::unsupported` wherever the
  word appears, including next to `-r`: that verdict comes from the lexer and no base, clock
  or zone changes it (`args.rs`, `date_scope_error`; spec card §3). What does depend on those
  — whether the string is a date at all — keeps the reference's order and stays with `run()`
  when a reference is asked for.
- Two rows still differ from the reference and both belong to the core, asked in
  CONTRACT_REQUEST.md: `@` of exactly `i64::MIN` (the date lexer accumulates magnitudes as
  positive), and any check that needs the run's clock during argument parsing (a relative
  item that overflows only against a current clock, and the calendar of a stamp whose year is
  left out) — `ParseCtx` has no clock.
