# `ln` notes

## Known differences from GNU

None for in-scope behaviour, with one exception: the half of `case 't'` that is a `stat`
cannot be answered while reading the options at all, which is what "In-loop and post-loop
checks" and "Open questions for review" describe. (The other thing this section used to
call an exception — a symbolic link that re-embeds itself, `self -> self/self` — is not a
difference: neither the reference nor this applet answers it, because the `CAN_MISSING`
walk both run never ends. Review round 1, item 2, removed the applet's own bound on that
walk; the shape is still recorded under "Deliberate deviations".) The
counts are in the last CI record, and `GATES.md` in this directory
is an older local run, kept only because the branch carried it before CI became the record.
Every case in the text suite (146 = 73 cases on both the byte and the `[rows path]` run),
the errors suite (81), the structured suite (15), the pipeline suite (20) and the edge suite
(46 generated cases), all 98 rows of the GNU differential
matrix, and all 43 ported uutils tests match
the pinned GNU coreutils 9.4 — including its four operand forms and the naming of a
destination through a trailing slash (`ln -s a b/` reports `'b/'`), its option rules (the
optstring has no `+`, so options are read after operands too; `--` ends them; unique long
abbreviations; `-t` checked inside the option loop, before the operand rules and before
`--help`), its quoting of operand names (`'a b'`, `"it's"`, `'tab'$'\t''here'`), the exact
errno reported for a failing link (`EEXIST`, `ENOENT`, `ENOTDIR`, `EACCES`, `EMLINK`,
`EDQUOT`, `ENOSPC`, `EROFS`, `ENAMETOOLONG`), and its exit status — which is its own `ok`
flag, not "did anything reach stderr": the `ENAMETOOLONG` note `-r` makes prints a
diagnostic and leaves the status at 0 (measured). The counts are in `GATES.md`.

Behaviour that was checked against GNU because the spec card's §7 pitfalls do not fully
spell it out, and is pinned by cases:

- An empty operand name is an empty pathname, and the answer is `ENOENT` from the system
  call — not the `EINVAL` Rust's own path conversion answers before reaching it. Reached
  with `ln -s a ""`, `ln a ""` and `ln "" x`; each message is GNU's.
- `-n` makes the destination directory lookup `O_NOFOLLOW`, so a symbolic link to a
  directory is `ENOTDIR` there (`ln.c:611-612`, `dereference_dest_dir_symlinks`); without
  it a symbolic link *is* treated as the destination directory even in the two-operand form,
  and the link is made inside the directory it points at.
- `-f` on a destination that is a hard link to the same inode is *not* "the same file": the
  two names differ, so the replace runs (uutils' #14550, `ln.c:242-271`). The "same file"
  answer comes from either test the C makes: one link (`nlink == 1` and the same identity),
  or the same name in the same directory (`same_name`).
- The "will not overwrite just-created … with …" table exists only for a *hard* link with
  `-f` and two or more destinations (`ln.c:647-654`: "Don't bother trying to protect
  symlinks"): it is keyed on the source's identity, and it is not created for `-s`.
- `-r` canonicalizes the *link's* directory and the source, and when either fails it links
  the operand as given, without a word (a symlink cycle: `ln -sr loop1 l` → `loop1`, pinned
  by `tests/golden/text.yaml:ln-sr-two-link-cycle` recorded from GNU); only
  the case where the relative text does not fit the `PATH_MAX` buffer says anything
  (`ln: generating relative path: File name too long`, exit 0).
- `-L` asks the kernel to follow the source *before* anything walks it, so a source whose
  resolution never ends is `ELOOP` and GNU's message (`ln -L self h` with `self` a link to
  `self/self` → `failed to access 'self': Too many levels of symbolic links`, exit 1,
  pinned by `tests/golden/errors.yaml:ln-err-L-source-expands-to-itself`).
- `-L` with a source that is a dangling symlink fails at the `stat` that follows it
  (`failed to access 'dangling': No such file or directory`), and `-L` through a link to a
  directory gives `hard link not allowed for directory` — not `EPERM`'s bare text.
- A short option that takes a value takes the **next argument** as that value even when it
  begins with `-`, and a long one does the same without `=`: that is glibc's `getopt_long`
  for an optstring with no `-` before the `:` — `"bdfinrst:vFLPS:T"` (`getopt.c:1327-1337`,
  `getopt1.c:426-431`) — and it is what `command()` needs `allow_hyphen_values(true)` on `-t`
  and `-S` for. So `ln -t -Q x y` is `failed to access '-Q'` and not an unknown option, `ln
  -t -- x y` is `failed to access '--'` (`--` is a value there, not the end of options), and
  `ln -S -f a b` is refused for `-S` rather than read as `-f`. The core's
  `OptTable::check_at` models the same rule (`getopt.rs:311-313`), so the two agree about
  where a line's option reading ends (goldens `ln-err-t-value-hyphen-short`,
  `ln-err-t-value-hyphen-invalid`, `ln-err-t-value-hyphen-long`, `ln-err-t-long-value-hyphen`,
  `ln-err-t-value-end-of-options`, `ln-err-t-value-then-operands`; gnu-diff rows `-t -f`,
  `-t -Q`, `-t --`, `-t --bogus`, `--target-directory -x`; units
  `t_takes_a_value_that_looks_like_an_option`, `the_other_valued_options_match_glibc_too`).
- `-T` with three or more operands names `file[2]` in `extra operand %s` — the third
  operand, whatever follows it (`ln.c:592-594`).
- A hard link to a symbolic link is the symbolic link itself (Linux `linkat` with no
  `AT_SYMLINK_FOLLOW`), which is what GNU's default `-P` produces.

## In-loop and post-loop checks (api-0.80, `OPTIONS_IN_ORDER`)

`ln` has exactly one option whose value the reference examines while it is still reading
options: `case 't':` (`ln.c:529-543`) of the loop `while ((c = getopt_long (argc, argv, "bdfinrst:vFLPS:T", long_options, nullptr)) != -1)` (`ln.c:491-560`). A second `-t` is refused there (`ln.c:530-531`), and so is a value that is missing or is not a directory (`ln.c:534-541`). glibc reaches a getopt error only when its loop gets to that argument, so the core's option-table check has to be followed by the applet's own: `src/lib.rs` sets `const OPTIONS_IN_ORDER: bool = true;` and, when the check fails at argument *k*, the core calls `parse()` on the arguments before *k* with `ctx.options_cut` set (`crates/gvnix-applet-api/src/registry.rs:217-234`, `crates/gvnix-applet-api/src/ctx.rs:43-57`); an `Err` returned there is what the user sees, an `Ok` leaves the core's own message. `src/args.rs::parse` is split where `ln.c` is. The reference's `default: usage (EXIT_FAILURE)` (`ln.c:556-557`) and everything `getopt_long` itself answers are the core's rows, produced by `OptTable::check_at` (`crates/gvnix-applet-api/src/getopt.rs:276-363`):

| Where | Check | In `args::parse` |
|---|---|---|
| in the loop, ends the run (no `Try`) | `ln.c:530-531` — the second `case 't':` statement, `error (EXIT_FAILURE, 0, "multiple target directories specified")` | under a cut, the first check of `parse()`: `Err(UsageError::fatal(msg, 1))`, before `--help` and before any operand rule. Without a cut it is **carried** (`args.multiple_target_dirs`) and not returned, because the occurrence *before* it reached `stat (optarg…)` in the same `case 't':` and only the run can make that: `run()` reports it after `check_target_dir` (goldens `ln-err-multiple-target-directories`, `ln-order-t-twice-unknown-short`, `ln-order-t-twice-unknown-long`, `ln-order-t-twice-after-operand`, `ln-order-t-twice-before-help`, `ln-order-t-twice-refused-flag`, `ln-order-t-first-value-before-multiple`; units `an_in_loop_t_error_wins_over_a_later_getopt_error`, `two_target_directories_are_carried`, `a_carried_t_repeat_outranks_the_out_of_scope_refusals`, `a_second_t_follows_the_first_value_s_check`) |
| in the loop, ends the run, needs the file system | `ln.c:534-541` — `stat (optarg, &st)`, then `failed to access %s` (`536-537`) or `target %s is not a directory` (`539-540`) | not a `parse()` check: `parse()` reaches no file system (04 §3, `crates/gvnix-applet-api/src/ctx.rs:33`). `run.rs:check_target_dir` does it before `--help` and before the operand rules when there is no cut, and before anything a later `case 't':` would have said (goldens `ln-err-t-checked-before-operands`, `ln-err-t-before-help`, `ln-err-target-not-a-directory`, `ln-err-target-missing`, `ln-order-t-first-value-not-a-dir-before-multiple`, and the gnu-diff rows `-t input/a.txt`, `-t input/nope`, `-t nope -t input`, `-t input -t input`, `-t sub -t sub -i`). Under a cut it cannot be reached at all, so the core's getopt line — or, if the line repeats `-t`, `parse()`'s own carried answer — is all that prints while GNU gives the `-t` line: golden `ln-order-t-not-a-directory-under-cut` (`skip_gnu`, its expectation is ours), and the ask — a file system reachable from `parse()` — is `CONTRACT_REQUEST.md` §4 |
| in the loop, prints and exits | `ln.c:554-555` — `case_GETOPT_HELP_CHAR`, `case_GETOPT_VERSION_CHAR (PROGRAM_NAME, AUTHORS)`, each `usage (EXIT_SUCCESS)` | the `display` branch: `--help`/`--version` outrank every check after them, including this applet's refusal of a spec card §3 flag (`ln -i --help` prints the help, measured), and only `target_directory` survives into `run()` because `case 't'` was already read (goldens `ln-err-help-ends-options`, `ln-version-ends-options`, `ln-order-help-wins-over-a-refused-flag`; unit `help_outranks_a_refused_flag`) |
| in the loop, stores only | `-b` (`497-501`), `-d`/`-F` (`502-505`), `-f` (`506-509`), `-i` (`510-513`), `-L` (`514-516`), `-n` (`517-519`), `-P` (`520-522`), `-r` (`523-525`), `-s` (`526-528`), `-T` (`544-546`), `-v` (`547-549`), `-S` (`550-553`) — the value of `-S` and `--backup=CONTROL` is examined only after the loop, at `ln.c:646-650` (`xget_version`) | values are read (`m.get_flag`, and `occurrences_last` for the last of `-L`/`-P`) but nothing is reported: under a cut `parse()` answers `Ok` for all of them, and a spec card §3 flag is not refused there (`ln-order-refused-flag-then-getopt`, `ln-order-S-stored-then-getopt`; unit `a_cut_reports_no_check_after_the_loop`) |
| in the loop, getopt's own | `ln.c:491` `getopt_long`, `default: usage (EXIT_FAILURE)` at `556-557` (unknown short, unknown long, ambiguity, a missing or an unexpected value) | core-owned, and it is what gives the cut index: the applet never duplicates the message (goldens `ln-err-bad-option`, `ln-err-bad-option-after-operand`, `ln-err-unknown-long`, `ln-err-ambiguous-*`, `ln-err-t-needs-value`, `ln-err-S-needs-value`, `ln-err-h-is-not-an-option`, `ln-err-capital-v`) |
| after the loop | `ln.c:565-569` (`missing file operand` + `usage (EXIT_FAILURE)`, status 1); `571-572` (`cannot do --relative without --symbolic`, a `die()`); `580-596` (the `-T` block: `cannot combine --target-directory and --no-target-directory`, `missing destination file operand after %s`, `extra operand %s` naming `file[2]`) | below the `if c.options_cut { return Ok(a); }` line, so never reached under a cut (`ln-order-relative-then-getopt`, `ln-order-T-count-then-getopt`); computed in the reference's own order by `args::post_loop_checks` and **carried** (`args.post`), because `case 't':`'s `stat` comes before them and only the run can make it — `run()` prints the first that applies, after `check_target_dir`, with the core's usage rendering (`ln-err-relative-before-operands`, `ln-err-relative-before-T`, `ln-err-usage-T`, and the gnu-diff rows `-r -T l`, `-r -t nope`; units `the_operand_check_outranks_relative_without_symbolic`, `relative_without_symbolic_outranks_the_t_operand_count`); unchanged without a cut (`ln-err-usage`, `ln-err-usage-options-only`, `ln-err-usage-after-dash`, `ln-err-relative-without-symbolic`, `ln-err-relative-before-operands`, `ln-err-missing-destination`, `ln-err-extra-operand`, `ln-err-T-with-t`) |
| ours, not the reference's | the spec card §3 refusals (`UsageError::unsupported`) | after the `--help` rule and after the cut check, since GNU's loop reads those options without complaint (`ln.c:497-513`, `550-553`) — and not asked at all while a `case 't':` repeat is carried, which is the loop's own check (`ln-order-t-twice-refused-flag`) |

That is the whole division for this applet: one in-loop value check that `parse()` can
answer, one that only the file system can, and every other check behind the loop's close.
Because the second of those runs later, everything the loop answers before it — the repeat
check, and the three checks behind the loop — is carried out of `parse()` and reported by
`run()` in the reference's order (`args.multiple_target_dirs`, `args.post`).
Both halves are load-bearing: with `OPTIONS_IN_ORDER` removed from `src/lib.rs` the five
`ln-order-t-twice-*` and `ln-order-*` goldens print getopt's line where GNU prints the
`-t` line; forcing `options_cut` on every parse instead breaks the post-loop goldens
(`ln-err-usage`, `ln-err-relative-*`, `ln-err-extra-operand`) and `ln-order-help-*`.

## Deliberate deviations (for Claude's review)

- **A name that re-embeds itself has no answer, on either side.** `convert_abs_rel`
  canonicalizes both names with `CAN_MISSING` (`ln.c:130-131`); that walk's cycle test
  compares the parent directory with the text still to walk (`lib/canonicalize.c:344-362`),
  so for a name that re-embeds itself — `self` a link to `self/self` — every step leaves
  different text, no pair is ever seen twice, and the walk never ends. `run.rs` asks the
  core's canonicalizer for that same walk (`AuthFs::canonicalize(_, CanonMode::Missing)`,
  api-0.47), so it never ends here either. Measured against the pinned tool:

  ```console
  $ mkdir /tmp/m; cd /tmp/m; ln -s self/self self; ln -sr self l   # GNU coreutils 9.4
  # … no exit; VmHWM 1.28 GB at 30 s, 2.02 GB at 60 s, 2.66 GB at 90 s, 3.26 GB at 120 s
  ```

  and the same command under `target/debug/gvnix-dev` is still running at 20 s and aborts
  with an allocation failure at a 2 GiB address-space limit. That is not a difference from
  GNU; it is an input with no answer — which is why nothing asks for one. The edge-suite
  case that used to stand here (`ln-sr-source-expands-to-itself`) recorded the output of
  this applet's own guard, not GNU's, and a case for a question with no answer cannot be
  recorded from the reference: review round 1, item 2, removed the guard and the case with
  it. `applets/ln/fuzz/fuzz_args.rs` prunes the shape so the 600 s differential does not
  spend itself on a run that never ends, and `CONTRACT_REQUEST.md` §3 keeps the ask for a
  bound that would let both sides answer.

  Every cycle the walk *can* see is answered the way GNU answers it, and those cases are
  recorded from GNU: `loop1 ↔ loop2` gives `'l' -> 'loop1'` in both
  (`ln-sr-two-link-cycle`), and a `..` above an unresolvable link that leads back to a real
  one is walked (`ln-sr-up-through-unresolvable-link`). `-L` asks the kernel, which is where
  it matches the C exactly: the C passes `AT_SYMLINK_FOLLOW` to `linkat` (`ln.c:166-167`)
  and never walks such a name at all.

- `ln --help` and `--version` print gvnix's text, not GNU's bytes: `help_text()` renders
  `command()`, whose usage lines, option rows and help strings are GNU's (`ln.c:408-459`),
  with the options declared in that order. The empty stderr and exit 0 are GNU's.
- The spec card's §3 flags (`-i/--interactive`, `-b`, `--backup[=CONTROL]`, `-S/--suffix`,
  `-d/-F/--directory`) stay visible in `--help` and are refused by `parse()` with
  `UsageError::unsupported` ("option '-i' is not supported by gvnix yet") and GNU's usage
  footer and exit 1. GNU acts on them; nothing here pretends to.
- The `-r` `ENAMETOOLONG` note is written to the error channel as text with the program
  name, not as an `ErrRecord`. The core takes the worst status of any run that writes a
  record (`registry.rs:321`), and GNU's status for this diagnostic is 0 — so a record would
  change the exit code. Consequence: `--err_*` cannot route that one line (it is the only
  diagnostic `ln` emits that is not a failed link). `CONTRACT_REQUEST.md` asks for a
  non-failing record instead.
- For the two-operand forms, `actions()` lists **both** candidate destination names — the
  second operand as given, and that operand joined with the first operand's last component.
  Whether the second operand is a directory is a fact about the file system at run time
  (`ln.c:604-634` opens it to find out), and `actions()` runs before any file system is
  consulted; listing one of the two would under-report what the run may write. The run
  creates exactly one. `-T`, `-t DIR` and a single operand are unambiguous and list one.
- No `--copy`-style fallback: `ln` never copies, and `--link` is not an option of 9.4.

## Timing (spec card §10: G10 waived, one timing recorded for information)

The spec card waives G10; the gate tool has no "waived" state, so `benches/bench.yaml`
holds one row. Three rows of that one command, all of them inside the thresholds, on the
same host at different loads:

```
ln-20-forced-symlinks: wall 1.80 ms vs GNU 1.62 ms (x1.11, max x1.5);
                       RSS 5376 KiB vs GNU 1792 KiB (limit 11776 KiB)   # local, load 4.8
ln-20-forced-symlinks: wall 2.05 ms vs GNU 1.50 ms (x1.37, max x1.5);
                       RSS 6656 KiB vs GNU 1792 KiB (limit 11776 KiB)   # CI, load 8-12
ln-20-forced-symlinks: wall 1.85 ms vs GNU 1.55 ms (x1.19, max x1.5);
                       RSS 6400 KiB vs GNU 1792 KiB (limit 11776 KiB)   # CI, load 1-6
```

The spread of a 2 ms row is host latency, which is why 06 §9 asks for a quiet host; the
ratio, not the absolute number, is the information the card asks for.

Twenty forced replacements: an `fstatat`, a `symlinkat` under a temporary name, a `rename`
and an `unlink` per operand (`src/force-link.c:151-184`) — so the row is per-operand work,
not process startup, though startup is most of 1.8 ms. The absolute numbers say the applet
is not slower than GNU at the work `ln` can be asked to repeat; nothing here should be read
as a benchmark of the successful path, and the spec card does not ask for one. The 3.5-4.9
MiB over GNU is the gvnix process itself (the core's tables and buffers), not per-operand
state: the pipeline case `ln-bounded-mem` (a 1 GiB stream through a stage that reads nothing)
is what says the applet holds nothing proportional to an input.

## Open questions for review

- **`AuthFs::hard_link` has no follow flag, so `-L` is done by canonicalizing the source.**
  The C calls `linkat (AT_FDCWD, source, destdir_fd, dest_base, logical ? AT_SYMLINK_FOLLOW
  : 0)` (`ln.c:166-167`); `AuthFs::hard_link(from, to)` (`fs.rs:266`) has no such
  parameter, so `run.rs` asks the kernel the same question (`stat` with follow — the call
  `ln.c:191-199` makes right after the link attempt anyway), and only for a name the kernel
  does resolve walks it with `AuthFs::canonicalize(_, Existing)` and links that. Measured
  consequences, all of which match GNU as it stands: a dangling source
  fails with `ENOENT` at the `stat` that `ln` makes before the attempt anyway
  (`ln.c:191-199`), so the second walk never reports anything the first did not; a source
  whose resolution never ends is the kernel's `ELOOP`, which is what `linkat` would have
  answered; a source that is a link to a directory reaches the "hard link not allowed for
  directory" branch before the link call; and the message quotes the operand, never the
  resolved path, because the text is kept separately. It costs one extra walk and one extra
  authorization per `-L` operand. `CONTRACT_REQUEST.md` §1 asks for the flag instead.
- **A record that does not fail the run** — see the `ENAMETOOLONG` item under "Deliberate
  deviations" and `CONTRACT_REQUEST.md` §2.
- **A bounded canonicalizer** — `CONTRACT_REQUEST.md` §3, and the first item under
  "Deliberate deviations": the reference's `CAN_MISSING` walk has no bound, and since
  review round 1, item 2, neither has this applet's — `run.rs` asks the core for the same
  walk and inherits the question. The kernel and the core's other callers have one
  everywhere else (`MAXSYMLINKS`).
- **A value the reference checks inside its option loop with a `stat`** — `CONTRACT_REQUEST.md`
  §4. `case 't'` is the only such place in `ln.c` (`ln.c:534-541`), and api-0.80 gives the core
  a hook for exactly that part of the command line — `OPTIONS_IN_ORDER` calls `parse()` on the
  arguments before the failing one — where no file system can be reached (04 §3,
  `crates/gvnix-applet-api/src/ctx.rs:33-41`). So for a `-t` whose value cannot be statted,
  measured in an empty directory: `cargo xtask gnu-run ln -- -t nope -Q` prints
  `failed to access 'nope': No such file or directory` (exit 1) where
  `cargo xtask gvnix-run ln -- -t nope -Q` prints `invalid option -- 'Q'` and the `Try` line
  (exit 1). The same rule without a following getopt error is GNU's
  (`ln-err-t-checked-before-operands`, answered by `run.rs:check_target_dir`), and the
  not-a-directory spelling of the same branch is recorded from GNU by that case too; the
  combination is pinned by the `skip_gnu` golden `ln-order-t-not-a-directory-under-cut`. The
  ask is a file system available to that second call; `du`'s `-X` (`du.c:883-888`) is the
  same shape and its NOTES.md known difference 8 is the precedent for carrying it this way.
- **The `-t`-and-two-operands case in `actions()`.** `ln -t DIR TARGET` is unambiguous, and
  `ln TARGET DIR` is not; both are the same *shape* of argument vector. `actions()` is not
  given a file system — `PlanCtx` carries `prog` and `input_rows` only
  (`crates/gvnix-applet-api/src/ctx.rs:70-80`) — so the applet cannot ask which one it is
  before the run. Listing only the second operand as given would miss the name the run really
  writes when it is a directory (`ln.c:604-634` opens it to find out). Current choice: list
  both candidates, an over-approximation; the run creates exactly one.
