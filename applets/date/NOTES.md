# `date` notes

What is hard here, where the hardness lives, and what was decided and why. Two rules of proof are
used throughout, because the reviewer checks them: a source line is quoted only from a file that
was read (GNU 9.4 = the unpacked reference tree, uutils = `vendor/…`, the core =
`crates/…`), and anything else is marked *measured* with the command that showed it — `cargo xtask
gnu-run date -- …`, `cargo xtask gvnix-run date -- …`, or the two wrappers in
`applets/date/tests/tools/` (`gref`, `uref`), which run the reference and our binary with the same
pinned clock and locale, and which produced every measurement below.

## The two hard parts are the core's; the applet's work is the command line

`date`'s substance is a parser, a formatter and a zone, and all three are core APIs (04 §Helpers):
`gvnix_applet_api::gnu::parse_gnu_date_zoned` (`crates/gvnix-applet-api/src/gnu/date.rs:223`; the
pilot's `parse_gnu_date`/`parse_gnu_date_ts` are at `:54,62` — gnulib `parse-datetime.y`, "pilot
subset" in its own words), `gnu::format_gnu_time`
(`…/gnu/strftime.rs:51`, gnulib `nstrftime` with GNU's flags `%<flag>`, widths, `%N`, `%s`, `%q`),
and the zone `ctx.tz()` gives (`…/ctx.rs:503`, `…/gnu/tz.rs`), which is `TZ`, `TZDIR` and
`/etc/localtime` read the way glibc 2.39 reads them (api-0.92).
Nothing in `applets/date/` re-implements those — 04 §0: "Applets must not change a core or support
API to suit themselves", and the prompt says "Never write your own version of something the core
has". What this applet adds is GNU's *option semantics* (below), the rows of `coreutils.date@1`,
and the plumbing that makes `-f` stream.

The one thing upstream has that we did not take is `src/uu/date` itself: 1469 lines of parser
shims, locale month tables and epoch/`%O`/extended-year substitutes in front of a Rust
`parse_datetime`. UPSTREAM.md records the decision per function.

## The option loop: what the core checks, what `args.rs` replays

The core scans argv the way glibc's `getopt_long` would before clap sees it
(`crates/gvnix-applet-api/src/getopt.rs:269` `OptTable::check`, built from `command()` at `:68`),
and produces GNU's exact wording — `invalid option -- 'q'`, `unrecognized option '--nope'`,
`option requires an argument -- 'd'`, `option '--debug' doesn't allow an argument`,
`option '--s' is ambiguous; possibilities: …` (`:279`) — followed by
`Try 'date --help' for more information.` Consequences that `date` depends on:

- `command()` declares options in GNU's `long_options` order (date.c:87-101), because the core's
  ambiguity list follows that order. `--rfc-822`/`--rfc-2822` are separate clap args sharing the id
  `rfc-email` (date.c:95-97), so `--r` and `--rfc` are ambiguous in glibc's sense.
- `-I` has an *optional inline value*: `const INLINE_SHORT_VALUES: &'static [char] = &['I']` in
  `lib.rs` (api-0.45, the prompt names it), so `-Iseconds` is one cluster and `-I seconds` is not —
  which is what GNU's `I::` optstring (date.c:85) means.
- A repeated `-u` must be accepted (glibc's flag takes no value and `case 'u'` just runs twice,
  date.c:484-490), so it is `ArgAction::Count`, not `SetTrue`. Measured the other way first: with
  `SetTrue`, `date -u -u` failed with clap's "cannot be used multiple times" while the reference
  printed a date; gnu-diff rows `["-u","-u"]`, `["--utc","--universal","-u"]` hold it.
- `-d --utc` takes `--utc` as its *value* (glibc reads the next word for a required argument).
  Row `["-d","--utc","+%s"]` and the unit test `hyphen_values_of_the_value_taking_options`.
- Usage errors exit **1**, not 2: date.c's `usage (EXIT_FAILURE)` after `error (0, 0, …)`
  (date.c:512-550). Hence `const USAGE_EXIT: u8 = 1` in `lib.rs`. Measured with
  `cargo xtask gnu-run date -- -q` → exit 1.

Then `args.rs` replays the rest of date.c's `main` in order: the format choice (date.c:498-501,
538-541), the mutual-exclusion counts (date.c:506-521), the operands (date.c:534-552), the
POSIX-shaped bare operand (date.c:586-600). Ordering matters for the messages, so the code is
numbered to match (see the `// 1.` … `// 5.` comments) and every message is GNU's, quoted with
`quote_name(…, QuoteStyle::Locale)` — which is why the diagnostics print ‘…’ (U+2018/U+2019) and
not `'…'`; seven upstream tests expect the ASCII form and are listed in UPSTREAM.md.

## argmatch: the two `FMT` tables

`-I[FMT]` and `--rfc-3339=FMT` are `argmatch`, not enums of clap: GNU keeps one string table
(`time_spec_string`, date.c:58-63) and hands `--rfc-3339` a *slice* of it (`time_spec_string + 2`,
date.c:449-450), which is what makes `-Imin` → `minutes`, `--rfc-3339=se` → `seconds`,
`--rfc-3339=min` invalid, and the "Valid arguments are:" list come out in the table's order —
hours and minutes first for `-I`, absent for `--rfc-3339`. `args.rs::argmatch` implements that once
against `upstream/format.rs`'s tables (the format strings themselves are date.c:443-447 and
455-469, copied verbatim); the wording, the empty-value ambiguity (`--iso-8601=`) and the absence
of a `Try` line for `multiple output formats specified` (a plain `error (EXIT_FAILURE, 0, …)`,
date.c:498-501) are pinned by the golden cases `date-I-bad-fmt`, `date-I-empty-fmt`,
`date-rfc3339-bad-fmt`, `date-I-inline-equals`, `date-two-formats*` and by ~40 gnu-diff rows.

`--rfc-3339` with no value is an error (glibc's `required_argument`); upstream accepts it as
`seconds`. Measured: the reference says `option '--rfc-3339' requires an argument`, and so do we
(row `["--rfc-3339"]`).

## A `+FORMAT` is bytes

`format_gnu_time` takes a `str`; a `+FORMAT` is a byte string that GNU copies literally except
where it is a conversion. A `+FORMAT` that is not valid UTF-8 is therefore *not* an error
(measured: `date -u +%$(printf '\377')` prints `%\377`). `to_string_lossy` would turn it into
U+FFFD, which 04 §7 forbids, so `src/bytes.rs` maps each undecodable byte to its own code point in
the Private Use Area (0x80 → U+E000 … 0xFF → U+E07F), hands the core a string, and maps the result
back. Nothing is dropped and nothing is guessed. A valid-UTF-8 format is never re-encoded, so a
literal U+E000 is untouched (`to_text` returns it unchanged) — golden case `date-fmt-private-use`.
Field widths count bytes for a multi-byte literal, which the same mapping reproduces
(`date +%5é` pads as `%5\xc3` does; golden `date-fmt-multibyte-width`, unit tests in `bytes.rs`,
and both forms are in the fuzz corpus).

A `-d`/`-f` string that is not valid UTF-8 cannot be handed to the parser (it takes `&str`), and
that changes nothing observable: every form the pilot accepts is ASCII, so the string is rejected
either way, with the reference's diagnostic — measured: `date -d "$(printf 'a\377b')"` →
`invalid date ‘a\377b’` on both sides (golden `date-f-invalid-utf8-line`).

## One row per printed date, and the text field *is* the line

Every date the command prints is one row of `coreutils.date@1` (card §4): the instant in `time`,
this run's format applied to it in `text`, both always present (card §4.1). `text::DateText` is the
applet's `TextFormatter` (04 §9): it writes the row's `text` and ends the line, so the text mode
and the structured mode come from the same row and cannot drift apart. `--help`/`--version` print
text that is not a row, so `text_formatter` returns `None` for them.

Two consequences worth knowing when reading `run.rs`:

- `time` is nanoseconds since the epoch, so an instant outside about 1677–2262 has no value for it:
  `date -u -d @99999999999999 "+%Y"` prints `3170843` and its structured row is
  `{time: null, text: "3170843"}` (golden `date-jsonl-far-year`). `Value::Null` is what the
  contract prescribes for a field with no value; the text is still GNU's.
- The *local-time* range is a different thing and is GNU's, not ours: past the year that fits
  `struct tm.tm_year` glibc's `localtime_rz` fails and date.c:673-676 prints
  `time ‘…’ is out of range` instead of the date. `run::in_range` uses the same two bounds
  (`LOCAL_SECS_MIN`/`LOCAL_SECS_MAX`), and four gnu-diff rows straddle them — all 178 rows of the
  matrix are identical, including `+%N`, the `%<flag>`/width table and `--help`.

## Streaming, early close, and where the errors go

`date` is a Source (`AppletKind::Source`, `InputKind::None`), but `-f` reads a file line by line
(`io.lines`/`read` one at a time, never the whole file) and emits as it goes, like date.c:338-392's
`batch_convert`. `-f -` is the stage input and GNU's own name for it in diagnostics
(`standard input`, date.c:347-350). A bad line is a diagnostic and the next line is read anyway, so
the run ends with status 1 having printed what it could (date.c:371-378; golden
`date-f-bad-line`, `date-f-bad-form`, `date-f-empty-lines`, `date-f-crlf`,
`date-f-no-final-newline`). An open or read failure is fatal, with errno (date.c:354-357,
365-367) — `.io(&e)` on the record, as the review lessons ask. `-r` reads the mtime through
`ctx.fs()` so the policy sees the path, and its `stat` failure is GNU's `soft_error` form
(date.c:610-613).

Writing stops when downstream stops reading: `show` returns `Shown::Stopped` on a closed port (04 §4)
and the loops return, which is what the pipeline case `date-early-close` measures. Peak RSS stays
flat with an unbounded `-f` (`date-bounded-mem`), a cancelled run stops at the next line
(`date-cancel`), and a panicking row is isolated (`date-panic-isolation`).

## The clock

Everything reads `ctx.now()` (`crates/gvnix-applet-api/src/ctx.rs:326`); nothing calls
`SystemTime::now` (lint-applet forbids it). Tests pin it with `GVNIX_TEST_NOW=2026-01-01T00:00:00Z`,
and the reference runs under libfaketime, so a golden expectation is comparable — with one
exception worth remembering: the runner pins the reference with a faketime `@…` spec
(`xtask/src/exec.rs:416-419`), which fixes the instant but lets time *run*, so the nanoseconds of
"now" in the reference are a few hundred microseconds past the pin, while ours are exact. Measured:
`-Ins` → gnu `2026-01-01T00:00:00,000162080+00:00`, gvnix `…000000000+00:00`. Every gnu-diff row
that asks for nanoseconds therefore names an instant with `-d @…`; the bare `-Ins`/`+%N` rows are
left out and said so in the file.

### The zone

`run::zone` is `ctx.tz()` — `TZ`, `TZDIR` and `/etc/localtime` resolved as glibc's `tzset` does
(`crates/gvnix-applet-api/src/ctx.rs:503` calls `Tz::from_env_with_default`): a zone file under
`$TZDIR` (`/usr/share/zoneinfo` by default), a POSIX rule string with its DST rules, the built-in
abbreviations, and glibc's fallbacks when a name has no file (its last component becomes the
abbreviation at offset 0, so `TZ=Asia/Nowhere` prints `Asia` — measured, golden
`date-tz-name-nowhere`). `-u` is `Tz::utc()`, which is what date.c:484-490 does with `TZ=UTC0`, and
the same zone is what `args.rs::parse` passes to its out-of-scope check (`ParseCtx::tz()`,
`ctx.rs:65`): a `TZ="…"` prefix in a date string resolves against that `TZDIR`, so the check must
not answer "not supported" for it. `in_range` asks `Tz::offset_at` for the *instant* it is testing,
not one offset per zone (`gnu/tz.rs:131`), which is what `localtime_rz` does.

Both suites pin the zone data: `xtask` sets `TZDIR` to `vendor/tzdata/2026f` for the gvnix side and
mounts the same tree in the reference container at `/usr/share/zoneinfo`, so a case written
`env: { TZ: "America/New_York" }` means one zone on both sides. Only the names in that tree exist
there; a POSIX string like `EST5EDT,M3.2.0,M11.1.0` needs no file, which is why both a named zone
and a POSIX rule string are covered.

Two things the *runner* does to the reference's zone are worth remembering, because a golden that
pinned either would be recording the runner and not GNU. Both were found while recording the zone
cases, and both were measured in the same image with and without `LD_PRELOAD`:

1. Under libfaketime the reference keeps the zone its process started with. With
   `TZ=America/New_York`, `date -u -d @1768478400 '+%F %T %z %Z'` answers
   `2026-01-15 07:00:00 -0500 EST` there, where the same image without `LD_PRELOAD` answers
   `2026-01-15 12:00:00 +0000 UTC` — which is what `-u` means, and what we print.
2. Under libfaketime the *first* `mktime` of a process answers the standard side of a repeated
   hour: `TZ=America/New_York date -d '2026-11-01 01:30'` records `1793514600` (EST) there and
   `1793511000` (EDT) without `LD_PRELOAD` — and the host's GNU 9.4 and our binary both answer
   `1793511000`.

So those two shapes are pinned by the unit test `the_run_zone_is_ctx_tz`, which names the
measurement, and not by goldens; the repeated hour is recorded in the stable spelling instead
(`TZ="America/New_York" 2026-11-01 01:30`, golden `date-d-tz-repeat-ny-prefix`), beside its two
named sides. The matrix rows added with them stay away from both shapes.

`%-N` is not a clock read: GNU rewrites the *format* (`adjust_resolution`, date.c:311-329 — only
`%-N`, to `%<width>N` where the width is the clock's resolution). `args.rs::adjust_resolution`
replays it; the resolution this applet uses is nanoseconds (the core's clock unit), which is what
the reference under faketime answers (golden `date-fmt-resolution-N`, unit tests, gnu-diff rows).

## Actions, authorization and the plan

`manifest()` lists exactly the card's §5 four rows; `actions()` maps them the same way (default →
`date.read`; `-r`/`-f` add `Resource::Path`; `-s`/`--set`/the POSIX operand → `date.set_clock`,
`Class::Admin`, `Resource::Clock`). Unit tests in `actions.rs` cover each row (G3), and the golden
cases `date-actions-*` assert the actions of each form, including under
`GVNIX_TEST_POLICY=deny` (`date-auth-denied`, exit 126 with the core's `permission denied` form).
`describe` is opaque (card §4.2), always names `coreutils.date@1`, and its `OutputKind::Rows` is
what makes `--emit jsonl`/`--sql`/`--select` work on `time` and `text` (structured suite: 24
cases, including `date-describe`, `date-sql-1`/`-sql-2`, `date-route`, `date-select`,
`date-unknown-field`). No field is ever absent, so the present mask needs no special casing —
that is the card's §4.1 "always", and `plan.rs` says so at the point it sets the mask.

## Timing (G10 is waived by the card)

Card §10: "G10 waived for this applet (trivial or side-effect only). Record one timing in
`NOTES.md` for information." The gate has no waived state, so `benches/bench.yaml` holds the
three rows that can be timed; measured with `cargo xtask bench date` (hyperfine, 10 runs, in the
reference container, release build with fat LTO):

| row | gvnix | GNU | ratio | peak RSS |
|---|---|---|---|---|
| `date -u` | 0.67 ms | 0.54 ms | x1.22 | 5.9 MiB vs 1.8 MiB |
| `date -u -d @1767323045.123456789 "+%Y-%m-%dT%H:%M:%S.%N%:z %s %j %U %V %Z"` | 0.69 ms | 0.52 ms | x1.33 | 5.9 MiB vs 2.0 MiB |
| `date -u -r one-line "+%s"` | 0.65 ms | 0.59 ms | x1.10 | 5.9 MiB vs 1.8 MiB |

What those numbers are: process start-up, overwhelmingly. `date` does at most one parse and one
strftime per process, so the difference from the reference is the cost of starting a static Rust
binary with a registered applet table, not of the work — the format string above makes no
measurable difference over bare `date -u`. The ratios are not stable at this scale: the same row
measured x1.22 and x1.50 in different runs of the same command, and a `-f` row on an empty file
measured x1.36 and x1.52. That is why the file has no `-f` row, and why an honest reading of this
table is "about 0.15 ms of start-up, against the reference's ~0.5 ms total".

The same rows measured on the CI hub at 06:17, while a second agent session was running `cp`'s
test suite on the same machine (`uptime`: load 5.41 / 6.72 / 5.45): `date-default` came out at
**x1.62** and G10 reported FAIL; a rerun minutes later, on the same build, gave x1.28 / x1.34 /
x1.19 and PASS. That spread is the point of the paragraph above: at 0.5-0.8 ms per process the
ratio is a measure of how busy the machine is, not of what `date` does. Both numbers are recorded
because G10's rule asks for both when it fails, and because the card waives G10 for this applet;
the thresholds in `benches/bench.yaml` were left at the defaults.

There is no input-proportional benchmark that can run: `-f` is the only such path, and no corpus
item is a file of dates — with a file of non-dates both programs exit 1 and hyperfine refuses the
command. The streaming behaviour is instead held by the pipeline suite (`date-bounded-mem` asserts
a flat peak RSS across an unbounded `-f`, and `date-early-close` that the loop stops when the next
stage stops reading).

## Known differences from GNU

1. **`-d`/`-s` strings outside the parser's pilot are refused.** Card §3:
   "free-form `-d` strings beyond the `parse_gnu_date` pilot subset" is out of scope, and 04:342
   maps `GnuParseError::Unsupported` to `UsageError::unsupported`. The pilot's own list is in the
   core's doc (`gnu/date.rs:1-11`); what it leaves out, measured against the reference:

   | `-d` form | the reference | this applet |
   |---|---|---|
   | `may 1`, `Jan 23 2026 1:00AM` (month names) | `1777593600`, `1769130000` | `option '-d …' is not supported by gvnix yet` + Try, 1 |
   | `next monday` (weekday names) | `1766966400` | same |
   | `02/29/2000`, `12/31/1999` (`M/D/Y`) | `951782400`, `946598400` | same |
   | `2020-01-01 (note)` (a comment) | `1577836800` | same |
   | `J`, `8j`, `8 j` (an unknown token, military `J`) | `1767225600`, `1767254400` | same |

   A `TZ="…"` prefix is no longer in that list: since api-0.92 it names the zone the rest of the
   string is read in, and the reference's answer is pinned (`date-d-tz-prefix-kolkata`,
   `date-d-tz-prefix-overrides-run-zone`); what is refused is an unsupported form *behind* a prefix
   (`date-d-tz-prefix-out-of-pilot`), and an *unquoted* `TZ=` word is not a prefix at all —
   `TZ=now` and `TZ=America/New_York 2026-01-01` are GNU's `invalid date` on both sides (unit
   test `a_tz_prefix_names_the_zone`, one of the two a gnu-diff row).

   Golden cases `date-d-month-name`, `date-d-numeric-slashed`, `date-d-tz-prefix-out-of-pilot`,
   `date-d-weekday`, `date-d-comment`, and the unit test `out_of_scope_date_forms`, which also
   holds the other half: a `-f` line in one of those forms is reported and the run goes on. The
   exit code matches the reference's for the forms the reference rejects too — `-d AWST` is
   `invalid date ‘…AWST’` on both sides — while `-d "Sat 20 Mar 2021 14:53:01 AWST"` is
   `invalid date` there and a refusal here (both exit 1).

2. **A `-f` line in one of those forms is a run error, not a usage error** — the file is read
   during the run and date.c:371-378 reports a bad line and continues. Its wording names the `-d`
   form (`option '-d next monday' is not supported by gvnix yet`), because GNU's own help says `-f`
   is "like --date". Open question 4.

3. **`-s`, `--set` and the POSIX-shaped bare operand do not set the clock.** The card §2 lists
   `-s, --set=STRING | set the clock (**Admin**)`, §5 requires the action, §6 says how it would be
   tested ("Tests run `-s` only under `GVNIX_TEST_FAKE_CLOCK=1` (core fake sys)"), and the prompt
   says what to do instead: "`-s/--set:` the core has no clock-setting API: CONTRACT_REQUEST.md, and
   refuse it meanwhile." So `args.rs`, `actions.rs` and `plan.rs` are complete — `-s`'s value is
   parsed as a date, its usage errors are GNU's, the Admin action with `Resource::Clock` is
   planned — and `run.rs` refuses. Measured, what that costs:
   `date -s "@0"` in the reference prints `Thu Jan  1 00:00:00 UTC 1970` on stdout and then
   `date: cannot set date: Operation not permitted`, exit 1 (it prints the date it *would* have
   set, date.c:634-645); we print only the refusal, exit 1. `date -s garbage` is
   `invalid date ‘garbage’` on both sides (golden `date-refused-set-bad-date`).

4. **`--debug` is refused** (card §3: "Keep these visible in `--help`, but `parse()` must return
   `UsageError::unsupported("<flag>")`"). Measured, what it would print: five annotated lines on
   stderr, e.g. `date: parsed date part: (Y-M-D) 2020-01-01`. Golden `date-refused-debug`; the
   option stays in `--help` (it is GNU's text).

5. **`--resolution` is refused.** It is not in card §2's in-scope table, so it is treated like the
   §3 options. Measured: the reference prints `0.000000001` and exits 0 (date.c:615-619 computes
   it). And `--resolution` counts as a *date source* in GNU's mutual-exclusion check
   (date.c:506-511), so `date --resolution -d '@0'` there says `the options to specify dates for
   printing are mutually exclusive`; here the refusal comes first, which is what card §3 asks of an
   out-of-scope option. Golden `date-refused-resolution`, `date-refused-resolution-with-d`. The
   *format* half of that behaviour, `%-N`, is implemented (above). Open question 2, answered.

6. **One ambiguity list differed — fixed by api-0.61.** `--rfc` is a prefix of four long options;
   the core used to list all four (`getopt.rs:120-149`) where glibc lists the first match plus each
   later one that is a *different option* (measured then: gnu `possibilities: '--rfc-email'
   '--rfc-3339'`, gvnix added `'--rfc-822' '--rfc-2822'`). That was open question 6; the review
   raised it with the core, api-0.61 answered it (`docs/CHANGELOG.md`, and the core's test
   `an_alias_of_the_first_candidate_is_not_listed` in `crates/gvnix-applet-api/src/getopt.rs:389`),
   and the four prefix rows — `--r`, `--rf`, `--rfc`, `--rfc-` — are in the matrix now. With this
   branch on api-0.61 all four give the reference's bytes (the `--r` row also shows the other half
   of glibc's rule: there the first match is `--reference`, so the rfc aliases *are* listed).

## Deliberate deviations

Review round 1 (2026-11-19, tip 004100b) found no defect in this applet's behaviour. Its own
differential — a script (141 cases, not shipped) against the host's GNU 9.4
with the host's tzdata, comparing stdout+stderr bytes and the exit code — ends at
`141 cases, 11 differ`, and all 11 are the documented ones: 6 zone cases (then item 6, closed by
api-0.92 in 0.1.1), 3 out-of-pilot `-d` forms (item 1), `--debug` (item 4) and `--resolution`
(item 5). Nothing in this section was
asked to change; the six open questions are answered in their own section.

1. **`--version` names gvnix**, like every other applet (`wc`, `sleep`): `date (gvnix 0.1.0) …`,
   "Written to match GNU coreutils 9.4, from uutils/coreutils." Not a gnu-diff row for that
   reason. `--help` on the other hand **is** the reference's text byte for byte (`args::HELP`,
   recorded from the container), which is why `--help`, `--h`, `--hel`, `--help=x` and its
   position-dependent cases are matrix rows and a recorded golden case (`date-help`).
2. **The out-of-pilot `-d` refusal is a usage error**, so it carries the `Try 'date --help'…` line
   and no output at all, whereas the reference would have printed a date. This follows 04:342 and
   matches how `--debug`/`--resolution` are refused; the alternative (a run error, no Try line) was
   the first implementation and was changed deliberately.
3. **Non-UTF-8 bytes in a `+FORMAT` travel through the Private Use Area.** An implementation
   choice, not a behaviour difference: the observable output is the reference's bytes. It is
   documented in `bytes.rs` and pinned by unit tests, golden `date-fmt-private-use` /
   `date-fmt-multibyte-width`, and the fuzz corpus, which is where a lone `0xA0` or an embedded NUL
   in an argument is checked.
4. **`-u` installs the zone `Tz::utc()` rather than calling `tzset()`.** Same result as date.c:484-490
   (`TZ=UTC0`): abbreviation `UTC`, offset 0 — pinned by `date-u`, `date-tz-env-utc0` and rows.

## Open questions for review

Answered by Claude in review round 1 (2026-11-19, tip 004100b). The answer to each is recorded
here as it was given; the behaviour is unchanged except where api-0.61 changed it (item 6).

1. **Should the applet resolve IANA zone names itself until the core does?** The evidence: measured
   `TZ=Europe/Berlin` → reference (host) `+0100`, gvnix `+0000`; the reference *container* answers
   `+0000` too, so a golden case here cannot tell the two apart. Implementing it in the applet
   would mean reading `/usr/share/zoneinfo` and computing DST — the core's `Tz` has
   `with_abbreviation` but no rule source. CONTRACT_REQUEST.md §2 asks the core for it; is waiting
   right, or should `date` carry a tzdb reader until then?
   **Answer: no.** Zones are the core's (`Tz`); an applet copy would make `date` differ from `ls` and
   `find`, which already read the same fixed-offset model. Deviation 6 and CONTRACT_REQUEST §2
   stay open.
   *(Closed in 0.1.1: the core answered it itself — api-0.92 reads real zones, `ctx.tz()` is the
   hook, and the applet still has no zone code of its own, which is what the answer asked for.)*

2. **Is refusing `--resolution` the right reading of the card?** Card §2 does not list it and §3
   does not refuse it. We refuse it like §3's options, and implement the half that is a *format*
   behaviour (`%-N`). If the intent was "any GNU option not in §3 must work", then
   `--resolution` is a three-line gap: print the clock's resolution (measured reference:
   `0.000000001`, and date.c:506-511 counts it as one of the ways to specify a date, which is why
   `date --resolution -d x` is a mutual-exclusion error there and a refusal here.)
   **Answer: accepted.** The card lists `--resolution` in neither §2 nor §3, so the refusal is the
   safe reading. Keep the `%-N` rewrite (it is in scope through `+FORMAT`).

3. **What should `-s` print when the clock API lands?** The reference prints the date it set even
   when `clock_settime` fails (date.c:634-645; measured: stdout then `cannot set date`). Our
   `run::set_clock` refuses before that. The action and the resource are already in place, so this
   is about the shape of the effect — and about card §6's `GVNIX_TEST_FAKE_CLOCK` hook (asked for in
   CONTRACT_REQUEST.md §1).
   **Answer: follow GNU** (date.c:634-645) — print the date it tried to set even when the set fails,
   and exit 1. CONTRACT_REQUEST §1 stays open; the core answers it in its own round, not this one.

4. **Is the wording right for an out-of-pilot `-f` line?** We say
   `option '-d next monday' is not supported by gvnix yet` — it names the option the line is
   "like" (GNU's own help for `-f`: "like --date; once for each line of DATEFILE") rather than the
   file and line number. The reference has no comparable case (it parses the line). Alternatives:
   name the file and line, or say `invalid date` like the unparseable lines do.
   **Answer: accepted.** Naming the `-d` form an out-of-pilot `-f` line would have been is the
   wording to keep.

5. **The nanosecond rows of "now" cannot be compared under the current runner.** The fix would be a
   faketime spec that pins the nanoseconds too (`faketime_spec`, `xtask/src/exec.rs:416-419`, uses
   `@…`, which advances). Until then the matrix avoids those rows and the `-d @…` rows cover the
   same formats. Is that acceptable, or should the runner stop using `@…`?
   **Answer: not needed.** `-d @…` pins the nanoseconds, as the matrix does; the runner stays as it
   is.

6. **The core's ambiguity list differs from glibc's for options that share a `val`** (item 7 above).
   Fixing it would mean the core knowing that `--rfc-822` and `--rfc-2822` alias one option — it
   has that information (`Opt.id`) and already uses it to decide *whether* a prefix is ambiguous
   (`getopt.rs:134-137` and the api-0.61 filter at `:142-147`), just not to filter the list it prints. Worth a CONTRACT_REQUEST entry if
   the reviewer wants the last matrix row back.
   **Answered by api-0.61** (2026-11-19, found in this review). The core now lists the first match
   plus each candidate that is a different option, as glibc does (`crates/gvnix-applet-
   api/src/getopt.rs:120-149`, test `an_alias_of_the_first_candidate_is_not_listed`:389). With
   this branch on api-0.61 the four prefix rows `--r`, `--rf`, `--rfc`, `--rfc-` are in the matrix
   and all give the reference's bytes; no CONTRACT_REQUEST entry is needed.
