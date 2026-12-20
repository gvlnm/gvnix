# `mktemp` notes

## Known differences from GNU

None for in-scope behaviour. Every case of the golden suites — 35 text, 46 errors, 20
structured, 13 pipeline, plus the 86 generated edge runs — all 174 rows of the GNU
differential matrix, and all 47 ported uutils tests match the pinned GNU coreutils 9.4 in
the reference container (`GATES.md` counts the text and pipeline suites twice, 70 and 26,
because G4/G7 run each case normally and with `GVNIX_TEST_FORCE_ROWS=1`) — including its option
rules (optstring `"dp:qtuV"`, so options are read after the TEMPLATE and `-V` is a version
alias while `-h` is an invalid option; `--` ends the options; unique long abbreviations;
`--tmpdir`'s value only with `=`, `-p`'s value is the next word however it starts), the
glibc wording and **exit 1** of every usage error, GNU's `quote()` (‘…') in every
diagnostic, the byte-for-byte text of a created path (kept separators, non-UTF-8 bytes),
the mode of what is created (0600/0700 minus the run's umask, checked at 022/077/777), and
the exact errno of every failure (`ENOENT`, `EACCES`, `EISDIR`, `ENOTDIR`). The counts are
in `GATES.md`.

The rules that the spec card's §7 does not spell out, checked against the 9.4 source and
pinned by cases:

- **Exit code 1, not 2, for every usage error.** `usage (EXIT_FAILURE)` (`mktemp.c:61-62`, `:101`,
  used by `:201`, `:286`), so `USAGE_EXIT = 1` (the trait default). A template diagnostic
  is a `die()`: `error (EXIT_FAILURE, 0, …)` (`:227-229`, `:252`, `:258`, `:273-275`, `:287-290`)
  prints the message and exits with no `Try 'mktemp --help'` line. `too many templates` is
  the one usage error that *does* print the `Try` line (`error (0, 0, …); usage (EXIT_FAILURE)` at `:208-209`).
- **The order of the checks** (`mktemp.c:222-297`): append `--suffix` and require the
  TEMPLATE to end in `X`; then the suffix separator; then the X count; then the `-t`/`-p`
  rejections. Two visible consequences: `mktemp aXX/b` answers `invalid suffix ‘/b’…`, not
  `too few X's` (`errors.yaml:mktemp-err-check-order`), and `mktemp --suffix=x aXX` quotes
  the *concatenated* TEMPLATE (`‘aXXx’`, `mktemp-err-suffix-count`).
- **The X run is found from the end**: `XXXXXX = &tmpl[len - x_len - suffixlen]`
  (`lib/tempname.c:228-237`), and `x_len` counts only the `X`s contiguous with the start of
  the suffix (`count_consecutive_X_s`, `mktemp.c:104-111`). So `XXX_XXX` keeps its first
  block literal, `--suffix=XX aXXX` produces `a` + 3 random + `XX`, and `XXX_XX` is an
  error.
- **A suffix ending in a separator is not a suffix containing one**: the test is
  `last_component (suffix) != suffix` and `last_component("b/") == "b/"`
  (`lib/basename-lgpl.c:29-50`). So `mktemp 'aXXXb/'` is not a usage error; it reaches
  `open()` and the answer is `Is a directory` (`errors.yaml:mktemp-err-eisdir`, measured).
- **`-u` and a missing directory.** `try_nocreate` (`lib/tempname.c:140-148`) only asks
  whether the name is taken: `mktemp -u -p /nonexistent` prints the name and exits 0
  (`text.yaml:mktemp-u-nonexistent-dir`), while an unsearchable directory is an `EACCES`
  error (`errors.yaml:mktemp-err-u-permission`), and a name that *is* taken is retried like
  any other collision (`src/run.rs:dry_run_creates_nothing`).
- **`-q` suppresses only the creation diagnostics** (`mktemp.c:308`, `:319`, `:335`): the
  template and option errors are still printed, and the failed create still exits 1 with no
  output.
- **`-t` reverses the priority**: `$TMPDIR` then `-p` then `/tmp`; without `-t` it is `-p`
  then `$TMPDIR` then `/tmp` (`mktemp.c:262-285`). An empty value is an unset one
  (`dest_dir_arg && *dest_dir_arg` at `:267`, `:279`; `env && *env` at `:265`, `:284`).
- **`file_name_concat`** (`lib/filenamecat-lgpl.c:47-90` with `last_component`/`base_len`)
  keeps the *last component* of the directory: `-p .//` → `./f…`, `-p //` → `//f…`,
  `-p ///` → `///f…`, `-p sub/..` → `sub/../f…`. Those rows are pinned as unit cases in
  `args::tests::concatenation_is_gnulibs` and through the reference by
  `text.yaml:mktemp-p-dir-with-slashes` and the `gnu-diff` matrix.
- **The name is printed before the buffer is flushed**, so a failure to print it removes the
  file that was just made and reports `write error: <strerror>` (`mktemp.c:328-338`). Our
  output is buffered, so `run()` flushes at that same point and then decides; measured
  against the reference for all four shapes (`-`, `-d`, `-q`, `-u`) — see
  `UPSTREAM.md` "Behaviour notes".
- **`POSIXLY_CORRECT`** changes the argument reading (glibc stops option parsing at the
  first operand), so `POSIXLY_CORRECT=1 mktemp aXXXX --suffix=b` is `too many templates`
  while `--suffix=b aXXXX` is fine. Measured and pinned
  (`errors.yaml:mktemp-err-posixly-correct{,-ok}`, `args::tests::posixly_correct_puts_the_template_last`).
- **If the entropy source fails we report it; GNU substitutes a clock.** `candidate` draws
  from `RunCtx::secure_u64` (api-0.49, `crates/gvnix-applet-api/src/ctx.rs:487-497`, which
  calls `gvnix_sys::secure_random` → `getrandom(2)` retrying `EINTR`,
  `crates/gvnix-sys/src/unix.rs:803-819`), and an error there is reported as a create
  failure (`failed to create file via template ‘…’: <strerror>`, status 1, silent under
  `-q`) with nothing created. GNU's `random_bits` returns false when `getrandom` fails and
  `try_tempname_len` then uses ersatz entropy from `clock_gettime`/`clock()` — "we are in a
  state of sin here" (`lib/tempname.c:92-118`; the caller at `:243-251`) — so GNU still creates a name.
  Guessing a temporary name is exactly what this applet is for, so we do not invent entropy
  the core could not read. On Linux this is not reachable in practice (`getrandom` blocks
  until the pool is seeded), and no test pins it: an applet cannot make `getrandom` fail.

## Random names (api-0.49, review round 1)

The X's come from `ctx.secure_u64()` — the operating system's CSPRNG — through
`gnu::mktemp_suffix`. They do **not** come from `ctx.rng()`, and no test or golden case may
assume a name is reproducible.

- Why: `RunCtx::rng` is a SplitMix64 whose output function is invertible, so one printed
  10-character name determines the generator's state and every following name of that run is
  predictable; `--seed`/`GVNIX_SEED` pinned it outright. Spec card §7 pitfall 2 asks for a
  secure generator and GNU draws from `getrandom` (`lib/tempname.c:92-97`).
- Measured at `b7eeaf4` (before) and at this commit (after), same command three times:
  ```console
  $ GVNIX_SEED=1 gvnix mktemp -u sXXXXXXXXXX        # before: the same name every time
  swHEmv5BZgK
  $ GVNIX_SEED=1 gvnix mktemp -u sXXXXXXXXXX        # after: three different names
  sfmPDC1GJUy
  spJMLDSPe6j
  sV4yahtND9q
  ```
- `--seed`/`GVNIX_SEED` are still accepted (they are core options) and still pin
  `ctx.rng()` for the applets that use it (`sort -R`, `shuf`); for `mktemp` they now change
  nothing. `src/run.rs::a_seed_does_not_pin_a_name` asserts that: two runs with
  `GVNIX_SEED=1` give different names, each of the right shape.
- What that means for tests: a name is checked by pattern or by a fixed *function* of it,
  never by its bytes. `text.yaml` and `pipeline.yaml` already used `expect.stdout_regex`
  (the harness anchors it, so a whole-row match also proves the row has exactly the fields
  matched). `structured.yaml` now does one of: match the whole JSONL line by pattern;
  project `length(line)` (the length of a name is fixed by the TEMPLATE, so `rows:` and
  `absent: [lineno]` still work); or project `line LIKE 't/tmp.__________'`, where SQL's `_`
  matches exactly one character — with the `___________` control case showing "exactly ten"
  and not "ten or more". Creating the file, its mode, and `-u` creating nothing stay in
  `src/run.rs` and in the ported upstream tests, which can stat the name they just learned.

## The retry loop is tested with a scripted draw (review round 2, Finding 4)

`run()` is a two-line wrapper around `create_with(a, fs, io, draw, cancel)`, which holds the
`try_tempname_len` loop and takes its source of names as a parameter. That parameter is for
tests only:

- `create_with` is private, and the only caller in the crate is `run`, which passes
  `|| ctx.secure_u64()`. `grep -n 'create_with' applets/mktemp/src` shows exactly those two
  places. Nothing in `args.rs`, the plan or the stage environment reaches it, so there is no
  way to run the shipped binary with a non-secure or repeatable source of names — round 1's
  Finding 1 stays fixed.
- Why the parameter is needed: without it the retry branches are unreachable from a test. Two
  runs of the same command draw independently, so the second hitting the first's name is a
  1-in-62³ (or 62⁴) chance; a seed would pin the name, which round 1 forbids. The three
  branches are therefore driven directly: `the_second_candidate_is_used_when_the_first_is_taken`
  (the `AlreadyExists` → next-attempt branch, `lib/tempname.c:258-265`, for a real create and
  for `-u`), `running_out_of_attempts_is_gnus_file_exists_error` (`ATTEMPTS` attempts, then
  gnulib's `errno = EEXIST` at `lib/tempname.c:268-270`; the reference's words and status were
  measured by filling all 62³ names of a 3-X template: `mktemp: failed to create file via
  template ‘…/tXXX’: File exists`, exit 1), and `a_failed_draw_is_reported_like_a_failed_create`
  (round 1 called the entropy error "not testable from an applet"; with the parameter it is).
  `a_taken_name_is_retried` was renamed to `a_second_run_does_not_reuse_the_first_name`, which
  is what that test actually shows.
- The tests know which name a draw gives by calling the same core generator the applet calls
  (`gnu::mktemp_suffix(x_len, &mut || DRAW_A)`) — no name is hard-coded, and the assertions
  hold for any alphabet order the core uses.

## Leaving nothing behind (review round 2, Finding 3)

- `src/run.rs`'s scratch directories are a `Scratch` guard: the name carries
  `std::process::id()` (as `applets/mkdir/src/run.rs:597-601` does) so two runs cannot
  collide, and its `Drop` calls `remove_dir_all`, which also runs when the test panics.
- `tests/uutils.rs::test_empty_tmpdir_env_var` sets `TMPDIR=""` on purpose, so its two runs
  answer the host's `/tmp` fallback rather than the scenario directory that api-0.51 gives
  every other ported test; each run removes the name it printed. No other ported test names
  `TMPDIR` `""` or an absolute host path (`grep -n 'env(TMPDIR' tests/uutils.rs`: the values
  are `.` or the scenario's own directory).
- Ad-hoc work for this applet goes under `target/scratch` or into a `mktemp -d` removed in the
  same command, and the list of what was made is given before finishing. Round 1's proof only
  counted entries *newer* than the mark, which is how nine old `/tmp/fz*` directories survived
  unnoticed until the reviewer removed them.

## `--dry-run` is claimed (04 §8)

GNU's `-u` long name is `--dry-run`, which the core reserves (docs/04 §8 lists `dry-run`
among the exact reserved names). The spec card's §2 puts `-u, --dry-run` in scope, so the
applet declares it and claims it: `const CLAIMED_OPTIONS: &'static [&'static str] =
&["dry-run"]`. Before the `--gvnix` marker the name is ours (GNU's meaning); after the
marker the core's `--dry-run` works as usual. `structured.yaml:mktemp-claimed-our-dry-run`
and `mktemp-claimed-core-dry-run` pin both halves, and `lib.rs::dry_run_is_claimed` pins
the claim itself. Without the claim, `cargo xtask lint-applet mktemp` reports
`--dry-run` as a reserved option and the option cannot be implemented as the card asks.

## Performance (spec card §10: G10 waived, one timing for information)

`cargo xtask bench mktemp` (release binary, static non-PIE, in the reference container,
hyperfine with 3 warm-ups and 10 runs, against GNU 9.4). The host is shared and busy, so the
rows below are three separate runs of the same three cases, with the machine's load
average at the time. Every case is ~0.5-1.5 ms in total, which is process startup on both
sides: the applet's own work is one `open`/`mkdir` and one line.

| Run | load average | `mktemp -p . fXXX…` | `mktemp -d -p . dXXX…` | `mktemp -u -p . uXXX…` |
|---|---|---|---|---|
| 1 | not recorded | 1.27 ms vs 1.27 (×1.00) | 1.51 vs 1.12 (×1.35) | 0.71 vs 0.58 (×1.22) |
| 2 | 10.3 (read just after) | 1.44 vs 0.93 (×1.55) **over** | 1.74 vs 1.09 (×1.60) **over** | 1.10 vs 1.14 (×0.97) |
| 3 | 17.5 (read just after) | 0.80 vs 0.56 (×1.41) | 0.78 vs 0.57 (×1.37) | 0.63 vs 0.59 (×1.07) |
| 4 (the run `GATES.md` reports) | 18.1 | 0.99 vs 0.83 (×1.20) | 0.77 vs 0.56 (×1.37) | 0.69 vs 0.51 (×1.34) |

RSS was the same in all three: 5632 KiB against GNU's 1536-1792 KiB, inside the limit
(2× GNU + 8 MiB = 11-12 MiB). The wall ratio for any single-shot gvnix command here is
dominated by startup, not by the applet: measured in the same container with 300 runs, the
gvnix binary's `sleep 0` is 825 µs against GNU's `sleep 0` at 603 µs (×1.37), and its
`mktemp -u` at 1.1 ms against GNU's 546 µs — so the ±40% swing between runs is load, and
the honest figure for this applet is "the same as any other gvnix applet of this size".
That is also why the card waives G10: there is no algorithm here to measure. Nothing in
the applet grows with a number rather than with the data: the generated `edge-huge` rows
(huge operands, `--suffix=` and `--tmpdir=` values) and `mktemp-bounded-mem` (1 GiB
offered to a stage that reads nothing) all stay inside the 64 MiB growth limit G9 requires.

### CI results for G10 (recorded because CI was red on this gate alone)

*Answer (round 1): accepted — the card waives G10, and `xtask gate` honouring "waived" is a
core tooling follow-up (Claude). The rows stay as they are.*

**Review round 1 added a different G10 failure, and this one is not noise: the benchmark
cannot run at all.** `xtask bench` mounts the *shipped* Linux binary (release profile
`lto="fat"`, `codegen-units=1`, static non-PIE, `xtask/src/ws.rs:238-248`) into the
reference container, and in that binary `gvnix_sys::secure_random`'s call to the C symbol
`getrandom` is bound to address 0 — there is no definition of it in the link — so every
`mktemp` run and every `sed -i` SIGSEGVs (`si_code=SEGV_MAPERR, si_addr=NULL`). G10 reports
`benchmark did not run:` with an empty message. Measured at `34860b0` + this branch: dynamic
release works, static without fat LTO works and contains `W getrandom`, static with fat LTO
contains no `getrandom` at all and faults; `strace` shows the applet's
`getrandom(…, 8, 0)` line present in the working build and absent in the broken one, right
before the `openat` of the create. Re-running the gate at load 13.9, at load 6.2 and again at
the final tree (load 11.0, read again 5.2) gives the same failure, so it is not the machine.
With `crates/gvnix-sys/src/unix.rs:808`
changed locally to `libc::syscall(libc::SYS_getrandom, …)` (not committed — it is the core's
to make, see [CONTRACT_REQUEST.md](CONTRACT_REQUEST.md) §2) the same three rows pass at
×1.22 / ×1.31 / ×1.24, which is what this applet measures on any other branch: the applet is
not slow, the shipped binary just cannot draw a name. Until the core fixes it, every gate
except G10 is green and G11 shows as NOT RUN in `GATES.md` only because G10 failed; run on
its own it passes.

| CI run | tip | finished | load avg (read just after) | `mktemp-file` | `mktemp-dir` | `mktemp-dry-run` | result |
|---|---|---|---|---|---|---|---|
| 1 | `e03e28a` | ~05:32 (its result file was replaced by run 2) | 15.5 | 0.95 vs 0.69 (×1.38) | 1.02 vs 0.67 (×1.52) | 0.64 vs 0.58 (×1.10) | **FAIL** (dir) |
| 2 (a CI retry, same tip) | `e03e28a` | 05:43:34 | — | 1.43 vs 0.97 (×1.48) | 1.08 vs 0.84 (×1.29) | 0.66 vs 0.58 (×1.14) | **green** |
| 3 | `57a5b2b` | 05:56:33 | 14.1 | 1.16 vs 0.90 (×1.28) | 1.14 vs 0.65 (×1.75) | 0.74 vs 0.67 (×1.10) | **FAIL** (dir) |
| 4 (a CI run on demand) | `a39a038` | 06:14:54 | 10.4 | 0.69 vs 0.53 (×1.31) | 0.73 vs 0.58 (×1.26) | 0.67 vs 0.52 (×1.29) | **green** |
| local full gate | `6e1a6c4` | 05:51:47 (while run 2 was still going) | 21.6 | 0.79 vs 0.70 (×1.13) | 0.88 vs 0.67 (×1.31) | 0.91 vs 0.64 (×1.42) | **PASS** |

Every gate except G10 is green in every run, locally and on CI. Runs 1-4 are the same code
and the same three rows: `file` measured ×1.38, ×1.48, ×1.28, ×1.31 and `dir` ×1.52, ×1.29,
×1.75, ×1.26. In run 3 the same process measured 1.14 ms for `-d` and 0.74 ms for `-u` — the
two rows differ by one `mkdir` versus one `open` — and the `-d` row measured 0.88 ms locally
minutes later. So the failing number
is the timing of a 0.7-1.2 ms process on a machine at load 14, not a property of this
applet: the applet-side work is one syscall and one line of output. `applet/echo` (×1.13
at load 6.2, ×1.27 at load 9.8), `applet/fold` (×1.01-1.30), `applet/nl` (**FAIL** at
×1.01, with GNU's own time swinging between 1.21 ms and 2.90 ms across four runs) and
`applet/basename` (three consecutive failures, then green on the same commit after
a CI retry) show the same distribution. For review: either re-run CI for this tip
until the window is quiet, or treat the card's "G10 waived" (§10) as covering this gate.

## Open questions — with the review's answers (round 1, of tip `b7eeaf4`)

1. **Is claiming `--dry-run` the right resolution?** *Answer: approved — `CLAIMED_OPTIONS`
   exists for exactly this (04 §8); both `structured.yaml` cases stay.* It is the only way
   spec card §2 can be met (see above), but it makes this the first applet to use
   `CLAIMED_OPTIONS`, and it
   means `gvnix mktemp --dry-run` is not the core's `--dry-run`. Alternative: refuse
   `--dry-run` and support only `-u`, which contradicts §2. Proof of the mechanism:
   `04 §8` ("an applet whose real command line already uses one of the exact reserved
   names lists it in `const CLAIMED_OPTIONS`"), `lint-applet` otherwise failing, and the two
   golden cases named above.
2. **`gvnix actions`/`gvnix describe` see an empty stage environment**, so the `Path` resource
   they report for an invocation that resolves its directory from `$TMPDIR` is `/tmp`, not
   the environment's value:
   ```console
   $ TMPDIR=/some/dir gvnix actions mktemp -t f.XXXX | grep path
             "path": "/tmp"
   ```
   *Answer: a core follow-up (Claude) — no applet change.*
   `parse()` does read the environment (`ParseCtx.env`, api-0.24) and a real run resolves
   `$TMPDIR` correctly (`text.yaml:mktemp-t`, `errors.yaml:mktemp-actions-tmpdir-empty`
   pin both). Nothing in `applets/mktemp/` can change this; noted in case the core wants to
   pass the environment to `actions`/`describe` as it does for a run.
3. **A query can still ask for `lineno`** on this stage, even though the mask presents only
   `line` (spec card §4.1):
   ```console
   $ gvnix mktemp -p . fXXX --select lineno --emit jsonl
   {"lineno":1}
   ```
   *Answer: as intended — the same as `echo` and `realpath`.*
   The rows for a text-producing stage are built by the core from the byte stream it
   emits, and that decoder numbers them. `echo` has the same mask and the same behaviour;
   no `mktemp` case asserts it, in case the intended answer is a plan-time error instead.
4. **`-u` declares the write.** Spec card §5 maps `mktemp.create` (Write) to *every*
   argument vector, so `-u` declares it too, and a policy that refuses writes answers 126
   without printing a name (`errors.yaml:mktemp-auth-denied` uses `-p sub fXXX`).
   *Answer: approved as the card says — and conservative under a deny policy.* Measured
   for `-u` as well; only the card's "always" is implemented. If the intent is that `-u`
   needs no authorization, the card's §5 row should say so.
5. **A failing `close()` after creating the file** is a create error for GNU
   (`mktemp.c:317`); `AuthFs::open_write` returns a `WriteHandle` whose close happens
   on drop with no error reported (`crates/gvnix-applet-api/src/fs.rs:70-92`). Filed as a
   small [CONTRACT_REQUEST.md](CONTRACT_REQUEST.md); not needed for any gate.
   *Answer: deferred; the core follow-up is `WriteHandle::close() -> io::Result<()>`
   (Claude), and the request stays open.* The applet keeps relying on the handle being closed
   on drop, which is the point GNU's `close (fd)` occupies.

## Fuzz targets (G9)

`fuzz/fuzz_targets/*` are the generated ones with one addition each: after a run that printed
a name, the target removes that name — in one shared file, `fuzz/fuzz_targets/cleanup.rs`,
used by both targets so they cannot drift apart. `mktemp`'s effect *is* a file, and libFuzzer
runs hundreds of thousands of iterations — the first G9 run, with the generated targets,
left **3 807 662** empty `tmp.*` files in the host's `/tmp` (counted with
`find /tmp -maxdepth 1 -name 'tmp.*' | wc -l`; cleaned afterwards). The removal is relative
to `GVNIX_TEST_CWD`, which is what `RunCtx::cwd()` is under `xtask fuzz` (06 §2). The
`fuzz_input` target additionally uses the bytes as the TEMPLATE — `mktemp` reads no input
port, so the generated shape alone would only ever reach the default-TEMPLATE path (the
same adaptation `echo` and `sleep` made, whose cards also describe no input). Both targets
still feed the bytes on stdin, which the stage must ignore without reading it.

**Review round 1, Finding 2: the per-run removal did not work for names ending in white
space.** It took the printed name with `str::trim_ascii_end()`, which also strips trailing
spaces and tabs — and those are ordinary name bytes here (`--suffix=$'\t\t'`, a TEMPLATE
ending in ` XXX `). Measured: such a run prints `./g erV^I^I` (`cat -A`), so the path the
old code removed, `./g erV`, was never the file that had been created. The audit found
**124 850** empty files and directories with fuzzed names in `/tmp`, about 33 000 of them
made after the first cleanup commit; the reviewer removed them by hand. `cleanup.rs` now
strips exactly one trailing `b'\n'` (GNU's `puts`, `mktemp.c:328`) and resolves the name the
way the stage did: as printed if it is absolute, under `GVNIX_TEST_CWD` if it is relative.
The core helps from api-0.49 — `testing::run` gives the stage `TMPDIR=$GVNIX_TEST_CWD` and
`xtask fuzz` deletes that scratch directory after the run (`docs/CHANGELOG.md`, api-0.49) —
but the per-run removal stays: one 600 s run would otherwise fill a single directory with
millions of entries, and removing the directory would be the only cleanup. The counts that
prove the fix are in `PR.md` ("Review round 1").

## Other things checked and found to match (no test needed)

- `mktemp -p '' -t f.XXXX` and `TMPDIR= mktemp -t f.XXXX` both use `/tmp` (empty is unset).
- `-p` and `--tmpdir` are one option: the last of the two wins, and a bare `--tmpdir`
  resets the value (`upstream::tests::options_model`, `text.yaml:mktemp-p-then-tmpdir`,
  `mktemp-tmpdir-then-p`).
- A candidate name that already exists is retried; the second name is another draw
  (`src/run.rs::a_taken_name_is_retried` — no seed is involved: nothing about the retry
  depends on the generator). The attempt bound is
  `TMP_MAX = 238_328` from `lib/tempname.c:198-213`, and running out reports `EEXIST`.
