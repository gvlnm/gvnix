# `printenv` notes

## Known differences from GNU

**The order of a whole-environment listing** (spec card §7 pitfall 5). GNU walks `environ` in
the order `execve` laid it down; a gvnix stage's environment is `RunCtx::env_all()`, a map keyed
by name, so a listing with no operand comes out in name order. Measured, same host, same
arguments:

```console
$ env -i ZULU=1 ALPHA=2 printenv           # GNU coreutils 9.4
ZULU=1
ALPHA=2
$ env -i ZULU=1 ALPHA=2 gvnix printenv      # us
ALPHA=2
ZULU=1
```

Nothing else about the run changes: the same entries, the same `NAME=value` bytes, exit 0. The
order is not a property GNU documents — pitfall 5 says "in the environment's order … the order
is the session's", and a gvnix session's environment *is* this map (04 §7: an applet reads the
stage's environment and never `std::env`). Keeping the two orders apart is why

- `tests/gnu-diff.yaml` has no `[]` row (the bare listing) and no `--n`/`--nu`/`--h`/`--he`
  rows, which glibc's abbreviation matching turns into a listing or into the help text; and
- the two golden cases that pin the listing (`printenv-all`, `printenv-all-null`) and the two
  pipeline cases (`printenv-whole-environment`, `printenv-whole-environment-null`) start both
  sides from `env -i … `, which lays its own entries down sorted — the one environment where
  the two orders are the same bytes. That is what makes them comparable against GNU at all, and
  the pipeline cases are compared live in the reference container, not just recorded.

With operands there is no difference: the entries come out in operand order, repeats included,
on both sides (`printenv-order-is-the-operands`, `printenv-jsonl-repeat`, G5 rows
`["ZZ","AA"]`, `["KEY","KEY"]`).

Everything else observable was recorded from, or compared with, the pinned GNU 9.4 in the
reference container: 15 text cases and 20 errors cases (`--record-from-gnu`), 13 edge cases on
top of the generated suite (59 rows, all pass), a 42-row differential matrix **42/42
identical** (stdout, normalized stderr, exit code), 12 pipeline cases of which the 8 that need
no gvnix-only feature are compared live with `sh` + GNU, and all 9 upstream uutils tests ported.

**On other platforms.** `platform/windows.rs` looks a name up case-insensitively, because that
is how the Windows environment works and how the `env`/`set` built-ins behave there; GNU
`printenv` has no Windows behaviour to differ from. The pilot builds and tests Linux/x86_64.

## How the environment is pinned (spec card §9)

`printenv` answers from the environment it is given, so a case that named no variable would
print the runner's own `GVNIX_TEST_NOW`, the case directory's `HOME`, and — under
`golden --store sqlite` — `GVNIX_STORE`. Three devices keep that out:

- `tests/gnu-diff.yaml` carries **one** `envs` map, which the harness applies to every row
  (`KEY`, `EMPTY`, `FOO`, `AA`, `ZZ`, `A=B`, `a b`, `Ünïcode`). Every row names only those or
  an unset name.
- Golden cases pin the variables they name with `env:`; the structured cases that filter a
  listing name the rows they want in the `WHERE` (`printenv-sql`, `printenv-sql-three`), so a
  variable the runner adds is filtered out rather than breaking the expectation.
- The whole-environment cases use the `env -i …` pipeline form described above.

## Actions, exit codes, auth (spec card §5, §7 pitfall 4, §8)

One action, `printenv.read`, class `Read`, **no resources and no attributes** — exactly §5. The
environment the stage was given is not a resource the applet can name, and carrying the operand
names as an attribute would make "which variables this run prints" a thing the action model
tracks, which §5 says it does not. `actions.rs` therefore returns the same single action for
`printenv`, `printenv HOME` and `printenv -0`. Pinned by the three `printenv-actions-*` golden
cases, and by `printenv-auth-denied`: with the test policy denying the one action, nothing is
printed and the exit is 126, not 1.

The two failure exits stay apart: 1 for a name that is not in the environment (and for an
operand that is no name), 2 for a usage error, which is the core's option check (`plan.rs` sets
`USAGE_EXIT`) and never a code of this applet.

## The input schema a source is handed

`describe()` ignores the `input` schemas, as every source here does (`uname`, `seq`, `date`):
the runner wires the first stage of a pipeline to `Schema::text()`
(`crates/gvnix-runner/src/exec.rs`) whether or not the stage reads it, so a plain `gvnix printenv`
is given a text input it never consumes. An earlier revision of this applet refused it with
`assert_no_input`, which made `gvnix printenv` panic with "internal error: … is a source and
takes no input schema"; the refusal is gone and the unit test
`an_announced_input_schema_changes_nothing` pins the ignoring instead.

## Deliberate deviations (approved by Claude)

- `printenv --help` and `printenv --version` print **gvnix's** text — `args::help_text()`
  renders `command()`, which carries GNU's usage line and GNU's wording per option, plus our own
  "If no VARIABLE is specified…" and the exit-status block; `version_text()` is the
  `printenv (gvnix <version>)` banner, as in `uname`/`echo`/`sleep`. G11 asks that the in-scope
  options are listed, not that the wording is GNU's. The golden cases around them pin the exit
  code and the silence of stderr, and drop `stdout:`; `tests/uutils.rs::test_invalid_option_exit_code`
  is ported with upstream's clap-worded assertions replaced by glibc's (`invalid option -- '/'`),
  keeping the exit 2 that is the point of the test.
- Those two calls are described as `Schema::text()` / `OutputKind::Bytes`, not as rows, because
  GNU prints and exits inside its option loop (`printenv.c:214-219`) — the shape `cat` and
  `uname` use for the same GNU behaviour. Where they win is GNU's and is reproduced: the first
  one reached wins, before any operand is looked at and before the environment is read
  (`printenv-version-beats-null`, `printenv-help-before-bad-option`; and after an operand began
  they are names: `printenv KEY --help` prints `VALUE` and exits 1).

## Open questions for review

1. Should a listing keep `environ`'s order when the stage's environment was inherited unchanged
   from the process? We always use the map order, which is one rule instead of two and is what
   the spec card's "the order is the session's" reads as; the difference above is the cost.
2. `printenv A=B` where an entry literally named `A=B` was exec'd in (`env 'A=B=v' printenv
   'A=B'`): GNU answers nothing, because its entry is named `A`. We agree with GNU, but only
   because `collect` refuses every operand containing `=` before looking it up (§7 pitfall 2) —
   if the core ever hands a stage an environment keyed by the full `A=B` string, the two paths
   would disagree. Pinned as `printenv-edge-name-with-equals` (the entry exists, the lookup
   finds nothing), `printenv-assignment` and `printenv-jsonl-value-shapes`.
