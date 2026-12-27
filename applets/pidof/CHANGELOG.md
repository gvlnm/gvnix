# `pidof` changelog

## 0.1.1 — Windows (api-0.159)

- **`pidof` works on Windows**: it goes by the program's name, with or without `.exe` and whatever
  the case, or by its whole path. It found only programs started without a path.
- It is declared for macOS too, where it already worked.
- Nothing changes on Linux.

## 0.1.0 — unreleased

Initial implementation: sysvinit-utils 3.08's `main_pidof` (`src/killall5.c`), the code Ubuntu
ships as `/usr/bin/pidof`.

- **The plan is killall5's loop, not a filter chain.** One `ProcessScan` feeds an `Or` of one
  `MatchArm` per operand, in the order the operands were given, and the arms run in that order
  with `single` stopping the search after the first match of each operand (`plan.rs`, `matcher.rs`;
  card §4). `-s` therefore picks each operand's newest match, not the highest pid: `pidof -s sleep
  worker` under the fixture answers `142 143`, one per operand. `actions.rs` publishes `pidof.read`
  as a plain `Read` with no `resources` (`AuthSubject::any()` is all uids and all pids, and the
  action never writes), so `--policy deny` is what denies it — golden `pidof-auth-denied`.
- **`match_program` is killall5's, including the half that can only be reached off Linux.** The
  four `PATH`-searched cases (`pgrep.c`'s four-way test in `find_pid_by_name`) are `Path::Full`,
  which compares the operand to the exe link and, when the link cannot be read, falls back to
  "every process whose exe ends with this name" — how both sides find `/sbin/kthreadd`, which
  cannot be read; `Path::Basename`, the same rule for an operand that is not absolute; and
  `Path::ExeBasename`, reachable only when no working directory came back (Android without
  `/proc/self/cwd`, or the fixture hook set), where a bare name is matched against the exe link's
  basename alone. `Path::Miss` compares a realpath to the exe link, which is how a process renamed
  with `exec -a` is found under the name it was started with and not under its program's, and how a
  deleted executable is found by the path it no longer has. The card's §7.5 is pgrep's rule; §7.2
  and the measured cases are killall5's, and the two disagree — NOTES.md, `matcher.rs`.
- **A zombie is kept by the scan and not by the matcher.** killall5 filters it where it builds the
  list (`readproc`, `!list_dz_processes && state == 'Z' → return`), and the same clause is what
  makes `-z` list the zombie *before* its still-alive sibling; `proc_state` answers `Zombie` from
  `status`'s `State:` line, which `state_code` turns into the character. `Zombie`/`Idle` are the
  schema's only state vocabulary — `TaskState` has no Linux `I` — and a kernel thread's `0` is
  `Sleeping`, because killall5's test is `!= 'Z'` and its answer includes them.
- **Output text is `PdText`, and it has killall5's shape.** `fmt = "%d"`, `sep = ' '` written
  between records and never before the first or after the last, and one trailing newline only when
  something was written and the separator is not NUL (`-d ''` separates with the NUL byte, because
  `sep = optarg[0]` takes the first byte of an empty argument as byte 0). `-q` is the renderer's
  `if (~flags & PIDOF_QUIET)` and so does not reach the structured path (NOTES.md deviation 2).
- **The option loop is written out rather than read out of clap** — the order and repetition of the
  `-o` lists, `%PPID` and glibc `atoi` (including `atoi` accepting optional whitespace, a sign, and
  garbage after the digits), `-d`'s first byte, and the position of a bare `--`. `args.rs` says why
  and CONTRACT_REQUEST.md asks for the two API facts that would let it go away. `-c` and `-m` are
  listed in `--help` in killall5's order and refused with gvnix's own message (card §3).
- **`--sql`, `--select`, `--emit jsonl` and `--port` over `proc.pidof@1`** (`pid`, `comm`,
  `program` (`pid: U64`, the other two `Str`), all `Free`; `lowering: Opaque`, no declared pushdown
  — `gvnix explain` shows the Scan and the Select). The unknown-field message is the one card §4
  asks for, and the fixture goldens `pidof-jsonl`, `pidof-describe`, `pidof-sql-1`…`pidof-sql-4`,
  `pidof-select` and `pidof-route` are its records.
- **Fixture** (`tests/fixtures/proc`) with the setproctitle process (143), the stopped process
  (142, which killall5 lists), the zombie (81, which it does not without `-z`), the deleted exe
  link (141, with the ` (deleted)` suffix on its `exe` symlink), the script (140, `/bin/sh
  /tmp/backup.sh`), the kernel thread (2, empty cmdline and `comm=kthreadd`), and `-bash` as the
  `--` case. `exe` is a fixture-relative absolute link so the core's `read_link` resolves it
  without escaping the tree.
- **Tests.** 53 lib tests (option loop, atoi, the `%PPID`/`%ppid` forms, the matcher's rules under
  `Env::root` and `Env::not_root`, the text formatter's separators, the plan's order);
  `tests/uutils.rs` drives the real `gvnix-dev` binary against processes started on the test host
  (`GVNIX_TEST_BIN`), including the case that says a `pidof` run is not exempt from its own name;
  120 golden cases over the five suites (22 text, 16 structured, 9 pipeline, 11 errors, and 62
  edge — 16 authored here and the rest the generated set, which brings in the huge-operand, the
  invalid-UTF-8 and the fifo cases); `tests/procdiff.yaml` is 85 live cases against `/usr/bin/pidof` in the pinned reference
  image, with the one excluded combination named in the file header.
