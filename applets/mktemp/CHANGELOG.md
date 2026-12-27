# `mktemp` changelog

## 0.1.3 — one separator in a path on Windows

- On Windows, a path that is written with `\` goes on with `\` (`C:\a\b`); it was a mix (`C:\a/b`).
- No change on Linux and macOS.

## 0.1.2 — Windows (experimental)

- On Windows, without `$TMPDIR` and `-p`, the file goes to the user's own folder for
  temporary files (`%TMP%`, `%TEMP%`); there is no `/tmp`.
- No change on Linux and macOS.

## 0.1.1 — regression tests for the uutils CVEs

- docs/etc/cve1.md CVE-2026-35342 (an empty `TMPDIR` was used as `.`): the golden
  `cve-2026-35342-empty-tmpdir` (text) — with `TMPDIR` empty the name is created in
  `/tmp`, as GNU's, proved by the printed path.
- Zellic (cve1.md), the template X counts: `zellic-mktemp-x-run-before-suffix`
  (`fooXXXX.txt`) and `zellic-mktemp-x-run-first` (`XXXfoo`) — GNU counts the run of
  X's before the suffix and accepts X's that are not at the very end; the refusals
  (fewer than 3 X's, scattered X's) were already pinned by the `mktemp-err-x-*`
  cases and `src/args.rs`.

No behaviour change: both rows were probed GNU-identical on 0.1.0 (docs/etc/cve1.md);
these tests make it permanent.

## 0.1.0 — unreleased

- First implementation (M5). Creates one temporary file or directory from a TEMPLATE and
  prints its name, matching GNU coreutils 9.4: the X's come from the operating system's
  CSPRNG (`ctx.secure_u64()`, api-0.49) through the core's `gnu::mktemp_suffix`, over
  gnulib's 62-letter alphabet (`lib/tempname.c:150-152`), which no seed replaces, so a name
  is never reproducible (see "Review round 1" below); the file is created `O_CREAT|O_EXCL`
  with mode 0600 and the directory with `mkdir(0700)`, both subject to the run's umask, and a
  name that is already taken is retried up to `TMP_MAX` times (`lib/tempname.c:198-271`)
  exactly as `try_tempname_len` does. `-u` asks only whether the name is free (`lstat`, so a
  missing parent directory is *not* an error there), and prints it without creating anything.
- Options: `-d/--directory`, `-u/--dry-run`, `-q/--quiet`, `-p DIR/--tmpdir[=DIR]`, `-t`,
  `--suffix=SUFF` and the `[TEMPLATE]` operand (default `tmp.XXXXXXXXXX`, which implies
  `--tmpdir`) — all of the spec card's §2 list, none out of scope. GNU's
  `long_options` order (`mktemp.c:46-56`) is kept so the core's glibc ambiguity messages
  match, `-V` is GNU's undocumented version alias and `-h` is not an option
  (optstring `"dp:qtuV"`, `mktemp.c:169`). `--tmpdir`'s value is optional and only with
  `=`; `-p`/`--tmpdir` are one option whose last assignment wins; `-t` puts `$TMPDIR`
  above `-p` while `-p` puts itself above `$TMPDIR`; an empty value means unset. `-q`
  silences only the file-creation diagnostics. `USAGE_EXIT = 1`: mktemp's `usage()`
  exits `EXIT_FAILURE` (`mktemp.c:61-62`, `:101`).
- The TEMPLATE rules are the reference's, byte for byte: the X's must be contiguous with
  the start of the suffix (`count_consecutive_X_s`, `mktemp.c:104-111`, `:256`), the
  suffix (`--suffix` or the text after the last X) may not contain a separator but a
  trailing one is not one (`last_component`), the directory is joined with gnulib's
  `mfile_name_concat` (`lib/filenamecat-lgpl.c:47-90`, so `-p .//` gives `./name` and
  `//` stays `//`), and the created path keeps the separators and dots the TEMPLATE had.
  Every diagnostic quotes with GNU's `quote()` (‘…') and carries the errno/code
  (`ErrRecordExt::io`, 04 §8) so `--err_*` can route it. A TEMPLATE that is not valid
  UTF-8 is an ordinary name: the applet works on bytes.
- If printing the name fails, the file or directory just made is removed and the failure is
  reported as `mktemp: write error: <strerror>` (status 1), silent under `-q`
  (`mktemp.c:331-338`).
- `--dry-run` is claimed (`AppletImpl::CLAIMED_OPTIONS`, 04 §8): GNU's `-u` long name is a
  reserved core option, so `mktemp --dry-run` is ours and `mktemp --gvnix --dry-run` is the
  core's plan-only run.
- Reuses upstream uutils code where upstream has it: the option table from `uu_app()`
  (adapted to GNU's order, wording and `-V`) and the whole `Options`/`Options::from`
  argument model in `src/upstream/mktemp.rs` (with the environment read from `ParseCtx` and
  paths kept as bytes). `Params`, the `tempfile`-based creation and the error strings are
  fresh, because upstream's differ from the reference — seven such places are recorded with
  measurements in `UPSTREAM.md`. All 47 upstream tests are ported to `tests/uutils.rs`
  under their upstream names; none is excluded.
- Tests: 35 golden text cases and 46 error/usage cases recorded from the reference (the
  random names are checked with `expect: {stdout_regex}`; the whole stdout must match), 23
  structured cases and 13 pipeline cases written by hand (a name is random and stays random,
  so a structured case either matches the whole row by pattern or projects something fixed
  about it — `length(line)`, `line LIKE 't/tmp.__________'` — and the records routed by
  `--err_*`/`errno` are compared exactly), the 86 generated edge runs and the two 300 s fuzz
  targets, and a 174-row `cargo xtask gnu-diff mktemp` matrix — all identical.

### Review round 1 (of 0.1.0, tip `b7eeaf4`)

- The X's now come from `ctx.secure_u64()` (api-0.49), not `ctx.rng()`: `rng` is SplitMix64,
  whose output function is invertible, so one printed 10-character name reveals its state and
  `--seed`/`GVNIX_SEED` pinned every name. Card §7 pitfall 2 and GNU (`random_bits`,
  `lib/tempname.c:92-97`) require a secure source. Names are therefore never reproducible;
  `src/run.rs`'s `a_seed_does_not_pin_a_name` asserts that, and no test or golden case relies
  on a pinned name (the structured suite matches rows by pattern or projects a fixed function
  of the name). If the CSPRNG itself fails the run is reported as a create failure
  ("failed to create file via template ‘…’: <strerror>", status 1, silent under `-q`) —
  GNU instead falls back to clock-based entropy (`NOTES.md`).
- The fuzz targets strip exactly one trailing `b'\n'` from the printed name before removing it
  (`trim_ascii_end` also stripped the spaces and tabs of names like `--suffix=$'\t\t'`, and
  those files were never removed) and resolve it the way the stage did: as printed when it is
  absolute, under `GVNIX_TEST_CWD` otherwise. The removal code is now one file,
  `fuzz/fuzz_targets/cleanup.rs`, used by both targets.

### Review round 2 (of 0.1.0, tip `2b2e4c0`)

- No behaviour change: every name still comes from `ctx.secure_u64()` and from nothing else.
  `run()` is now a wrapper around a private `create_with(a, fs, io, draw, cancel)` that holds
  the `try_tempname_len` loop and takes its source of names as a parameter. The parameter is
  reachable only from this crate's tests — no option, argument or environment variable selects
  a draw — and it makes the loop's untested branches testable:
  `the_second_candidate_is_used_when_the_first_is_taken` (a taken first candidate costs one
  more attempt, for a create and for `-u`), `running_out_of_attempts_is_gnus_file_exists_error`
  (`TMP_MAX` attempts, then `File exists`, status 1 — measured against the reference) and
  `a_failed_draw_is_reported_like_a_failed_create` (round 1's entropy error, which was not
  reachable from a test then). `a_taken_name_is_retried` is renamed to
  `a_second_run_does_not_reuse_the_first_name`: it shows that two runs differ, not that the
  loop retried.
- Test hygiene: `src/run.rs`'s scratch directories are a `Scratch` guard whose `Drop` removes
  the directory (also on a failing test) and whose name includes the process id, as
  `applets/mkdir`'s do; `tests/uutils.rs::test_empty_tmpdir_env_var` removes the `/tmp` name
  each of its runs printed, because `TMPDIR=""` is the point of that test and the api-0.51
  scenario directory does not cover it. A `cargo xtask gate mktemp` run now leaves nothing
  named `mktemp`, `tmp.*` or `gvnix-mktemp-*` in `/tmp`.
- Merged `api-0.50` and `api-0.51`. `api-0.50` fixes `gvnix_sys::secure_random` in the shipped
  static binary, which was `CONTRACT_REQUEST.md` §2: G10 now passes on this branch. `api-0.51`
  gives every ported uutils test a `TMPDIR` inside its own scenario directory. The merges are
  the only changes outside `applets/mktemp/`; §1 (the `close(2)` result) stays open.
