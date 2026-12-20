# `env` notes

Everything below was measured against the pinned reference
(`cargo xtask gnu-run env -- …`, `cargo xtask golden env --record-from-gnu …`,
`cargo xtask gnu-diff env`); the command and its answer are quoted where the claim is not
obvious. Cases: `applets/env/tests/golden/*.yaml`, `applets/env/tests/gnu-diff.yaml`.
Upstream's own differences from the reference are in `UPSTREAM.md`, "Upstream bugs found".

## Known differences from GNU

None for a flag of spec card §2 run on its own. The four differences below are all cases
where the core, not the applet, decides the bytes — each is listed under "Deliberate
deviations" with what it would take to close it.

## Deliberate deviations (approved by Claude)

### The order of the printed environment

Without `-i`, `env` prints the environment it was given. GNU prints it in the order its
parent passed it (`environ`, in place); a gvnix stage starts from the stage's environment in
the order `ctx` gives it, which is sorted by name (`std::env::vars_os()` collected into a
`BTreeMap`, `crates/gvnix-cli/src/lib.rs:204`).

What this applet *does* reproduce exactly is glibc's arithmetic on that list, which is what
the flags change: `NAME=VALUE` replaces an existing name **where it stands** and appends a
new one at the end, `-u` removes the entry so a later assignment of the same name goes to the
end, and `-i` starts from nothing (`run::env_entries`). Measured, and pinned by
`env-order-given`, `env-order-replace`, `env-order-set-after-unset`:

```text
env -i A=1 Z=2 B=3   →  A=1, Z=2, B=3        (the order given, not a sorted order)
env -i A=1 A=2       →  A=2                  (once, in place)
env -u LC_ALL LC_ALL=x → LC_ALL=x last       (unsetenv removed it; putenv appended)
env COLUMNS=99       →  COLUMNS stays third  (replaced in place)
```

A case that prints an inherited environment cannot be compared with the reference at all:
the container's run carries `FAKETIME`, `LD_PRELOAD` and its own `PATH`
(`xtask/src/exec.rs`, `run_container`), so every printed-environment case passes `-i`.

### `-C DIR`, and what the core runs for a command

GNU `chdir`s once and then `execvp`s: the command — of either kind — keeps the pipeline's
input and output and runs in the new directory. api-0.62 is the same shape. `RunCtx::with_cwd`
(04 §4: "as after `chdir(dir)` … nothing is checked") gives one context, and `run_applet` and
`spawn_external` both take it, so an applet moves with a process (`run::command`). The message
for a directory that will not do is still raised here, before the move, because `with_cwd`
checks nothing — which is what `env.c:877-884` does too.

Measured with the binary of this branch at 364b3f1 (api-0.61) and at HEAD (api-0.62), in a
directory `d` holding `f`, `one`, `two`:

```text
env -C d cat f        364b3f1: env: f: No such file or directory          now: inside
env -C d ls           364b3f1: the stage's directory                      now: f one two
env -C d sh -c cat    364b3f1: (nothing read)                             now: the stage's input
env -C d/sub ls ..    364b3f1: the parent of the stage's directory        now: the parent of d
```

The child's streams are the stage's own when they are OS files with nothing buffered, and a
file the kernel cannot run is run by `/bin/sh`, as `execvp` does:

```text
env -i ./nos                       364b3f1: ‘./nos’: Exec format error (126)   now: runs (0)
env -i sh -c 'kill -TERM $$'       364b3f1: 1                                 now: 143
env -i /bin/true < /dev/zero       both: 0.0 s  (the case env-stdin-open)
env -i /bin/true < <(sleep 6)      364b3f1: 6.0 s                             now: 0.0 s
/usr/bin/env /bin/true < <(sleep 6)                                        GNU: 0.0 s
```

That last pair is the hang the review measured. It cannot be a golden pipeline case: `gvnix
run` waits for every stage of a pipeline, so `sleep 30 | env -i /bin/true` waits 30 s on both
sides, and that is the runner's wait, not the applet's. The case keeps the shape the suite can
express — an input that never ends (`/dev/zero`) offered to a command that reads nothing —
which pins `max_ms` and the child's own stdin.

An empty `DIR` is no name at all: `env -C '' true` is
`cannot change directory to '': No such file or directory`, 125 (measured, and `env-chdir-empty`).
That answer came from api-0.63 — before it, `AuthFs` resolved `""` to the stage's own
directory, so this applet ran the command instead (measured at the api-0.62 merge: exit 0, no
message). Same for `env -C '' ls`. The gnu-diff rows `[-C, "", true]` and `[-C, "", ls]` hold
it.

The errors of `-C` are the reference's (measured, and pinned by `env-chdir-*`):
`cannot change directory to 'DIR': <strerror>` with plain quotes — the only message of
`env.c` that does not use the locale style — exit 125, `Not a directory` for a file, and
`Permission denied` for a directory without the search bit. That last one needs
`access(X_OK)` rather than `open`: the kernel asks for search permission on `chdir` alone, so
`stat` and `open` both succeed on a mode-0600 directory (`ls no-x` lists it, `env -C no-x
true` must fail; measured again in `target/scratch/env-round1`: `cannot change directory to
'd': Permission denied`, 125).

### A command killed by a signal

The reference replaces itself with its command (`execvp`), so a signal reaches the caller's
shell as `128 + signal`: measured `env -i /usr/bin/sh -c 'kill -TERM $$'` → exit **143**,
and `env-signal` is recorded from it. api-0.62's `ExternalChild::run_with` reports that
status itself (`run_with_ends_with_the_child_and_reports_signals`,
`crates/gvnix-applet-api/src/ctx.rs`), so the applet does no mapping: the 1 of api-0.61, and
the `run::child_status` that worked around it, are gone. The status of a command that *exits*
is its own, measured and pinned by `env-cmd-status`, `env-cmd-status-nonzero` and
`env-pipefail`.

### A gvnix applet name wins over `PATH`

`env PATH= echo hi` prints `hi`; the reference answers 127:

```text
/usr/bin/env PATH= echo hi   → env: ‘echo’: No such file or directory   exit 127
./target/debug/gvnix-dev …    → hi                                       exit 0
```

A name that is a gvnix applet runs the applet whatever `PATH` says, as a shell builtin does;
the card's §2 COMMAND row now says so, and `env-path-applet` (pipeline, `skip_gnu`) is the
case. A name with a `/` in it stays external (`applet_named`, `lib.rs`).

### `env -i ls --emit jsonl` gives ls's *text* as this stage's rows

api-0.62 runs the nested applet as `gvnix ls` would — its own parse, schema and formatter —
but it delegates no *plan*: the stage was planned as `env`'s text, so ls's rows reach a
row-reading consumer as that text, and `env -i ls --emit jsonl` answers
`{"line":"a","lineno":1}`, not ls's own fields. Expected, and the reason `env-nested-ls` and
`env-nested-usage` compare byte for byte with GNU while a `--emit` case cannot. Plan
delegation would be a later core feature.

### A non-UTF-8 byte in a message

GNU prints `%c` of a byte: `env -S $'\\\360\237\246\211'` answers
`env: invalid sequence '\<0xF0>' in -S`, the raw byte. A usage message and an error record
are text in the contract (`UsageError::message`, `ErrRecord::message`), so the byte arrives
as U+FFFD. Everything else about that message matches: which byte is named (the one after the
backslash), and where the text goes. This is CONTRACT_REQUEST.md 4;
`test_env_parsing_errors` pins what is printed today.

## Open questions for review

### The card's second Actions row cannot be in the manifest — answered (api-0.62)

Spec card §5 row 2 reads `COMMAND is a gvnix applet | (that applet's actions) | — `. That is
not an action name, and `lint-applet` used to require every manifest entry to be named
`env.<verb>` *and* every row of the card to appear in the manifest — the two rules could not
both hold, so this applet carried one finding:

```text
applets/env/src/actions.rs: [actions] spec card action `(that applet's actions)` is missing from manifest()
```

The review's answer (round 1, open 1): the tool changed, not the card. `lint-applet` now skips
a card Action row that is not `<applet>.<verb>` (`a_delegation_row_is_not_a_named_action`,
docs/CHANGELOG.md api-0.62), G2 passes with the manifest unchanged, and the row stays as it
is. `actions()` answers with no action in that case, because the nested applet's own actions
are authorized when the core plans that run (`RunCtx::run_applet`).

### `env.exec` names the command as it was given — accepted (review round 1, open 2)

Card §5 asks for `Path(COMMAND as given: PlanCtx has no PATH; it is resolved at run time)`.
Resolving a bare name means searching `PATH`, and `actions()` is pure with a `PlanCtx` that
carries no environment (04 §2.1), so the resource is the name as typed — what `find -exec`
does today (`applets/find/src/actions.rs`, `Action::new("find.exec").paths(&e.argv[..1])`).
The card was amended to say so; `env-actions-3` and `env-actions-3-by-name` pin it.

### A `-S` string is spliced after the core has validated the arguments — accepted (review round 1, open 3)

The core validates the argument vector glibc's way before `parse()` runs (04 §2), and the
splitter removes reserved options before that (04 §8). Neither sees inside a `-S` string, so
two things an argument would be refused for are not refused when they arrive from a `-S`,
and vice versa:

- `env -S 'echo a' --sql "WHERE 1"` — the splitter takes `--sql` away from `env`, where GNU
  would hand it to `echo` as an argument. (04 §8's rule for external commands is the same one:
  put a gvnix stage after them.)
- `env --sql x` is `env` with a query, where GNU runs the command `--sql`.

Both are the documented behaviour of a gvnix applet, not of `/usr/bin/env`; the
`-S`-specific half is worth a line in the card. Every case in
`applets/env/tests/golden/text.yaml` and `applets/env/tests/gnu-diff.yaml` was compared with
GNU with the same argv on both sides.

### `--help` and `--version` print gvnix's text

Like every applet here: `env --help` lists GNU's options in GNU's order with GNU's wording
(including the out-of-scope ones, which `parse` refuses) and gvnix's own usage/exit-status
notes; `env --version` prints `env (gvnix <version>)`. They are therefore not in the
`gnu-diff` matrix. G11 checks that every in-scope option is listed
(`help_lists_gnus_whole_option_table` runs that check over `command().render_help()`).

### G8.6, a policy that denies one sub-path — accepted (review round 1, open 4)

`env` discovers one path at run time: `-C DIR`, which goes through `ctx.fs()`
(`metadata`, then `access`) so the policy is consulted for it. The only test policy the core
offers is `GVNIX_TEST_POLICY=deny`, a `DenyAll` that refuses the stage's actions before the
directory is ever looked at (`env-auth-denied-*`), so the "allows everything but this one
sub-path" case G8.6 asks for cannot be written yet.

### Timings (G10 is waived for this applet, card §10)

`env` is a source with no data to read, so the card waives the gate and asks for one timing
here. `benches/bench.yaml` carries three rows anyway — the gate tool has no "waived" state,
and an empty file reports FAIL — and `cargo xtask bench env` answers:

| row | gvnix | GNU 9.4 | ratio (max 1.5) | RSS (limit 2×GNU+8 MiB) |
|---|---|---|---|---|
| `env -i A=1` | 0.69–0.79 ms | 0.54–0.67 ms | x1.03 … x1.46 | 5632 KiB vs 1536–1792 KiB |
| `env -i -u Z A=1 Z=2 A=3 B=4` | 0.67–0.72 ms | 0.50–0.58 ms | x1.16 … x1.39 | 5632 KiB vs 1536–1792 KiB |
| `env -i -S 'A=1 B=2'` | 0.67–0.72 ms | 0.52–0.56 ms | x1.20 … x1.38 | 5632 KiB vs 1536–1792 KiB |

Everything a row does is start a process: `env` reads no input, and each row prints at most
four entries. The ratio is therefore the start-up of the gvnix binary against a 40 KB `env`,
not work by the applet — four runs of the same three rows gave x1.03/x1.16/x1.33 and
x1.46/x1.32/x1.20 at their extremes, with the two sides never more than 0.25 ms apart. A red
G10 here would mean a busy machine, not a regression: the absolute difference is a fixed
~150 µs of start-up, and the *ratio* is largest when GNU's start-up is measured fast.

A fourth row was measured and dropped from `benches/bench.yaml`: `-i -S true`, which runs a
command. It needs an `exec` on both sides, where neither binary is measuring `env`, and it
landed at x1.41, x1.66 and x1.42 — a coin toss against the 1.5 threshold, which is worth
nothing as a gate. For the record: 1.10–1.22 ms against GNU's 0.73–0.78 ms, and 5888 KiB
against 1536–1792 KiB.

The same thing measured on the host with the *dynamically loaded* `gvnix-dev` release build,
200 runs of `env -i A=1`: 1.37 ms and 8 MiB against GNU's 0.52 ms and 2 MiB.

## Things worth knowing when you touch this applet

* `env` never touches the process environment (card §7.1): `-i`, `-u` and `NAME=VALUE` become
  an `EnvDelta` for a child, and a computed list for printing. Nothing calls `set_var`.
* The arguments are replayed from `ctx.args`, not read from clap's matches, because `-S`
  rewinds the argument vector (`args::scan`, `args::splice`). clap is still what makes
  `--help` and the core's option table; keep the option declarations in GNU's
  `long_options` order, or the ambiguity messages drift.
* A `-S` word is re-read as an argument: it can be an option (`-S '-i true'`), an assignment
  (`-S 'A=1 printenv A'`), or another `-S` (`-S '-S echo x'`). A refused out-of-scope flag
  inside a `-S` string is refused (`env-err-S-hides-a-refused-flag`).
* An out-of-scope flag is refused only when nothing of the reference's fails first. `env.c`
  *accepts* all six spellings, so its loop carries on past them: `env -v ` prints
  `invalid option -- ' '` and the shebang note, as the reference does, and
  `env --block-signal --help` prints the help (`Scan::refused`; the long names stopped the
  loop until this round, which is why that one refused). Inside `parse` the order is the
  reference's own — glibc's errors, `--help`/`--version`, `unset_envvars`
  (`env.c:173-184`, skipped by `-i`), the two checks of `env.c:849-859`, then the refusal.
  Measured here and pinned by `env-err-refused-then-help`, `env-err-refused-null`,
  `env-err-refused-chdir`, `env-err-refused-unset`, their `tests/gnu-diff.yaml` rows, and
  `args::an_out_of_scope_refusal_loses_to_everything_env_c_dies_on_first`:

  ```text
  env -v -0 true                     cannot specify --null (-0) with command   125
  env --list-signal-handling -0 true  the same                                125
  env -v -C /tmp                      must specify command with --chdir (-C)   125
  env --block-signal -u A=B true      cannot unset ‘A=B’: Invalid argument      125
  env --default-signal -u A=B true    the same                                125
  env --block-signal -S "'-i '"      invalid option -- ' ' and the note        125
  env --ignore-signal=PIPE --bogus    unrecognized option '--bogus'            125
  env --block-signal --help           (the help)                                0
  ```

  What still differs from the reference is exactly the two things card §3 refuses for:
  `-v`'s trace (`env -v -u A=B true` prints `unset:    A=B` first, and `-v`'s every other
  answer carries its `executing:`/`arg[0]=`/`chdir:` lines), and the fact that GNU reaches
  the print, the `chdir` and the `exec` where we stop (`env -v -C /nonexistent-q true` is
  its `cannot change directory to '/nonexistent-q'`, 125; `env --block-signal -i true` is
  its empty print, 0). Closing those would mean answering the refusal at run time, after
  `prepare_dir`, rather than in `parse`; it is not what §3 asks for, and `-v` could never
  match anyway.
* A `COMMAND` that names a registered applet runs *in this stage* (`RunCtx::run_applet`), so
  `env -i cat` reads the stage's input and prints what `cat` prints. api-0.62 runs it as
  `gvnix APPLET` would: its own parse with the changed environment and directory, its own
  usage errors under its own name and status, its own schema and text formatter. Measured in a
  directory with `a` and `b`, at 364b3f1 and here:

  ```text
  $ gvnix env -i ls        364b3f1: start . false false 1795162910325956369, a, b, end …
                          now:   a, b                      (= GNU's `env ls` in a pipe)
  $ gvnix env ls --bogus   now:   ls: unrecognized option '--bogus' / Try 'ls --help' …, 2
  ```

  which is what `env-nested-ls` and `env-nested-usage` hold, both recorded from the reference.
  What api-0.62 does *not* do is delegate the **plan**: the stage was planned as `env`'s text,
  so a nested applet's rows reach a row-reading consumer as that text — `env -i ls --emit
  jsonl` gives `{"line":"a","lineno":1}`, not ls's own fields (see "`env -i ls --emit jsonl`
  gives ls's *text* as this stage's rows"). CONTRACT_REQUEST.md 5 asked for the port
  configuration; the plan half stays a later core feature.
* `-0` is a text separator only: `Output::line_with(l, 0)` writes NUL-terminated text and
  emits `{line}` rows in structured mode, where the terminator does not exist
  (`env-jsonl-null`).
