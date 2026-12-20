# `chmod` notes

Reference: GNU coreutils 9.4 in `gvnix-gnu-ref:02f2fcaa4b95`, and the unpacked
`coreutils-9.4.tar.xz` sources cited by file and line (`src/chmod.c`, `lib/modechange.c`,
`lib/root-dev-ino.h`, `lib/stat-macros.h`). Everything not cited is **measured** with
`cargo xtask gnu-run chmod -- …` or `cargo xtask golden chmod --record-from-gnu <id>`.
Upstream reuse (what was taken from uutils `0.12.0` and what was not) is in `UPSTREAM.md`.

## How it works

The behaviour is the reference's, and the reference is a C program of 571 lines with three
engines behind it: glibc's `getopt` for the arguments, gnulib's `mode_compile`/`mode_adjust`
for the mode, and `fts` for `-R`. Each of those is the core's job, not this applet's:

* **The mode** is `gnu::parse_gnu_mode(spec, st_mode, umask)` (`crates/gvnix-applet-api/src/
  gnu/mode.rs`), which *is* gnulib's `mode_compile` + `mode_adjust` (04 §4). It is called
  once **per file**, with that file's own `st_mode` *including its type bits* — that is what
  makes `X` mean "execute if a directory or already executable" (card §7.3) and what makes an
  octal mode leave a directory's inherited setgid alone (`chmod-directory-setgid`, measured).
  The run's umask comes from `RunCtx::sys().umask()` (04 §4); it is what a clause with no
  `ugoa` part is filtered through (card §7.1). Splitting the specification on `,` and calling
  a parser per clause — upstream's shape — would apply the umask and gnulib's `omit_change`
  rule against a base that changes between clauses.
* **The arguments** are glibc's, not clap's, wherever the two differ. GNU's optstring puts
  the mode letters (`rwxXstugoas+=` and digits) in as short options with *optional* arguments,
  so `chmod -w f`, `chmod -vc755 f` and `chmod -w,-r f` name a mode, not an option, and
  `chmod -Z f` gets glibc's `invalid option -- 'Z'`. `parse()` reads the raw argument list
  (`ParseCtx::args`, 04 §2 item 3) to reproduce what glibc decided before clap sees anything;
  `src/upstream/chmod.rs` (adapted from upstream's `extract_negative_modes`) is the part that
  finds a mode written as an option, joins several with `,` and records the last `-c`/`-v`
  and the last `--[no-]preserve-root`, which is what GNU's option loop does
  (`chmod.c:395-451`).
* **The walk** is `fts` opened `FTS_COMFOLLOW | FTS_PHYSICAL` (`chmod.c:571-573`), not
  upstream's own recursion: an operand that is a symbolic link is followed and reported under
  the operand's name (`chmod-symlink-operand`), a link *inside* the tree is left alone
  (card §7.2, `chmod-R-symlink-dir-operand`, `chmod-edge-loop`), entries come in the order the
  file system returns them (`chmod-R`, `chmod-err-permission`), and the names printed are
  spelled from the operand as the user wrote it, runs of slashes included
  (`fts_name` in `run.rs`; `chmod-R-trailing-slash`). Failure cases are the `fts` ones:
  `FTS_NS` → `cannot access 'x': <errno>`, `FTS_DNR` → `cannot read directory 'x': …`,
  `FTS_ERR` → the name alone, `FTS_SLNONE` → `cannot operate on dangling symlink 'x'`.
* **Nothing the walk found is reached by path.** The walk keeps one handle per level
  (`AuthFs::open_dir`, `DirHandle::open_dir_at`, api-0.53), lists it with
  `DirHandle::entries` and sets each entry's mode with that parent's
  `DirHandle::set_mode_at` (api-0.55); the read-back stat for `-c`/`-v` is
  `metadata_at(name, false)` on the same handle. A name is therefore resolved relative to an
  open descriptor and never through a symbolic link, so a directory renamed and replaced by a
  link while `chmod -R` runs cannot send a later `chmod` out of the tree. Changing by path
  could, and did: the review's race script (not shipped) measured 8,362 of a
  victim's 20,000 files at mode 777 where GNU changed none; at this tip the same race prints
  `victim files changed 0/20000` for every run, with GNU's exit status. Only an **operand** is
  reached by path (`AuthFs::set_mode(p, new, true)`), because GNU follows a link named on the
  command line. The *spelling* in the messages and the `-v`/`-c` lines is still the path built
  from the operand, in both cases (pitfall 5): the reference prints `fts_path`, not what the
  descriptor resolved to.
* **`change()` never skips the `chmod(2)`** when the bits are already what was asked
  (`chmod.c:313-326`): a call that changes nothing can still fail, and GNU
  reports that (`chmod-failed-chmod`). When the *requested* mode has unusual bits and the run
  is reporting, GNU reads the mode back (`mode_changed`, `chmod.c:120-145`) because the system
  may have cleared them — the value printed stays the one asked for, only the "changed" answer
  comes from the new stat; that is what `changed` in the schema means, and it is why the extra
  stat happens only under `-v`/`-c`.

## Known differences from GNU

One, and it is the same in every applet:

1. **`--help` and `--version` print gvnix's text**, as in every applet. The *descriptions* are
   GNU's word for word (`chmod.c:453-478`), in GNU's `long_options` order, which is also the
   order of glibc's ambiguity list: `--r` and `--v` produce
   `option '--r' is ambiguous; possibilities: '--recursive' '--reference'` and
   `… '--verbose' '--version'` here and in the reference, byte for byte (verified by hand; not
   a `gnu-diff` row, since `--help`/`--version` text is ours). The layout around them —
   `Options:`/`Arguments:` sections, and the trailing `Each MODE is of the form …` line,
   which *is* GNU's whole grammar (`[-+=][0-7]+` included, and the core parses that form since
   api-0.55, so nothing is promised there that we do not do) — is clap's.

The three that were here when this branch was written are closed, and all four
`CONTRACT_REQUEST.md` entries are answered (the table at its top says which release answered
what):

* the `[-+=][0-7]+` mode form is parsed by `gnu::parse_gnu_mode` (api-0.55, checked against
  `/usr/bin/chmod`): `chmod -7 f`, `chmod +0004 f`, `chmod =777 d` work, and six `gnu-diff`
  rows and upstream's `test_chmod_octal` in full say so;
* **a directory the run itself blinds is not, and never was, a difference.** The note here
  claimed the reference descends into it anyway; re-measured in the reference container with
  the case's own fixture, GNU answers `cannot read directory 'd': Permission denied` and exit
  1 — its `fts` opens a directory only after returning it, so that open is attempted after
  the `chmod` too, exactly as ours is. `chmod-err-blinded-directory` is now recorded from the
  reference and its `skip_gnu` is gone. What api-0.55's `DirHandle::entries` does close is the
  other half of the old note: a `0600` directory is listed through the descriptor and only the
  entries' stats fail, which is the reference's shape — and now ours by construction, not by
  the choice of a path listing (`chmod-err-permission`);
* the umask of a test run is fixed (xtask runs the host side with the reference's `022`,
  `xtask/src/exec.rs:119` `REF_UMASK`), so the `new permissions are …` words are golden
  (`chmod-umask-diagnosis`, `chmod-umask-diagnosis-verbose`,
  `chmod-umask-no-diagnosis-after-double-dash`) as well as pinned at other umasks by the unit
  tests and by the ported upstream tests, which set one
  (`UCommand::umask`, `crates/gvnix-test/src/util.rs:1717-1723`):
  `test_chmod_error_permissions`, `test_umask_conflict_reported_only_for_option_like_mode`,
  `test_chmod_umask_surprise_keeps_the_verbose_note`.

Everything else measured is identical:

- `cargo xtask gnu-diff chmod`: **208 cases** (104 argument vectors × the `tree` directory
  and a plain file), 208 identical in stdout, normalized stderr and exit status.
- `cargo xtask golden chmod`: text 37, errors 17, structured 21, pipeline 10, edge 82 — every
  non-`skip_gnu` expectation recorded from the reference.

## Deliberate choices, and where the card is not followed

1. **The schema's mode fields are `Mode`, exactly as the card's table says.** The note here
   used to claim that card §4 wants `Text` (octal, no leading zero) and that the hub's `Mode`
   (api-0.37, 04 §5: `mode | Mode | permission bits (UNIX)`, an entry whose stated reason is
   `chmod`) contradicts it. Checked at this tip, the card's §4 table itself says `Mode` for
   `old_mode` and `new_mode`, and it has said so since the card was seeded
   (`git log -S'Text (octal' -- docs/applets/chmod.md` is empty): there was no Text column to
   choose, and the disagreement was my misreading — the "no leading zero" wording is the
   §9/§11 rendering advice, not a field type. The review's answer stands on its own terms,
   which is how this works: the card is the spec, and a published schema is append-only, so the
   table is what has to be read. `the_schema_is_the_spec_card_table` pins ours against it;
   `--emit jsonl` emits `"old_mode":420`, `--select` emits `384 420`, and GNU's own
   `0644 (rw-r--r--)` is what the `TextFormatter` prints for text (04 §9).
2. **`path` is only "computed" under `-v`/`-c`.** The card's §4.1 says every field is present
   with `-v`/`-c`, and without them *no* field is: a `chmod` run that is not reporting emits no
   rows at all. So `chmod 755 a --select path` is a plan error (`chmod-select-no-verbose`,
   `chmod-sql-no-verbose`) rather than a row. That is the card's own table applied strictly.
3. **`-R` asks the policy before entering a directory it discovered.** 04 §4 and G8.6 make a
   runtime-discovered path go through `authorize_path`, and the check is done per directory
   before descending (`run.rs`, in `walk_handle`). Both path tests the API has are prefix tests
   on a resolved path (`auth.rs:93-112`) and the walk follows no symbolic link, so nothing
   under a refused directory could be allowed; under an allow-all policy — every test here, and
   the shell — the answer is always yes and nothing observable changes. In the fuzz sandbox this
   is the difference between a bounded run and a walk of the whole root filesystem: the seed
   corpus reaches `chmod -R <mode> /` without mutation (the option's own help text is in it),
   and G9 gives 5 s per input. Test: `a_policy_that_denies_a_subtree_prunes_the_walk`.
   **Review round 1: keep it**, and keep the unit test (open question 1's answer). The refusal
   is reported before the prune — the directory's own `chmod` and its error line come first,
   so nothing is skipped silently.
4. **`-H`, `-L`, `-P`, `--dereference`, `--no-dereference` are not in the option table.**
   Upstream inherits them from `uucore::perms::common_args`; GNU's `chmod` has none of them —
   measured `chmod -H 755 f` → `invalid option -- 'H'`, and we print the same. Card §3 lists
   the options in scope and they are not among them. Every upstream test that needs them is
   excluded with that reason (UPSTREAM.md).
5. **`-` is a file named `-`, and `chmod` with no file operand is an error.** Card §4 gives
   no input port ("Input: None"), which is what `AppletMeta` declares, and the reference
   behaves the same way: `chmod 600 -` changes the file named `-`, and `chmod 600` with a pipe
   attached is `missing operand after ‘600’` (measured) — `chmod` never reads paths from
   standard input, unlike the tools whose `File` operand port treats `-` as stdin (04 §4). Rows:
   `chmod-dash-file` in text, `chmod-edge-no-operand-dash`/`chmod-edge-many-dash-operands` in
   edge, and the `missing operand` rows of `gnu-diff.yaml`.
6. **Windows: nothing is emitted for the mode.** Card §6 says `windows.rs` maps `u-w`/`u+w` to
   the read-only attribute. There is nothing to map: `AuthFs::set_mode` and the `Mode` fields
   are platform no-ops there (04 §5: `Mode` is UNIX-only, `platforms = UNIX`), the reference is
   Linux, and an invented message has nothing to be compared with. The five `src/platform/`
   files carry only `path_from_bytes`/`path_prefix` (`unsafe` + `// SAFETY:`, allowed only
   there, 04 §6/§7). `cargo check` for `x86_64-pc-windows-msvc`, `x86_64-pc-windows-gnu` and
   `aarch64-apple-darwin` is clean (G1).

## G6: how each category is shown

| Category | Case(s) | What the case checks |
|---|---|---|
| G6.1 normal | `chmod-octal`, `chmod-symbolic`, `chmod-multi-operand`, `chmod-plus-x-umask`, `chmod-X`, `chmod-R`, `chmod-v`, `chmod-c`, `chmod-v-c-combined`, `chmod-v-before-c`, `chmod-reference` | the recorded GNU bytes for each mode form and each reporting flag, including which of `-c`/`-v` wins when both are given |
| G6.2 boundary | `chmod-option-mode-then-file`, `chmod-after-double-dash`, `chmod-dash-file`, `chmod-empty-operand`, `chmod-usage-bad-option`, `chmod-reference-and-mode`, `chmod-reference-missing`, `chmod-reference-is-a-symlink`, `chmod-edge-usage-empty-modes`, `chmod-edge-mode-like-names`, `chmod-edge-reference-itself`, `chmod-edge-same-file-twice`, `chmod-edge-many-clauses`, `chmod-edge-many-option-modes` | the argument layer where glibc and clap differ (with the umask's own limit on a no-`ugoa` clause recorded in `chmod-edge-many-option-modes`), and the empty/odd operand cases |
| G6.3 error | `chmod-invalid`, `chmod-err-missing-file`, `chmod-err-missing-several`, `chmod-err-permission`, `chmod-err-permission-dangling-chain`, `chmod-err-silent`, `chmod-err-usage*`, `chmod-dangling-symlink`, `chmod-dangling-silent`, `chmod-unreadable-dir`, `chmod-parent-no-search`, `chmod-failed-chmod`, `chmod-preserve-root*`, `chmod-umask-diagnosis*`, `chmod-umask-no-diagnosis-after-double-dash` | one case per message in `chmod.c`: `FTS_NS`, `FTS_DNR`, `FTS_ERR`, `FTS_SLNONE`, `chmod`'s own errno, the root failsafe's two lines, the umask diagnosis (and the `--` case where it is *not* printed), and the exit status with and without `-f` |
| G6.4 structure | `chmod-jsonl`, `chmod-jsonl-unchanged`, `chmod-jsonl-no-verbose`, `chmod-jsonl-walk`, `chmod-select`, `chmod-select-rename`, `chmod-describe*`, `chmod-edge-many-files` | rows in the walk's order with the four fields; `describe`'s `present` mask with and without `-v`/`-c`; projection and renaming |
| G6.5 routes | `chmod-route`, `chmod-err-route`, `chmod-err-route-eacces`, `chmod-route-by-unknown-field` | changed and unchanged rows to different ports; an error record routed with its `errno` and `code` (04 §8) |
| G6.6 SQL | `chmod-sql-1`, `chmod-sql-not-changed`, `chmod-sql-2`, `chmod-sql-count`, `chmod-sql-no-verbose` | `WHERE` on the Bool, `SELECT`/`ORDER BY`/`LIMIT` over the `Mode` fields, an aggregate, and the same field error through `--sql` |
| G6.7 unknown field | `chmod-unknown-field`, `chmod-select-no-verbose`, `chmod-sql-no-verbose` | a field the schema has, and a field it does not, both refused at plan time with the column position |
| G6.8 pipeline | the whole `pipeline` suite (10 cases) | see the header of that file: `chmod` reads no port, so as a middle stage it drops its input and passes on only its `-v`/`-c` lines — compared live against the same pipeline run by `sh` with GNU tools in the reference container. G7.3's "1 GiB streamed through" cannot be streamed by a stage that reads nothing, so `chmod-bounded-mem` keeps the shape (a 1 GiB unread upstream edge) and asserts the contract: right bytes, no hang, flat RSS. `chmod-early-close` is the reader that stops after the first line; `chmod-pipefail`/`chmod-no-pipefail` are the status rules; `chmod-cancel` and `chmod-panic-isolation` are `skip_gnu`. |
| G6.9 G10 | `benches/bench.yaml` | see "G10" below |

## G10 numbers

`chmod-1` — the card's benchmark, `chmod -R u+w {corpus:tree-10k}` (10 100 files in 1000
directories) — **runs**: `benches/bench.yaml` gives it `writable: true` (xtask `c124b6f`,
docs/06-testing.md §9), which copies the corpus item under `/work` and restores it before
every timed run and every RSS run, so the command is measured on a tree it may write. Both
rows of the card's table are measured by the gate, and `GATES.md` is the record of the last
run; the one before the review round's code changes was `chmod-1` 64.93 ms against GNU's
58.49 ms (**x1.11**, limit x1.5) with 5120 KiB RSS (limit 11 776 KiB), and `chmod-2`
0.67 ms against 0.50 ms (x1.34). The work is 10 100 `chmod(2)` calls and a directory walk;
the gap is the walk's per-entry resolved-path checks, nowhere near the threshold.

### Before xtask could run it (the hand measurement, kept for the record)

Measured by hand on a **writable** copy of the same tree inside the reference container
(`hyperfine --warmup 3 --runs 10`, one copy per command, both sides under the same load;
run twice, at load average 10–13 and at 6.6–8.8), while the harness still mounted every
corpus read-only and hyperfine refused a command that exited non-zero:

| command | mean wall | peak RSS |
|---|---|---|
| `gvnix chmod -R u+w t2` (10 100 files) | 81.1 ms / 86.3 ms | 5632 KiB |
| `chmod -R u+w t1` (same tree) | 70.0 ms / 74.4 ms | 1792 KiB / 1536 KiB |

×1.16 wall both times, against a 1.5 limit; 5632 KiB against 2×1536 + 8 MiB = 11 264 KiB.

`chmod-2` (`chmod u+w /home/ubuntu` — the only file in the image the run's uid owns) passes
both thresholds in every run:

| run | wall | peak RSS |
|---|---|---|
| load 14.4, `cargo xtask gate chmod` | 0.74 ms vs GNU 0.56 ms (×1.34) | 5632 KiB vs 1792 KiB (limit 11 776) |
| load 7.5, `cargo xtask bench chmod` | 0.65 ms vs GNU 0.51 ms (×1.28) | 5632 KiB vs 1536 KiB (limit 11 264) |

`chmod` reads no input, so memory is bounded by the operand list; `chmod-bounded-mem`
(G7.3) keeps a 1 GiB unread edge from turning into a buffer, and
`chmod-edge-many-operands`/`chmod-edge-many-files` are the analogous bounds at the applet
level.

## Open questions, and the review's answers (round 1)

1. **Should `-R` stop at a policy refusal, or report every file under it?** *Answered: keep
   the prune, and keep its unit test.* The directory's own `chmod` is refused and reported
   before the prune, so nothing is skipped silently; the G9 budget stays reachable. Recorded in
   "Deliberate choices" 3.
2. **The `[-+=][0-7]+` form and the `--help` line that promises it.** *Answered: the core grew*
   (api-0.55, `an_operator_with_an_octal_mask_is_gnus`), so nothing is promised that we do not
   do, and GNU's full grammar line stays in `--help` verbatim. FINDING 3 took the tests with it.
3. **`chmod.set_special`'s trigger is the specification, not the file.** *Answered: accepted* —
   `actions()` is pure (04 §2), so it runs before anything is statted and nothing about the
   target has been stated; the widest any file can reach is the sound answer, and an over-ask is
   the safe direction (a plan that asks for `Admin` and changes nothing is a smaller error than a
   plan that misses a setuid it will perform). `USAGE.md` §7 now says so where the actions are
   described.
4. **The card's `Text` column for the mode, vs the hub's `Mode`.** *Answered: the card is the
   spec and a schema is append-only, so read the card's table.* Done — and the table says
   `Mode`, which is what the code has and what 04 §5 and api-0.37 require; the `Text` claim in
   "Deliberate choices" 1 was my misreading of the card's §9/§11 rendering notes, and is
   corrected there.
5. **`chmod-err-blinded-directory`: a recorded known difference, or work around the core?**
   *Answered by FINDING 1: neither was needed.* Re-measured, the reference answers what we
   already printed; the case is recorded from it and the `skip_gnu` is gone. See "Known
   differences from GNU".

Two that the review did not take up, unchanged:

* **The `tree` corpus item and `-R` ordering.** The corpus tree is built once and shared, and
  `-R` output order is `readdir` order, which is the file system's. `chmod-R` and the walk
  cases therefore assert *sets* of lines in the fixtures they own and rely on the order only
  where the fixture is created by the case itself; the gnu-diff rows compare the order
  directly, both sides on the same copied tree, and that is where the order is really pinned.
  If the hub ever fixes a `readdir` order for corpus trees, the rows will not care.
* **A denied `chmod` message is the policy's text, not an errno's.** A refusal from the
  sandbox or a grant reaches the applet as an `io::Error` with kind `PermissionDenied` and the
  policy's own string (`fs.rs:255`), so `changing permissions of 'x': permission denied by the
  test sandbox: …` is what a confined run prints. Real `EACCES`/`EPERM` from the file system
  keep GNU's wording, and `run.rs` distinguishes them by `raw_os_error() == Some(EACCES)` for
  the `cannot access`/`cannot read directory` split, as `chmod.c` does. Nothing here changes
  the reference output; it is only visible in `skip_gnu` sandbox cases.

## Notes for the reviewer

- The five report lines (`-v`, `-c`, the two dangling-symlink diagnoses, the umask
  diagnosis) are written by `text::ChmodText` as rows rendered through the applet's
  `TextFormatter` (04 §9). The `-v`/`-c` lines quote the name with
  `QuoteStyle::ShellEscapeAlways` (GNU's `quoteaf`, `chmod.c:151-199`) and the error records
  with `QuoteStyle::Locale` (GNU's `quote`): that is why `mode of '# a b' changed …` carries
  quotes while `cannot read directory d/no-x: Permission denied` does not, and why a name with
  a newline becomes `$'a\nb'` (`chmod-edge-name-*`, `text::quoting_and_numbers_are_gnus`).
  G4's `[rows path]` pass (`GVNIX_TEST_FORCE_ROWS=1`, `xtask/src/gate.rs:307`) is part of the
  passing text cases, so both renderings are the same bytes.
- `--reference` is read before any operand is touched (`failed to get attributes of ‘x’: …`,
  one line, exit 1 — `chmod.c:540-544`), and its bits, masked to `07777`, become the mode
  asked for every file (`run.rs:79`, `requested()` returning it): that is GNU's
  `mode_create_from_ref`, which expresses the same thing as a mode clause `a=<bits>`
  (`lib/modechange.c:316-323`). RFILE's *type* bits are not carried over, and RFILE is
  dereferenced if it is a link, as its `--help` text says (`chmod-reference-is-a-symlink`).
- `--preserve-root` compares `(dev, ino)` with `/`'s (`FileMeta::identity()`,
  `ROOT_DEV_INO_CHECK`), so a bind mount of `/` cannot slip past it; the *name* printed is the
  spelling the user used, plain only for exactly `/` (`lib/root-dev-ino.h:33-45`,
  `chmod-preserve-root-slash-slash`).
- **The order of the two streams.** With `2>&1` into a pipe, the note comes first and the
  diagnosis second, here and in the reference, in both orders of the operands: measured with
  `chmod -v 755 f nofile` and `chmod -v 755 nofile f` in the reference container, the merged
  bytes are identical on both sides. `change()` therefore reports the row and then writes the
  error record; the C code does the same (`describe_change` at `chmod.c:291-300`, the
  diagnosis at `302-324`). An earlier version of this applet applied the diagnosis before
  reporting, which turned the note into `failed to change mode of …` — the line GNU reserves
  for a `chmod(2)` that returned an error. Pinned by
  `test_chmod_umask_surprise_keeps_the_verbose_note` and by the `-v -w`, `-c -w`, `-Rv -w`
  rows of `gnu-diff.yaml`.
- `Error`-class fields: the row's `changed` is `false` for a file that could not be statted or
  where `chmod` failed, and the mode fields stay absent in those cases — that is how the
  `CH_NO_STAT`/`CH_FAILED` distinction survives row rendering, and it is why `chmod-jsonl` and
  `chmod-err-route` can share one schema.
