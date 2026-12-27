# `find` changelog

## 0.2.7 — one separator in a path on Windows

- On Windows, a path that is written with `\` goes on with `\` (`C:\a\b`); it was a mix (`C:\a/b`).
- `-path` and `-regex` see `/` alone between the parts of a path there, as before; `-name` and
  `-execdir` know both.
- No change on Linux and macOS.

## 0.2.6 — more tests on Windows

- `mode`, `inode` and `nlink` (`-perm`, `-inum`, `-links`, `--sql`) have values on Windows too.
- `owner` is `platforms = UNIX`: Windows has no value for it.

## 0.2.5 — a batch command that cannot start fails `find`

- **`-exec … +` / `-execdir … +` whose command cannot start (not found, not executable)
  makes `find` exit 1**, as GNU does: findutils' child reports the failed `execvp` and exits
  127, and a batch that exits non-zero is find's status (`find/exec.c`, `launch`). 0.2.4
  printed the same message but exited 0. `-exec … ;` is unchanged: only false, status 0, as in
  GNU. Found 2026-12-21 writing docs/guides/16; golden `find-exec-plus-missing`.

## 0.2.4 — nanoseconds in `%TX`, and `-ls`'s own cutoff

The 0.2.3 review's differential (nine zones, 3.2 M time values) found two differences older
than that round but visible only in its output, and one write-up that cites code findutils
4.9 does not have. The zone work itself is unchanged.

- **`%AX`/`%CX`/`%TX` carry the file's nanoseconds.** findutils' `format_date`
  (`find/print.c:641-650`) sets `need_ns_suffix` for `S`, `T`, `X` and `@` and nothing
  else, and `do_time_format` (`find/print.c:512-558`) splices `.nnnnnnnnn0` in after the
  seconds digits of the `strftime` result. `time_text` had `S`, `T`, `@` and `+` but not
  `X`, so GNU's `05:43:35.6760398470` came out as `05:43:35`: every `%AX`/`%CX`/`%TX` of
  every file differed (75021 values in the review's run). Nothing else asks for the
  fraction, and the directive, not the `A`/`C`/`T` prefix, is what decides: `%AY %Am %Ad
  %AH %AM %Ak %AZ %Ae` are unchanged, and `%AS %AT %AX %A@ %A+` all carry it. Probed
  against the reference over `%AY %Am %Ad %AH %AM %AS %AT %AX %A@ %A+ %Ak %AZ %Ae %TY
  %TS %TX` on files whose times carry 987654321 and 123456789 ns: identical on both sides.
- **`-ls` and `-fls` use findutils' recent/old cutoff, not coreutils `ls`'s.**
  `lib/listfile.c:352-356` prints `%b %e %H:%M` when `now - 6*30*24*3600 <= mtime <=
  now + 60*60` and `%b %e  %Y` outside it. `printf.rs` used coreutils ls's six months
  (`31556952/2` ≈ 182.6 days) and put `now` at the top of the range: a file 181 days old
  got a clock where GNU writes the year, and a file half an hour in the future the year
  where GNU writes a clock. That is 1163 of the review's 229632 `-ls` lines: 969 files
  between 180 and 182.6 days old, 194 up to an hour in the future.
- **Owner and group names come from the core's test hooks** (`RunCtx::passwd_by_uid`,
  `group_by_gid`, `crates/gvnix-applet-api/src/ctx.rs:649,672`) rather than `ctx.sys()`, as
  in `applets/stat/src/run.rs:181`; only the first pair answers a `GVNIX_TEST_PASSWD`/
  `GVNIX_TEST_GROUP` fake, so `-ls`, `-fls`, `%u %g` and `-nouser`/`-nogroup` can be
  compared against the reference, which names its own accounts. Nothing changes without
  those variables set.
- **The `-daystart` write-up now describes findutils 4.9** (`parse_daystart`,
  `find/parser.c:851-871`, on the `cur_day_start` that `find/util.c:1025-1027` opens at
  `start_time - DAYSECS`): it adds `DAYSECS` back, zeroes `tv_nsec` and subtracts
  `localtime(now)`'s time of day — an offset subtraction with the offset in effect at
  `now`, with no `start_of_today`, no `gettime` and no `mktime` in it. `run.rs`, NOTES item
  10 and this file's own 0.2.3 entry named those three; the code they described is the code
  that was already there, and it is right.
- **`%As`, `%Cs`, `%Ts` at a repeated or LMT local time stay a measured deviation**, approved
  in the review and not imitated: GNU's `strftime` rebuilds the instant with `mktime` and
  answers another one there. NOTES carries both sides' numbers.
- Tests: two goldens recorded from GNU. `find-printf-times-ns` prints `%TX %AX %T@ %A@ %TS` in
  `America/New_York` over files whose nanoseconds the case sets with `-exec touch -d @…`
  inside the run, because a case's `mtime:` names whole seconds only
  (`xtask/src/platform.rs:126` passes `tv_nsec` 0). `find-ls-recent-cutoff` pins the clock
  with `GVNIX_TEST_NOW=2026-07-01T12:00:00Z` in the same zone and has files 179/181/183
  days old and 30 min/2 h ahead; its lines are pinned in a `stdout_regex` with ` *\d+` at
  the inode, the one column a fresh run cannot share and whose right-aligned field is wider
  on a host whose inodes are shorter, and `pwd`/`grp` give gvnix the container's accounts. Unit: `ns_suffix_follows_seconds_on_s_t_x_and_at` and
  `ls_time_column_uses_findutils_cutoff` (clippy's `non_snake_case` rules out the
  capitalised spelling the review wrote). The suite is 146 goldens; gnu-diff stays 174/174.

## 0.2.3 — the run's zone is read, not guessed (api-0.92)

`TZ=America/New_York find . -printf '%TH:%TM %Tz\n'` printed UTC times, and so did every
machine whose `/etc/localtime` is not UTC. The zone was taken through `Tz::parse`, the
pilot's fixed-offset subset, which answers nothing for a zone name. The core reads zones as
glibc 2.39 does since api-0.92 (`docs/CHANGELOG.md`, 04 §Helpers' `Tz` and
`parse_gnu_date` rows); this release uses that. Nothing else is redesigned.

- **The zone** is `ParseCtx::tz()` (`crates/gvnix-applet-api/src/ctx.rs:65`), stored in
  `FindArgs::tz` and used by the run: `TZ` and `TZDIR` read as glibc reads them — zone
  files, POSIX strings with DST rules, `/etc/localtime` when `TZ` is unset, glibc's
  fallbacks for an unusable name. `-printf`/`-fprintf`/`-ls` time directives
  (`%t`, `%c`, `%TY-%Tm-%Td %TH:%TM:%TS %Tz %TZ`) then carry the offset and abbreviation
  in effect at each instant, through `gnu::format_gnu_time`.
- **`-newerXY t STRING` is parsed by `gnu::parse_gnu_date_zoned(s, now, tz)`** (as GNU's
  `parse_datetime` with the local zone), and `parse()`'s out-of-scope check asks the same
  function with the same zone: a time is resolved by the run's zone, a `TZ="…"` prefix is
  read instead of answered `not supported by gvnix yet`, and a time in a DST gap is the
  reference's `I cannot figure out how to interpret …`.
- **`-daystart` measures from the local start of today, at the offset in effect at the
  instant it measures**: the date `localtime(now)` names, and its midnight in the zone
  `localtime` answered with — `Tz::offset_at(now)` (`gnu/tz.rs:246`). (0.2.4 corrected what
  it said about findutils there: 4.9's `parse_daystart` is that same offset subtraction, not
  a `start_of_today`/`mktime` resolution with `now`'s DST flag as a hint.) The old code
  used one fixed offset (`Tz::offset_secs`) for every instant, and the pilot read no zone at
  all. Goldens `find-daystart-tz-new-york` (a winter day), `-tz-change` (the day of a change:
  New York's 2026-11-01, where the start of today carries `now`'s flag) and
  `-tz-midnight-gap` (Santiago, a day that begins inside a gap — 00:00 local never appears on
  that day's clock).
- Tests: 11 golden cases with `env: { TZ: … }` (`find-printf-tz-new-york`, `-kolkata`,
  `-lord-howe`, `find-printf-time-new-york`, `find-newermt-tz-new-york`,
  `-prefix-utc`, `-prefix-ny`, `-gap-ny`, `find-daystart-tz-new-york`, `-change`,
  `-midnight-gap`) and 13 gnu-diff rows, every expectation recorded from GNU with
  `TZDIR=vendor/tzdata/2026f` on both sides.

## 0.2.2 — fewer allocations per entry; lint fix

- The name an entry is asked by through its directory's handle is borrowed from its path
  (`platform::os_ref`), not copied for each call.
- `lstat`/`stat_follow` cache without `unreachable!` (0.2.0 and 0.2.1 failed
  `lint-applet`'s forbidden-API check, so main's CI was red at api-0.73 and api-0.74).
- User instructions, `find tree-200k -type f --select path,size`: 1.60 G → 1.20 G
  (with api-0.75's core changes; GNU `find -printf` 0.52 G).

## 0.2.1 — `-execdir` by descriptor (api-0.74)

- `-execdir` (both `;` and `+`) starts its command in the entry's directory by the open
  handle of the walk (`RunCtx::spawn_external_at`: `fchdir` in the child), as GNU does.
  By path, the `chdir` into a directory deeper than `PATH_MAX` failed with "File name too
  long", and a directory renamed or swapped since it was listed could redirect the
  command. Start points still run in their parent by path, as GNU's do.

## 0.2.0 — the walk goes by directory handle (api-0.73)

- Below a start point every stat, listing, descent, link read (`-lname`, `%l`, `target`),
  `-empty` and `-delete` is relative to the open directory above the entry
  (`DirHandle`), as GNU's fts walks with `FTS_CWDFD`; only the start points are
  addressed by path. Before, each entry's whole path was resolved again by the kernel.
- Faster: `find tree-200k -type f --select path,size` 0.50 → 0.40 s (GNU `-printf` 0.34 s);
  every G10 row within bounds, the query rows at x0.94–1.18 of GNU's pipelines.
- Safer: a directory swapped for a link mid-walk cannot lead the walk outside the tree
  (the old walk printed a file from outside it: test
  `a_directory_swapped_for_a_link_is_not_followed`), and a tree deeper than `PATH_MAX` is
  found and `-delete`d (`a_tree_deeper_than_path_max_is_walked_and_deleted`).
- `-execdir` still changes to the entry's directory by path (follow-up).

## 0.1.1 — 2026-11-15

- `-regex`/`-iregex` through the core's `gnu::posix_regex` (api-0.43, shared with sed and
  grep); find's own translator is gone. Same results (gnu-diff 148/148).

## 0.1.0 — 2026-11-15

- GNU findutils 4.9.0 `find`: -H/-L/-P, the whole expression language (operators,
  options, tests, actions) of spec card §2, GNU's messages and exit codes.
- Rows of `gvnix.find@1` when the only output is `-print`/`-print0`; text lines otherwise.
- Predicate pushdown on `path`, `name`, `depth` (before the `stat`).
- Actions: find.read, find.delete (-delete), find.exec (-exec/-execdir), find.write
  (-fprint and friends).
