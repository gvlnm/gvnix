# `pkill` — Applet Spec Card

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.5 |
| Kind | Effect |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | procps-ng 4.0.4 |
| Upstream (`upstream`) | uutils/procps `src/uu/pkill` @ `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` (main; `vendor/uutils-procps/src/uu/pkill`) |
| Platforms | Linux and Android, macOS, Windows (elsewhere `Unsupported` at run time) |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Send a signal (default `TERM`) to the processes `pgrep` would list. The matcher is
`pgrep`'s (`applet_pgrep::matcher`, a path dependency on `applets/pgrep`): `pkill` adds the
signal options and the sending. For every target of the snapshot: `ctx.open_process(pid)`
pins it, the matcher runs again on `h.info()` (the pinned process), and only then
`ctx.signal(&h, sig)` (api-0.82), which asks the policy (`Admin` on its pid) and sends
through the pin. A pid reused by a process that does not match is never signalled;
`cargo xtask proc-race` is the proof.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-procps/src/uu/pkill/`; the matcher comes from `pgrep`'s crate.
- **Tests:** `vendor/uutils-procps/tests/by-util/test_pkill.rs`. Port **every** test for
  in-scope flags; list the others in `UPSTREAM.md` with a reason.

## 2. Flags — in scope

`pgrep`'s matching and selection flags (`PATTERN -f -x -i -u -U -g -G -P -s -t -n -o -v`),
and:

| Flag / operand | Meaning / notes |
|---|---|
| `-<sig>`, `--signal <sig>` (the card's SIGNAL; procps' help spells it `<sig>`) | name (`TERM`, `SIGTERM`, `term`) or number (`9`, `0`); `signal_number()` (api-0.82) |
| `-e, --echo` | after each signal: `NAME killed (pid N)` on stdout |
| `-c, --count` | print the number of matches |

## 3. Flags — out of scope (pilot)

`pgrep`'s §3, and `-q/--queue`, `-H/--require-handler`. Refuse them with
`UsageError::unsupported`.

**Later (owner, 2026-12-03, far future): F21** (01 §5): `--sql "WHERE …"` decides who is signalled, exactly the processes `pgrep` with the same arguments and `--sql` lists (it already selects that way). GNU behaviour unchanged. Not in this version. Further (far, far future): F22, select by an environment variable (`env_has`, `env_is`; never printed).

## 4. Schema

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `pid` | U64 | Free | LINUX, MACOS, WINDOWS | the target |
| 2 | `comm` | Str | Free | LINUX, MACOS, WINDOWS | its name |
| 3 | `signal` | Str | Free | LINUX, MACOS, WINDOWS | signal name, `0` for the check |
| 4 | `result` | Str | Free | LINUX, MACOS, WINDOWS | `sent`, `gone` (exited or its pid reused), `denied` (policy or EPERM) |

### 4.1 Field activation (`present` mask)

All four, always.

### 4.2 Plan lowering

None.

### 4.3 Pushdown support

None. `--sql` filters the result rows; it never decides who is signalled (use the matcher).

## 5. Actions

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `pkill.signal` | Admin | none at plan time; each target is checked at run time (`ctx.authorize_pid(pid, Admin)`, inside `ctx.signal`) |

`pkill --explain …` lists `pkill.signal`. pkill never signals itself: `ctx.own_pid()`
(api-0.83) is skipped silently, as procps skips itself. The native stages of its pipeline
are threads of that same process, so they are covered too. An external command in the same
pipeline is a separate process that `ctx` does not name; procps does not skip its own
pipeline either, so neither does pkill (NOTES.md says so).

## 6. Platform notes

`ctx.processes()` (api-0.82), on Linux, Android, macOS and Windows; elsewhere `Unsupported`: print
`pkill: <the message>` and exit 3. On Windows (api-0.159)
every signal but 0 ends the process at once, and a process Windows cannot run without is refused. The five `src/platform/` files are mandatory (04 §6).

## 7. Pitfalls (procps behaviours to match)

1. Exit status: 0 at least one process was signalled, 1 none matched (or none could be
   signalled), 2 a usage error, 3 a fatal error. Measured: `pkill -0 nosuchproc` → 1.
2. A target that cannot be signalled: `pkill: killing pid N failed: Operation not
   permitted` on stderr; the others are still signalled.
3. `-e`: `bash killed (pid 3383)` per target signalled.
4. `-SIGNAL` is read before getopt: `pkill -9 x`, `pkill -KILL x`; an unknown one is
   getopt's error (`pkill -BOGUS x` → `pkill: invalid option -- 'B'` + usage).
5. pkill never signals itself.
6. Goldens over a fixture (`GVNIX_TEST_PROC`): the signals land in `<dir>/signals` (`PID
   START SIG` per line); check that file with `record_files`.
7. The race test (exit gate): spawn and reap thousands of short-lived processes while
   pkill matches them; 0 wrong processes signalled in 10 000 tries.

## 8. Required golden cases

| Case id | What it covers | Suite |
|---|---|---|
| `pkill-name` | a name pattern, default TERM | text |
| `pkill-signal-num` | `-9` | text |
| `pkill-signal-name` | `--signal HUP` | text |
| `pkill-echo` | `-e` | text |
| `pkill-count` | `-c` | text |
| `pkill-none` | no match: exit 1 | text |
| `pkill-gone` | a target whose pid was reused before the pin by a process that does not match (fixture `reused/<pid>/`, api-0.99): not signalled, nothing in `signals`; and one reused by a process that does match: signalled (the new start time in `signals`) | text |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `pkill-err-usage`, `pkill-auth-denied`, plus one `pkill-actions-<n>` case per row of §5
- structured (G6): `pkill-jsonl`, `pkill-describe`, `pkill-sql-1`, `pkill-sql-2`, `pkill-select`, `pkill-route`, `pkill-unknown-field`
- pipeline (G7): `pkill-middle-stage`, `pkill-early-close`, `pkill-bounded-mem`, `pkill-pipefail`, `pkill-cancel`, `pkill-panic-isolation`

## 9. GNU differential matrix (G5)

`cargo xtask procdiff pkill` (docs/03 C55.5), with `-0` (no process is harmed) and `-e`/`-c`
so there is output to compare: each flag alone and in pairs. `differ=0` is required.

## 10. Benchmarks (G10)

- `pkill -0 -c sh` over the live system: ≤ 1.5× procps.

## 11. Allowed extra dependencies

None beyond `gvnix-applet-api` and its re-exports (and `applet-pgrep`, a path dependency, for the matcher).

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
