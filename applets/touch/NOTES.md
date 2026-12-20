# `touch` notes

## G10 timing (for information; spec card §10 waives the gate)

Measured in the pinned reference container, `touch` on one 1 MiB file (hyperfine,
3 warm-up + 10 runs, the row in `benches/bench.yaml`): release static `gvnix touch`
wall 0.58 ms vs GNU 0.57 ms (x1.02, cap x1.5); peak RSS 5120 KiB vs GNU 1792 KiB
(cap 2x + 8 MiB).

## Known differences from GNU

1. An out-of-subset `-d` next to a reference that cannot be read. `touch -d 'Thu Jan 01
   12:34:00 2015' -r nosuch f` gives the reference's `failed to get attributes of 'nosuch':
   No such file or directory`; here it gives the pilot's `option '-d …' is not supported by
   gvnix yet` with the Try line, because the scope verdict comes from the lexer and does not
   depend on a base, a clock or a zone, so `parse()` answers it wherever the word appears
   (`date_scope_error`; spec card §3). A form the reference parses happily (`-d 'Thu Jan 01
   12:34:00 2015' g` exits 0) is refused here in every path — that is the pilot subset, not
   an ordering mistake; what is pinned below and by the tests is that the *instant* keeps the
   reference's order.

## Deliberate deviations (approved by Claude)

None.

## Source citations in the code comments

The comments in `src/` quote GNU's file:line throughout. Two of those numberings do not
match the release tarball of the pinned version (the unpacked reference tree, the source
of the reference container's 9.4), found while re-deriving a line for this round:

- `src/touch.c` in the tarball is 438 lines. Its option loop is `:277-331`; `-t`'s
  `posixtime` call and its `invalid date format` are `:310-314`; then, after the loop, the
  "more than one source" conflict is `:336-340`, the reference's `lstat`/`stat` and
  `failed to get attributes of` are `:342-353`, the `-d` re-read (`date_relative`, whose
  own message is `:112-114`) is `:354-388`, the obsolete `MMDDhhmm[YY]` operand is
  `:390-418`, "no time source" (`amtime_now`, else `UTIME_NOW`) is `:420-426`, `missing
  file operand` is `:428-431`, and the file loop is `:434-435`. The comments in `src/` give
  the first group as `:445-449`, `:445-452`, `:465-483` and `:531-549` — a numbering with
  over a hundred more lines in that region, from a different checkout — while `:421-426` and
  `:425` in the same comments are right for this tarball.
- `lib/posixtm.c` in the tarball holds both functions: `posixtm` at `:31-88`, where the
  "use the current year" case (`time` + `localtime`) is `:73-83`, and `posixtime` at
  `:159-208`, where `mktime` and the comparison of the fields back are `:178-197`. The
  comments say `:69-78` and `:168-208` — the same places, four lines aside. There is no
  `lib/posixtime.c` in 9.4; that file exists in newer gnulib.

Nothing behavioural follows: every claim those comments make was re-checked against the
pinned container in this round (the option-loop and post-loop order is measured, and
asserted by the goldens named in it), and the code cites them as a reading aid. A
renumbering pass is documentation-only and was not mixed into this round's behaviour
commits; if the reviewer wants it, it should be one `docs:` commit of its own.

## Open questions for review

1. The reference container runs as root, so a golden case cannot produce "another user's
   file": `xtask`'s case format has no way to name a uid, and running the case through
   `setpriv` would change who opens the file. The permission branch is therefore pinned
   twice over — the outcome by measurement (below), the request by the unit test
   `src/run.rs`'s `asked()`. Is that split acceptable, or should the case format grow a
   `uid:` field (a core/xtask change, so not this branch's)?

## Measurement log (review round 1, job 78)

Everything below was run in the pinned image `gvnix-gnu-ref:ae834803d379` (GNU coreutils
9.4) as root, dropping to uid 65534 with `setpriv --reuid 65534 --regid 65534
--clear-groups`, in `/work` — an ext4 bind-mounted from the host, the same kind of file
system the tests' scratch directory sits on (`findmnt -T "$(temp_dir())" -no FSTYPE` gives
`ext4`), which is why the clamped numbers here are the numbers the tests assert. The script
is `target/scratch/ref.sh` (session scratch, not committed). Times are read back with
`stat -c %Y` (whole seconds).

### Permissions of another owner (uid 65534)

`w` is root-owned mode 666 — writable, not ours — and `o` is root-owned mode 644:

| Command, as uid 65534 | Exit | Outcome |
|---|---|---|
| `touch w` | 0 | both times set to the system's now |
| `touch -c w` | 0 | both times set |
| `touch -d now w` | 0 | both times set (`touch.c:369-386` treats `-d now` as absent) |
| `touch -a w` | 1 | `touch: setting times of 'w': Operation not permitted` |
| `touch -m w` | 1 | the same |
| `touch -a -d now w` | 1 | the same (the mask disables that refinement) |
| `touch -d 2000-01-01 w` | 1 | the same |
| `touch o` | 1 | `touch: o: Permission denied` — from the create-open, not from the times |

So the answer turns on the pair asked for: "now" needs write permission, an explicit instant
needs ownership. The observable difference between the two requests is invisible to a test
that owns every file it makes, which is why the unit test asserts the request.

The obsolete form's `date_set` condition, with `_POSIX2_VERSION=199209` (as root):

| Command | Exit | Outcome |
|---|---|---|
| `touch -d now 01011200 f1` | 0 | the obsolete warning is printed and `01011200` is **not** created — the `-d now` refinement clears `date_set`, so the first operand is still taken as a date |
| `touch -d @1767225600 01011200 f2` | 0 | no warning, and `01011200` **is** created as a file — a date that only names an instant leaves `date_set` set |
| `touch 01011200 f3` | 0 | the obsolete warning, `01011200` not created |

### Dates the file system clamps (`TZ=UTC`)

Each row is a fresh file. ext4 keeps seconds in 32 bits, so the two clamps are
-2147483648 (1901-12-13 20:45:52 UTC) and 15032385535 (2446-05-10 22:38:55 UTC).

| Command | Exit | `%Y` |
|---|---|---|
| `-t 999912312359` | 0 | 15032385535 |
| `-t 999912312359.60` | 0 | 15032385535 |
| `-t 000001010000` (the year 0) | 0 | -2147483648 |
| `-t 1999912312359` (five-digit year) | 1 | `invalid date format ‘1999912312359’` |
| `-d 3000-01-01` | 0 | 15032385535 |
| `-d 275760-09-13` | 0 | 15032385535 |
| `-d 0001-01-01` | 0 | -2147483648 |
| `-d @999999999999999999` | 0 | 15032385535 |
| `-d @-999999999999999999` | 0 | -2147483648 |
| `-d '@9223372036854775807'` | 0 | 15032385535 |
| `-d '@-9223372036854775808'` | 0 | -2147483648 |
| `-d '2262-04-11 23:47:16.854775807'` | 0 | 9223372036, with `.854775807` kept: the last instant i64 nanoseconds can name, stored exactly |
| `-d '@99999999999999999999'` | 1 | `invalid date format` |
| `-d '@-99999999999999999999'` | 1 | `invalid date format` |
| `-d '99999999999999999999999 days'` | 1 | `invalid date format` |
| `-d '9223372036854775807 seconds'` | 1 | `invalid date format` (against this clock) |

Nothing here is a range the reference imposes: it reads every one of those dates and passes
`time_t` seconds to `utimensat`; only the file system clamps. The applet follows it for
every row. `@-9223372036854775808` used to be refused here: the core's lexer accumulated a
number's digits as a positive magnitude, so that one magnitude never reached the `@` branch
(`crates/gvnix-applet-api/src/gnu/date.rs:520-534` as it was then). api-0.94 accumulates
with the sign, as GNU's lexer does; golden `touch-d-seconds-i64min` and the row of
`a_date_the_file_system_clamps_is_written_as_the_clamp` pin the answer.

### The run's zone (`TZ`, api-0.92)

Review round 1 asked for a known difference here — named zones, and `TZ="…"` inside a `-d`
string, which the core could not read. **It no longer exists.** api-0.92 gave the stage a
zone (`RunCtx::tz()`, `ParseCtx::tz()`, read from `TZ`, `TZDIR` and `/etc/localtime` as
glibc reads them) and the full parser a zone argument (`parse_gnu_date_zoned`), so the
applet has no zone code of its own: `run()` passes `ctx.tz()` to every date and stamp,
and `-t` goes through `Tz::local_to_utc`, which is `posixtime`'s `mktime` and its
comparison of the fields back (`lib/posixtm.c:168-208`). An unset `TZ` reads
`/etc/localtime`, as GNU's does.

Measured with the pinned zone files as `TZDIR` (`target/scratch/tzmeas2.sh`; the same
29 files are `TZDIR` in the golden and differential runs, and the container mounts them at
`/usr/share/zoneinfo`). `%Y` is `stat -c %Y` of a fresh file. Every line of that table is
asserted by `src/run.rs`'s `the_run_s_zone_reads_the_stamp_and_the_date`, and the exit
statuses by goldens `touch-t-ny-*`, `touch-t-kolkata-*`, `touch-d-abbr-est`,
`touch-d-tz-prefix`, `touch-err-stamp-dst-gap`, `touch-err-date-dst-gap`.

| `TZ` | Command | Exit | `%Y` (what the wall clock means) |
|---|---|---|---|
| `America/New_York` | `-t 202607011200` | 0 | 1782921600 — 12:00 EDT (−04:00) |
| `America/New_York` | `-t 202601151200` | 0 | 1768496400 — 12:00 EST (−05:00), the same clock half a year earlier |
| `America/New_York` | `-t 202607011200.30` | 0 | 1782921630 |
| `America/New_York` | `-t 202603080230` | 1 | `invalid date format` — 02:30 does not exist: the clocks jump from 02:00 to 03:00 |
| `America/New_York` | `-d '2026-03-08 02:30'` | 1 | the same refusal through the parser |
| `America/New_York` | `-t 202611010130` | 0 | 1793511000 — 01:30 occurs twice that day; `tm_isdst = -1` takes the first, the daylight one |
| `America/New_York` | `-d '2026-11-01 01:30 EST'` | 0 | 1793514600 — the zone's own abbreviations say which of the two |
| `America/New_York` | `-d '2026-11-01 01:30 EDT'` | 0 | 1793511000 |
| `America/New_York` | `-d '2026-11-01 01:30 EDTT'` | 1 | `invalid date format` — not one of this zone's names |
| `America/New_York` | `-d '2026-07-01 12:00 -0500'` | 0 | 1782925200 — a written offset beats the run's zone |
| `America/New_York` | `-d '2026-07-01 12:00 UTC'` | 0 | 1782907200 |
| *(unset)* | `-d 'TZ="Asia/Kolkata" 2026-01-02 09:00'` | 0 | 1767324600 — a zone inside the date (+05:30) |
| *(unset)* | `-d 'TZ="America/New_York" 2026-07-01 12:00'` | 0 | 1782921600 |
| *(unset)* | `-d 'TZ="Nowhere/Nope" 2026-01-02 09:00'` | 0 | 1767344400 — no such zone file: UTC, glibc's fallback |
| `Asia/Kolkata` | `-t 202607011200`, `-t 202601151200` | 0 | 1782887400, 1768458600 — +05:30 all year, no DST rule anywhere |
| `Asia/Kolkata` | `-d '2026-01-02 09:00'` | 0 | 1767324600 |
| `Asia/Nowhere` | `-t 202607011200` | 0 | 1782907200 — 12:00 UTC: glibc names the zone after the last component and keeps UTC |
| `EST5EDT` | `-t 202607011200` | 0 | 1782921600 — 12:00 −04:00: a DST name without rules takes `posixrules`, which the pinned `TZDIR` carries |

Two of those are the same wall clock landing on different instants (`-t 202607011200`:
1782921600 in New York, 1782887400 in Kolkata), which is the point of the row pair: the
zone is the run's, not the applet's. The gap rows are the review's `-t 202603080230`:
posixtime's `mktime` finds no such local time, and its comparison of the fields back turns
that into the reference's ordinary `invalid date format` — the applet asks the same
question, in the same place (the option loop) for a stamp of any of the three year forms; a
year-less one takes its year from the stage's clock *as that zone reads it*
(`lib/posixtm.c:71-79`, api-0.95), which is why the pinned clock below makes `-t 03080230`
in New York an ordinary half hour (its year is 2025 there) and `-t 03090230` the refused
spring-forward hour of that year. The two rows are goldens `touch-t-short-year-from-zone`
and `touch-err-stamp-short-dst-gap`.

### One clock per run (api-0.95)

`args::parse` reads the clock once (`ParseCtx::now()`) and carries it in `TouchArgs::now`;
`run()` takes the base of a relative `-d`, the year of a year-less `-t` and the value `-d
now` is recognised against from that field and never reads a clock of its own. The reference
has one reading for the same questions, in one `main`: the option loop's `-t` answers
`posixtime`, which takes the current year from `time (NULL)` (`touch.c:310-314`,
`lib/posixtm.c:71-79`), and the `-d` branch a few lines later takes
`struct timespec now = current_timespec ()` and uses that value both as the base of
`date_relative` and as the value a result is compared against to decide whether the string
was `now` (`touch.c:366-386`) — before the operand is counted (`:428-431`) and before any
file is touched. Read twice, a run crossing a second's edge between the check and the store
could refuse one instant and write another, or turn `-d now` into an explicit date that
merely named the previous second.

What is *not* taken from it is the "now" of a run with no time source: the reference sets
`amtime_now` / `UTIME_NOW` and lets the kernel supply the time (`touch.c:420-426`; card §7
pitfall 1, `run::Val::Now`, measured above under "permissions of another owner").

The core makes this trivial for a real run — `applet.main` wraps the parse half in
`ClockScope::set(ctx.now())` (`crates/gvnix-applet-api/src/registry.rs:472-487`) — and an
in-process test that calls `args::parse` directly pins the same instant with `GVNIX_TEST_NOW`.
`run::tests::one_clock_reading_for_the_check_and_the_store` asks the two halves apart on
purpose (parse at 2020-01-02 15:30 UTC, `RunCtx` at 2026) and requires the stored times to
come from the parse side, for a year-less stamp, a relative date and `-d now` alike.
