# `pgrep` — Applet Spec Card

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.5 |
| Kind | Source |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | procps-ng 4.0.4 |
| Upstream (`upstream`) | uutils/procps `src/uu/pgrep` @ `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` (main; `vendor/uutils-procps/src/uu/pgrep`) |
| Platforms | Linux and Android, macOS, Windows (elsewhere `Unsupported` at run time) |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

List the processes whose name (or command line, `-f`) matches an extended regular expression
and that pass the selection options. `pgrep` and `pkill` share one matcher: write it once, in
`pgrep`'s crate (`src/matcher.rs`, public), and `pkill` depends on it (as upstream: `uu_pgrep`).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-procps/src/uu/pgrep/` (`process_matcher.rs` is the matcher).
  Reuse is mandatory: copy pure code verbatim into `src/upstream/`, adapt only the I/O (the
  process list comes from `ctx.processes()`, never from `/proc` directly), and start
  `command()` from its `uu_app()`.
- **Tests:** `vendor/uutils-procps/tests/by-util/test_pgrep.rs`. Port **every** test for
  in-scope flags into `tests/uutils.rs`; list every other one in `UPSTREAM.md` with a reason.

## 2. Flags — in scope

| Flag / operand | Meaning / notes |
|---|---|
| `PATTERN` | ERE (`gnu::posix_regex`), matched against `comm` (15 bytes), or the whole command line with `-f` |
| `-f, --full` | match the command line (`args` joined by spaces; `comm` in brackets when it has none, as procps) |
| `-x, --exact` | the whole name (or command line) must match |
| `-i, --ignore-case` | |
| `-u, --euid ID,…` | effective user, names or numbers |
| `-U, --uid ID,…` | real user |
| `-g, --pgroup ID,…` | process group; `0` is pgrep's own |
| `-G, --group ID,…` | real group, names or numbers |
| `-P, --parent PID,…` | parent |
| `-s, --session ID,…` | session; `0` is pgrep's own |
| `-t, --terminal TTY,…` | terminal name without `/dev/` (`pts/0`) |
| `-n, --newest` / `-o, --oldest` | only the newest / oldest match (start time) |
| `-c, --count` | print the number of matches |
| `-d, --delimiter STR` | between pids (default newline) |
| `-l, --list-name` | pid and name |
| `-a, --list-full` | pid and full command line |
| `-v, --inverse` | negate the match |

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")`:
`-w/--lightweight`, `-F/--pidfile`, `-L/--logpidfile`, `-r/--runstates`, `-A/--ignore-ancestors`,
`-O/--older`, `--cgroup`, `--ns`, `--nslist`, `-H/--require-handler`, `-q/--queue`.

**Owner, 2026-12-03:** `pgrep`'s GNU criteria and `--sql "WHERE …"` together already select by any process field (`user`, `uid`, `ppid`, `state`, `rss`, …); F21 (01 §5) gives `pkill` the same selection. Further (far, far future): F22, select by an environment variable (`env_has`, `env_is`; never printed).

## 4. Schema

`proc.process@1` (`gvnix_applet_api::procs::PROCESS`, docs/04 api-0.82): the matching
processes, in pid order. Build each row with `procs::process_values`.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | `pid` |
| `-l` | + `comm` |
| `-a` | + `args` |
| `--sql`/`--select`/`--emit` | what the query names (the matcher always reads `comm`, and `args` with `-f`) |

### 4.2 Plan lowering

None: the matcher is the applet's. `--sql` filters after it.

### 4.3 Pushdown support

Projection: yes (`Want` asks for `exe`/`cwd` only when the query names them; names are
looked up only when `user`/`group` are present).

## 5. Actions

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `pgrep.read` | Read | None |

## 6. Platform notes

`ctx.processes()` (api-0.82), on Linux, Android, macOS and Windows; elsewhere it returns `Unsupported`: print
`pgrep: <the message>` and exit 3. The five `src/platform/` files are mandatory (04 §6).

## 7. Pitfalls (procps behaviours to match)

1. Exit status: 0 one or more processes matched, 1 none, 2 a usage error, 3 a fatal error.
   Measured (procps-ng 4.0.4): `pgrep '['` → `pgrep: regex error: Invalid regular
   expression`, 2; `pgrep -u nosuchuser x` → `pgrep: invalid user name: nosuchuser`, 2;
   `pgrep -t nope x` → no output, 1. procps's Try line has a backquote:
   ``Try `pgrep --help' for more information.``; an unknown option prints getopt's line and
   then the whole usage text to stderr, exit 2 (`AppletImpl::usage_hint`, api-0.44).
2. pgrep never lists itself (its own pid).
3. `comm` is at most 15 bytes: a longer name only matches with `-f`.
4. Without a pattern, at least one selection option is required, else
   `pgrep: no matching criteria specified` + Try, exit 2.
5. `-n` and `-o` together print the usage text, exit 2.
6. Golden tests read a fixture tree: `GVNIX_TEST_PROC=<dir>` (docs/04 api-0.82). procps
   cannot read a fixture, so text goldens over fixtures are `skip_gnu` and written from
   procps's output format; the live comparison is the namespace differential (§9).

## 8. Required golden cases

| Case id | What it covers | Suite |
|---|---|---|
| `pgrep-name` | a name pattern | text |
| `pgrep-full` | `-f` | text |
| `pgrep-exact` | `-x` | text |
| `pgrep-list-name` | `-l` | text |
| `pgrep-list-full` | `-a` | text |
| `pgrep-count` | `-c` | text |
| `pgrep-delim` | `-d,` | text |
| `pgrep-newest` | `-n` | text |
| `pgrep-user` | `-u NAME` | text |
| `pgrep-parent` | `-P PID` | text |
| `pgrep-inverse` | `-v` | text |
| `pgrep-none` | no match: exit 1, no output | text |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `pgrep-err-usage`, `pgrep-auth-denied`, plus one `pgrep-actions-<n>` case per row of §5
- structured (G6): `pgrep-jsonl`, `pgrep-describe`, `pgrep-sql-1`, `pgrep-sql-2`, `pgrep-select`, `pgrep-route`, `pgrep-unknown-field`
- pipeline (G7): `pgrep-middle-stage`, `pgrep-early-close`, `pgrep-bounded-mem`, `pgrep-pipefail`, `pgrep-cancel`, `pgrep-panic-isolation`

## 9. GNU differential matrix (G5)

`cargo xtask procdiff pgrep` (docs/03 C55.5): inside the pinned container, in its own pid
namespace, the harness starts a fixed set of processes and runs procps's `pgrep` and gvnix's
on the same command lines. Start from the core's draft `tests/procdiff/pgrep.yaml`, move it to
`tests/procdiff.yaml`, and add every flag alone and in pairs. `differ=0` is required.

## 10. Benchmarks (G10)

- `pgrep -c sh` over the live system: ≤ 1.5× procps.

## 11. Allowed extra dependencies

None beyond `gvnix-applet-api` and its re-exports.

## 12. Gate checklist

Copy this into the PR. Every box must be checked (or marked n/a/waived exactly as stated here).

| Gate | Applies | Status |
|---|---|---|
| G0 Spec ready | required | [ ] |
| G1 Build (Linux + check Win/macOS) | required | [ ] |
| G2 Lint & conventions | required | [ ] |
| G3 Unit tests + ≥85% coverage | required | [ ] |
| G4 Golden text | required | [ ] |
| G5 GNU & uutils compatibility (all upstream tests ported or excluded) | required | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
