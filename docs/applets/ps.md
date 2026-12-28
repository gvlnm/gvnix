# `ps` — Applet Spec Card

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | M5.5 |
| Kind | Source |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | procps-ng 4.0.4 |
| Upstream (`upstream`) | uutils/procps `src/uu/ps` @ `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` (main; `vendor/uutils-procps/src/uu/ps`) |
| Platforms | Linux and Android in the pilot (others build; `Unsupported` at run time) |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

A snapshot of the processes as rows of `proc.process@1`, selected and formatted with
procps's three option grammars: UNIX (`-e -f`), BSD (`aux`) and GNU long options. `-o`
lowers to the projection and `--sort` to the plan's ORDER BY, so `ps -e --sql "SELECT pid,
user, rss WHERE rss > 100M ORDER BY rss DESC LIMIT 5"` is one stage.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-procps/src/uu/ps/` (`parser.rs`, `picker.rs`, `mapping.rs`,
  `sorting.rs`); `process_selection.rs` uses `pgrep`'s process code. The process list comes
  from `ctx.processes()`, never from `/proc` directly.
- **Tests:** `vendor/uutils-procps/tests/by-util/test_ps.rs`: every test for in-scope flags.

## 2. Flags — in scope

| Flag / operand | Meaning / notes |
|---|---|
| (none) | the processes with the caller's effective uid and terminal; `PID TTY TIME CMD` |
| `-e`, `-A` | every process |
| `-f` | full format: `UID PID PPID C STIME TTY TIME CMD` |
| `-F` | extra full: `UID PID PPID C SZ RSS PSR STIME TTY TIME CMD` |
| `-l` | long: `F S UID PID PPID C PRI NI ADDR SZ WCHAN TTY TIME CMD` |
| `-p, --pid PID,…` | by pid |
| `-u, --user USER,…` / `-U` | by effective / real user |
| `-C NAME,…` | by command name |
| `--ppid PID,…` | by parent |
| `-o, --format FIELD[=HEADER],…` | the columns (procps names: `pid,user,rss,comm,args,…`) → projection |
| `--sort [+-]KEY,…` | → ORDER BY |
| `--no-headers` | |
| `-w`, `w`; `--cols N`, `--columns N`, `--width N` (0.1.8) | the width: once at least 132, twice no limit; `N` columns. Without them the terminal's (`COLUMNS` first), and no limit in a pipe or file |
| `aux`, `ax`, `u`, `x` (BSD) | `u`: `USER PID %CPU %MEM VSZ RSS TTY STAT START TIME COMMAND`; `a`: all with a terminal; `x`: without one too |
| `-L`, `-T`, `H` (0.1.4, owner 2026-12-02) | one row per thread (`ctx.threads(pid, want)`, api-0.114). `-L` adds an `LWP` column after `PID`, `-T` an `SPID` column; `CMD`/`COMMAND` is the thread's own name (`u sort` for a gvnix stage), except with `-f` and BSD `H`, where it is the process's command line (§7.8). `-o` takes `lwp`, `spid`, `tid` (the thread id) and `nlwp` (the thread count, also without `-L`) |

## 3. Flags — out of scope (pilot)

Forest (`f`, `--forest`, `-H`), `-m` (threads after their process), `-O`, `j`/`-j`, `s`, `v`, `X`,
`Z`/`--context`, `-N`/`--deselect`, `-t`/`t` by terminal, `-g`/`-G`, `e` (environment, never shown: secrets). Refuse with
`UsageError::unsupported`.

## 4. Schema

`proc.process@1` (`gvnix_applet_api::procs::PROCESS`): every field of 04 api-0.82.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | pid, tty, cputime, comm |
| `-f` | uid/user, pid, ppid, pcpu, start, tty, cputime, args |
| `-l`, `-F`, `u` | the fields of their columns |
| `-o F` | exactly F |
| `--sql`/`--select` | what the query names |

### 4.2 Plan lowering

`--sort` → the Sort node; `-p`/`-u`/`-C`/`--ppid` → a filter on `pid`/`euid`/`comm`/`ppid`.

### 4.3 Pushdown support

Projection (`Want`: `exe`, `cwd`, `wchan` read only when present; names looked up only when
`user`/`group` are), filter on Free fields.

## 5. Actions

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `ps.read` | Read | None |

## 6. Platform notes

`ctx.processes()` (api-0.82). Off Linux and Android: `ps: <the message>`, exit 1.

## 7. Pitfalls (procps behaviours to match)

1. Columns and widths are procps's (`ps/output.c`): right-aligned numbers, `TIME` as
   `[DD-]HH:MM:SS`, BSD `TIME` as `M:SS`, `STIME`/`START` as `HH:MM` today and `MonDD`
   before, `CMD` is `args` (or `[comm]` when empty) and is cut at the terminal width.
2. `STAT` (BSD) is the state plus `<` (nice < 0), `N` (nice > 0), `L`, `s` (session leader),
   `l` (threads > 1), `+` (in the terminal's foreground group: `pgid == tpgid`).
3. `C` and `%CPU` are procps's integer and one-decimal forms of `Snapshot::pcpu`.
4. A bare `ps` selects by effective uid and the caller's terminal.
5. Volatile columns (`%CPU`, `TIME`, `START`, `VSZ`, `RSS`) are compared by shape in the
   differential.

8. **Threads** (0.1.4; measured 2026-12-02 in the reference image on a gvnix pipeline whose
   stages are threads `u sleep` and `u cat`):
   ```
   $ ps -L -p 7                          $ ps -T -p 7
       PID     LWP TTY          TIME CMD     PID    SPID TTY          TIME CMD
         7       7 ?        00:00:00 gvnix      7       7 ?        00:00:00 gvnix
         7       9 ?        00:00:00 u sleep   7       9 ?        00:00:00 u sleep
         7      10 ?        00:00:00 u cat     7      10 ?        00:00:00 u cat
   $ ps -L -o pid,lwp,nlwp,comm -p 7
       PID     LWP NLWP COMMAND
         7       7    3 gvnix …
   ```
   `ps -eLf`: `UID PID PPID LWP C NLWP STIME TTY TIME CMD`, `CMD` the process's command line
   on every thread's row; `ps H -p 7`: one `PID TTY STAT TIME COMMAND` row per thread, each
   with the process's command line. A thread's other fields (`TIME`, `STAT`) are its own
   (`/proc/<pid>/task/<tid>/stat`). procdiff's fixture has such a process (`/gvnix sleep 10008
   __p__ cat`, xtask/src/procdiff.rs).

## 8. Required golden cases

| Case id | What it covers | Suite |
|---|---|---|
| `ps-default` | no options | text |
| `ps-ef` | `-ef` | text |
| `ps-aux` | `aux` | text |
| `ps-l` | `-l` | text |
| `ps-F` | `-F` | text |
| `ps-o` | `-o pid,ppid,comm` | text |
| `ps-sort` | `--sort -rss` | text |
| `ps-p` | `-p 1` | text |
| `ps-no-headers` | `--no-headers` | text |
| `ps-threads-L` | `-L` over a fixture process with a `task/` directory of three threads | text |
| `ps-threads-T` | `-T` | text |
| `ps-threads-nlwp` | `-o pid,nlwp,comm` | text |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `ps-err-usage`, `ps-auth-denied`, plus one `ps-actions-<n>` case per row of §5
- structured (G6): `ps-jsonl`, `ps-describe`, `ps-sql-1`, `ps-sql-2`, `ps-select`, `ps-route`, `ps-unknown-field`
- pipeline (G7): `ps-middle-stage`, `ps-early-close`, `ps-bounded-mem`, `ps-pipefail`, `ps-cancel`, `ps-panic-isolation`

Goldens read a fixture tree (`GVNIX_TEST_PROC`).

## 9. GNU differential matrix (G5)

The namespace differential (docs/03 §8.5): procps's `ps` and gvnix's on the same fixed set of
processes in a private pid namespace of the pinned container; each format alone, with `-p`,
`-u`, `--sort`, `-o`.

## 10. Benchmarks (G10)

- `ps -e` and `ps aux` on the live system: ≤ 1.5× procps.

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
