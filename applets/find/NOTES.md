# `find` notes

## Known differences from GNU

1. Warnings that GNU prints only when stdin is a terminal (`-maxdepth` after a test,
   `-name` with a `/`) are not printed. Warnings GNU always prints (`-printf` unknown
   directives and escapes, `-perm /000`) are.
2. GNU quotes unusual characters in names when stdout is a terminal; gvnix prints them
   as they are everywhere (as GNU does into a pipe or a file). `-ls` quotes as GNU does.
3. `-exec … {} +` batches up to 128 KiB of arguments per command (GNU: from `ARG_MAX`):
   more commands on a huge tree, the same output.
4. The children of `-exec` read from the null device (GNU: find's own stdin).
5. Regular expressions are translated to the `regex` crate: back-references (`\1`) are
   refused ("not supported by gvnix"); the dialect names `ed`, `sed`, `grep`,
   `posix-minimal-basic` use POSIX basic syntax and the awk and egrep names POSIX
   extended syntax, as close as GNU's variants (which differ in corner cases).
6. GNU sorts the entries of a directory with more than 10 000 of them by inode number
   on some file systems (fts); gvnix keeps `readdir` order.
7. Usage messages are text: a non-UTF-8 argument in one (`unknown predicate `-p\xff'`)
   shows U+FFFD where GNU writes the raw byte. Warnings about `-printf` formats keep the
   raw bytes.
8. `-newerXt DATE` uses the core date parser (`gnu::parse_gnu_date_zoned`, api-0.92), which
   has no month or weekday names and no `M/D/Y` yet (`jan 01, 2000`): such a date is refused
   with "not supported by gvnix yet" (GNU accepts it). Core work, not find's. The zone the
   string is read in is not one of those gaps: 0.2.3 passes the run's zone, so a zone name
   in `TZ`, `TZDIR` and `/etc/localtime` and a `TZ="…"` prefix are both read (goldens
   `find-newermt-tz-*`).
9. The only zones a test can name are the ones in `vendor/tzdata/2026f`: `UTC`, `Etc/UTC`,
   `Etc/GMT+5`, `Etc/GMT-14`, `GMT`, `posixrules`, `EST5EDT`, `CET`, `Asia/Kolkata`,
   `Asia/Kathmandu`, `Asia/Tehran`, `Asia/Tokyo`, `America/New_York`, `America/Los_Angeles`,
   `America/St_Johns`, `America/Sao_Paulo`, `America/Santiago`, `Europe/London`,
   `Europe/Dublin`, `Europe/Berlin`, `Europe/Moscow`, `Europe/Lisbon`, `Africa/Casablanca`,
   `Australia/Sydney`, `Australia/Lord_Howe`, `Pacific/Apia`, `Pacific/Chatham`,
   `Pacific/Kiritimati`, `Antarctica/Troll`. Both sides of every golden and gnu-diff run get
   that one tree (`TZDIR` for gvnix, `/usr/share/zoneinfo` in the container), so
   `env: { TZ: "America/New_York" }` names the same zone on both. A name with no file there is
   not an error: it is glibc's fallback, which answers offset 0 with the first three characters
   as the abbreviation (`TZ=Asia/Beirut` prints `Asia`) — so a case in a zone off this list
   quietly tests the fallback instead of a zone. Rule strings need no file
   (`EST5EDT,M3.2.0,M11.1.0`, `<+0530>-5:30`), and they work in a `TZ="..."` prefix too.
10. `-daystart` measures from the end of today, and today's start is `now` minus its own
   local time of day: findutils 4.9 opens `cur_day_start` at `start_time - DAYSECS`
   (`find/util.c:1025-1027`), and the flag adds `DAYSECS` back, zeroes `tv_nsec` and
   subtracts `localtime(now)`'s `tm_hour*3600 + tm_min*60 + tm_sec`
   (`find/parser.c:851-871`, `parse_daystart`). That is an offset subtraction and nothing
   else: the offset is the one in effect at `now`, not the file's and not the one at the
   midnight it names, and there is no `mktime` in it. Two days show what a fixed offset
   gets wrong. New York's 2026-11-01: today starts at 2026-11-01T05:00Z, following the flag
   of a `now` that is already on standard time, where that day's wall-clock midnight was at
   04:00Z. Santiago's 2026-09-06 begins inside a gap (the clock jumps 23:59:59 -04 ->
   01:00 -03 at 04:00Z, so its 00:00 never appears): today starts at 03:00Z, the midnight
   read with the -0300 in effect at `now`. Neither day has the midnight its clock names,
   because `localtime` never looks for one; that is why we ask `Tz::offset_at` for `now`
   alone and subtract. Goldens `find-daystart-tz-change` and `find-daystart-tz-midnight-gap`,
   whose `GVNIX_TEST_NOW` names those days.

## Deliberate deviations (approved by Claude)

- Out of scope (spec card §3), refused with `UsageError::unsupported`: `-ok`, `-okdir`,
  `-fstype`, `-context`, `-printf %Z` and `%F`, `-D`, `-help`/`-version` as primaries
  (`--help`/`--version` work).
- Time tests follow what GNU 4.9 does, measured with pinned times (not its manual): for
  days, `n` is age in [n, n+1) days, `+n` older than n+1 days, `-n` newer than n days plus
  one second; for minutes, `n` is (n-1, n] minutes, `+n` older than n, `-n` newer than n.
  `-daystart` measures from the end of today (item 10: which instant that is — `now` minus
  its local time of day, an offset subtraction with the offset `localtime(now)` reports,
  `find/parser.c:851-871`).
- `%As`, `%Cs` and `%Ts` print the seconds field of the file's own time. GNU asks its
  `strftime` for `%s`, which rebuilds the instant by `mktime` from the broken-down local
  time it was handed; where that local time is not unique, the answer is a different
  instant. Measured against the pinned findutils 4.9.0 (`TZ=Europe/Moscow`,
  `TZDIR=vendor/tzdata/2026f`) on a file whose atime and mtime are 1414270800 —
  2014-10-26 01:00 MSK, the first of the two 01:00s of the day that zone moved from +0400
  to +0300: `localtime` prints the same wall clock for both — GNU gives 1414274400, an
  hour later, and gvnix gives 1414270800. The 0.2.3 review's differential over nine zones
  found 14 of those values in all, at repeated local times and at ones the zone names only
  through its LMT, and one file whose `%As` and `%Ts` disagree although both times are the
  same second — glibc's internal state carries from one conversion to the next, so GNU's
  answer is not a function of the file. gvnix prints the true seconds and does not imitate
  that.
- `-newerXY` with `B` is refused as GNU 4.9 refuses it on Linux ("This system does not
  provide a way to find the birth time of a file."), although gvnix can read birth times
  (the `btime` field has them): scripts behave the same on both.

## Open questions for review

None.
