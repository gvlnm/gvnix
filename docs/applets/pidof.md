# `pidof` — Applet Spec Card

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.5 |
| Kind | Source |
| Input | None |
| Output | Rows |
| Compatible with (`gnu_ref`) | sysvinit-utils 3.08 |
| Upstream (`upstream`) | fresh |
| Platforms | Linux and Android, macOS, Windows (elsewhere `Unsupported` at run time) |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | none |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print the process ids of the named programs (01 M5.5 stretch). The reference is the `pidof`
Ubuntu 24.04 ships: sysvinit-utils 3.08's `killall5` run under the name `pidof`
(`/usr/bin/pidof -> ../sbin/killall5`), not procps (whose `pidof` Ubuntu does not install).
Its rules differ from pgrep's: a program name matches the base name of a process's
`argv[0]`, or its executable's path when the name is a path; scripts with `-x`.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** none in uutils (there is a uutils/procps `pidof`, but it follows procps, not
  the sysvinit one Ubuntu runs: read it for structure only). Fresh code over
  `ctx.processes()`; `UPSTREAM.md` says so. The behaviour is sysvinit 3.08's
  `src/killall5.c` (`main_pidof`, `matches`): read it and measure it, never assume.
- **Tests:** none to port (sysvinit has no test suite for pidof).

## 2. Flags — in scope

| Flag / operand | Meaning / notes |
|---|---|
| `PROGRAM…` | a name (matched against argv[0]'s base name and the executable's base name, as killall5 does) or a path (matched against the executable's path and argv[0]) |
| `-s` | single shot: the first pid only |
| `-x` | also scripts: a process whose argv[1] (the script) matches, when argv[0] is an interpreter |
| `-o PID` | omit this pid (repeatable; comma lists; `%PPID` is pidof's parent) |
| `-d SEP` | separator between pids (default a space) |
| `-q` | quiet: no output, the exit status only |
| `-n` | accepted: skip `stat` of NFS executables (no effect on Linux without NFS) |
| `-z` | also zombies and processes in `D` state (measure which killall5 skips without it) |

## 3. Flags — out of scope (pilot)

`-c` (same root directory: the process root is not read by the core yet) and `-m` are
refused with `UsageError::unsupported`; measure every other option killall5's `getopt`
accepts and refuse those you do not implement.

## 4. Schema

Rows `{pid, comm, program}`: `pid` (U64, Free), `comm` (Str, Free: the kernel's name),
`program` (Str, Free: the operand it matched). Text is killall5's: the pids on one line,
separated by `-d`'s SEP, descending as killall5 lists them (measure the order: it walks
`/proc` and prepends), a newline; nothing for no match.

### 4.1 Field activation (`present` mask)

All three, always.

### 4.2 Plan lowering

None.

### 4.3 Pushdown support

None.

## 5. Actions

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `pidof.read` | Read | none |

## 6. Platform notes

`ctx.processes()` (api-0.82; `Want { exe: true, .. }` for path operands). It answers on
Linux, Android, macOS and Windows; elsewhere it is `Unsupported`: print `pidof: <the message>` and exit 1. The five
`src/platform/` files are mandatory (04 §6).

On Windows killall5's rules are replaced: a name is the program's (any case, with or without `.exe`), an
operand with `/` or `\` its whole path; `-x` adds nothing.

## 7. Pitfalls (killall5 behaviours to match; measured in the reference image)

1. Exit status 0 when at least one pid is printed (or with `-q`, found), 1 otherwise; no
   operand: 1, silently. An unknown option: 1 and nothing on stdout (measure stderr).
2. A process renamed with `exec -a NAME` is found under NAME, not under its program's name;
   a full path (`pidof /usr/bin/sleep`) finds it by its executable too.
3. `pidof` lists itself when its own command line matches: `main_pidof` compares nothing against its own pid (`cargo xtask gnu-run pidof -- pidof` prints the reference's pid, exit 0; corrected 2026-12-01 from the pidof review, NOTES difference 3).
4. The order: `pidof sleep` printed `14 9 8` for pids 8, 9, 14: the newest first.

## 8. Required golden cases

Text goldens read a process fixture (`GVNIX_TEST_PROC`); killall5 cannot read it, so they are
`skip_gnu` with the expected text measured in the reference container (the live comparison
is G5's procdiff).

| Case id | What it covers | Suite |
|---|---|---|
| `pidof-name` | a name, several matches, the order | text |
| `pidof-single` | `-s` | text |
| `pidof-sep` | `-d ,` | text |
| `pidof-omit` | `-o` with a list | text |
| `pidof-script` | `-x` | text |
| `pidof-path` | a path operand | text |
| `pidof-none` | no match: exit 1, no output | text |
| `pidof-quiet` | `-q` | text |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `pidof-err-usage`, `pidof-auth-denied`, plus one `pidof-actions-<n>` case per row of §5
- structured (G6): `pidof-jsonl`, `pidof-describe`, `pidof-sql-1`, `pidof-sql-2`, `pidof-select`, `pidof-route`, `pidof-unknown-field`
- pipeline (G7): `pidof-middle-stage`, `pidof-early-close`, `pidof-bounded-mem`, `pidof-pipefail`, `pidof-cancel`, `pidof-panic-isolation`

## 9. GNU differential matrix (G5)

`cargo xtask procdiff pidof` (docs/03 C55.5) with `applets/pidof/tests/procdiff.yaml`: the
harness's processes (plain, renamed with `exec -a`, a script, a zombie, a stopped one),
every flag alone and in pairs, names and paths. `differ=0` is required.

## 10. Benchmarks (G10)

- `pidof sh` on the live host: ≤ 1.5× killall5.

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
| G5 GNU compatibility (procdiff; no upstream tests) | required | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
