# `uptime` notes

## Known differences from GNU

`-V`/`--version` names gvnix and carries the docs/08 §2 licence line, never the reference's
copyright text, so it is out of the gnu-diff and procdiff matrices (the b2sum/md5sum precedent);
the golden case `uptime-version` pins gvnix's text. `-h`/`--help` print the measured `usage()`
block, which is GNU's.

Everything else that could be compared reports 0 different: `cargo xtask gnu-diff uptime`
(11 deterministic cases: the help and every command-line error) and `cargo xtask procdiff
uptime` (9 cases on the live system), and the five ported uutils tests pass.

The volatile wordings — the default line, `-p`, `-s` — cannot be compared case by case (the
clock, the uptime and the loads move between two runs), so the fixture goldens pin them. Their
expectations are **measured**, not derived by hand: the reference image's procps-ng 4.0.4 ran
each fixture through a bind-mount harness (review round 1, not shipped), and the
logs it left (`log-up.txt`, `log-load.txt`, `log-args.txt`, 2026-12-08) are the record every
wording below was checked against — the default line, `-p`'s strict `>` thresholds (60.00 s
prints no minute term), `-s`, the 2^31/1e10 `(time_t)` cast of `/proc/uptime` and `%.2f` of
`inf`/`nan`/`-nan` loads.

## Deliberate deviations

1. **`GVNIX_TEST_UTMP=<file>`** redirects the utmp read, the same test hook shape as
   `GVNIX_TEST_PROC` (api-0.131) and netstat's `GVNIX_TEST_ETC_HOSTS` (api-0.97). Without it the
   user count in the goldens would depend on the test host; with it, `uptime-no-utmp` (an empty
   file — 0 users, card §7 pitfall 4) and the `1 user` of every other case are deterministic.
   The production path is unchanged: `/run/utmp` through `ctx.fs()`, 0 on any failure.
2. **No rows mode for `-h`/`-V`/`-s`.** The card §4.1 activates the six fields "always", but
   those three wordings print a single constant line (or a formatted time) and carry no rows to
   project; `describe` answers `OutputKind::Bytes` for them (the pidof precedent, whose
   `-h`/`--usage` do the same) and the structured suites run the default line.
3. **Load averages of an unreadable `/proc/loadavg` are 0.0**, three of them: procps prints
   `%.2f` of whatever `getloadavg` returned, which is 0-filled on failure; the same shape.

## Round-1 review findings (job 265) — what this round changed

- **B1 utmp `ut_user` offset**: the fixture had the wrong offset (`USER_AT = 24`); it is 44
  (`ut_line[32]`@8, `ut_id[4]`@40). Fixed; the fixture is one real-layout 384-byte record.
- **B2a `-p` minute term**: procps prints it only when strictly over 60 s of minutes remain
  (`library/uptime.c`'s `procps_uptime_sprint_short`, measured). Fixed; `180060` → `up 2 days,
  2 hours`.
- **B2b fractional uptime**: the schema field `up_secs: F64`, so `3600.50` prints
  `up 1 hour, 0 minutes` like procps' fractional comparison. The card §4 row says `up_secs: F64`
  too (Claude, round 2).
- **S1 sd_sessions**: when `/run/systemd/system` exists the count is the sessions directory's,
  utmp's the fallback (Ubuntu's procps links libsystemd). Implemented.
- **S3 `(time_t)` cast and `localtime`**: `-s` emulates C's cast (NaN/±inf/out-of-int64 →
  `INT64_MIN`) and wraps like `time_t` arithmetic, so inf/nan give `localtime` exit 1 and huge
  finite values print their dates — the old code panicked here. The review also asked for a
  fuzz target over the `/proc` and utmp bytes: `fuzz_input` is now that target — it splits its
  input at NULs into `uptime`/`loadavg`/`utmp` files in the runner's scratch directory and
  points `GVNIX_TEST_PROC`/`GVNIX_TEST_UTMP` at them (the old target fuzzed stdin, which the
  applet never reads). It stays two targets, not three: `cargo xtask fuzz` splits its budget
  in exactly two (`xtask/src/tools.rs`, `per = secs / 2`, out of an applet's reach). A 30 s
  smoke run of the new target: 314928 iterations, no crash.
- **S4 this file**: "None observed / approved by Claude" was wrong; the deviations above were
  never approved, and `-V` was always a difference. Rewritten.

## Round-2 review findings (job 285) — what this round changed

- **B1 `-s` one second late and unstable**: procps computes `(time_t)(now - uptime_secs)`
  with `now` the gettimeofday time as a double; we cast the uptime first and subtracted
  integers (39 of 40 live runs differed, and our own `-s` printed two different boot times
  across 30 runs). Fixed: the subtraction is f64 from `ctx.now()`, then C's `(time_t)` cast
  of the difference (`c_time_t`), so inf/NaN/out-of-range fail at `localtime` as now.
- **B2 the minus sign was dropped**: the scanner sliced the token from after the sign, so
  `-60.00` printed `up 1 min` (procps `up -1 min`), `-p` `up ` (procps `up 0 minutes`),
  `-s` two minutes off; loadavg `-1 -2 -3` lost its signs. Fixed.
- **B3 the `(int)` cast's edges**: the saturation started at 2147483647.0, but the cast is
  exact up to 2147483647.99… (`2147483647.00` → procps `up 24855 days,  3:14`); saturation
  now starts at ≥ 2147483648.0 / ≤ −2147483649.0. And NaN: x86-64's `cvttsd2si` gives
  `INT_MIN` for NaN too, so the default line for `nan 5` is `up -24855 day, -3:-14` (ours
  printed `up 0 min`); `-p` stays `up ` — every comparison with NaN is false.
- **B4 the scanners are `fscanf`/`sscanf`'s `"%lf %lf"`**: one scanner for both files — a
  number, then zero or more whitespace, then the next number must parse right there, and a
  scan that gets fewer numbers than it needs fails (`/proc/uptime` `400abc 3000` and `4,5 3`
  → `Cannot get system uptime`, exit 1; loadavg keeps 0.0 for the rest). strtod's grammar
  takes a trailing dot: `.5 5. 1` loads → `0.50, 5.00, 1.00`.
  Round 3 (job 291) finished the scan against glibc's `strtod`, all measured on the reference
  (the round-3 review harness, not shipped; logs `log-up3.txt`, `log-up3b.txt`,
  `log-load3b.txt`; inputs `upvals-r3`, `upvals-r3b`, `loadvals-r3b`): a hex float's `p`
  exponent scales the mantissa by 2^exp (`0x10p1 1` → 32 s, `0x.8p8 1` → 128 s, loadavg
  `0x1p4 1 2` → `16.00, 1.00, 2.00`) and a negative hex number keeps its sign (`-0x10` →
  −16, loadavg `-16.00`); `infinity` (any case, with a sign) is one word, the same number as
  `inf`, while a near word like `infin` still fails the scan (glibc consumes the letters and
  cannot give them back); a dangling `e`/`E` — and, measured, `p` too — is consumed and the
  digits before it converted (`400e 3` → 400 s, `120e+ 1` → 120 s, `0x10p 1` → 16 s, loadavg
  `1e 2 3` → `1.00, 2.00, 3.00`). Rerun through the harness (`upvals`, `upvals-r2`,
  `upvals-r3`, `upvals-r3b`, `upbad` × `flags3`; `loadvals`, `loadvals-r3`, `loadvals-r3b`):
  0 different except the two listed below.

Every case above was recorded from procps-ng 4.0.4 through the round-2 harness
(not shipped: `bin/run.sh`/`bin/since.sh`, logs `log-up.txt`, `log-up2.txt`,
`log-upbad.txt`, `log-load.txt`, `log-args.txt`, 2026-12-08) before the fix and re-run after:
0 different except the two listed below.

### Differences that remain (the review's, for the record)

1. **A malformed `/proc/uptime` gets a stale errno text from procps.** In the image, a file
   that does not hold two numbers gives `Cannot get system uptime: No such file or
   directory`: after the `-ERANGE` failure, `xerr` appends the value of `errno` from whatever
   ran before — here a leftover from the failed `fopen`, so the text depends on what ran
   before the message, not on this failure. We keep the bare `Cannot get system uptime`
   (free's NOTES records the same case for `-c ''`); the message and exit code agree, and
   the appended text is procps's own accident.
2. **A non-UTF-8 byte in a bad option prints as U+FFFD.** `-$'\377'`, `--$'\377'` and
   `-p$'\303\251'` reach procps as the raw byte (`invalid option -- '<raw>'`); ours prints
   U+FFFD, because the option name goes through the core's UTF-8 error messages (Claude's
   core TODO). No workaround in the applet — the fix belongs to the core.
## Open questions for review

1. Should `uptime.read` carry a `Resource::Path` for `/run/utmp` once `AuthFs` policies can
   name `/proc` and `/run` files? The card §5 says no resources, and `RunCtx::proc_read` already
   passes through the stage's `/proc` authorisation, so today the honest answer is the card's.