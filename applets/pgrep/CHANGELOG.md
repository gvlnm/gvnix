# `pgrep` changelog

## 0.1.2 — Windows (api-0.159)

- `pgrep` is declared for macOS and Windows too, where it already worked.
- Nothing changes on Linux.

## 0.1.1 — unreleased

Review round 1 (REVIEW.md). Four fixes and one that is not this branch's to land:

- `exe` and `cwd` are read. `run()` asked the process table for `Want::default()`, so every
  structured row carried `null` for both however the query named them; the `Want` now comes
  from the query's present fields, as `ps` builds it, so a plain run still reads nothing extra
  and `--select exe`/`--sql "SELECT pid, exe, cwd"` gets the link reads it asked for. The
  fixture gained the `exe`/`cwd` links (none for the kernel thread and the zombie, whose fields
  are null on a real system) and goldens `pgrep-jsonl-exe`/`pgrep-jsonl-exe-cwd` are the pair.
- `-a` outranks `-l` in either order. procps picks the printed string with `if (opt_longlong)`
  alone (pgrep.c:745-749), so `-l -a` printed a name where the reference prints the command
  line. Six differential cases (both orders, on processes whose name and command line differ,
  and both orders again under `-n` and under `-v`),
  goldens `pgrep-list-name-full`/`pgrep-list-full-name`, one in-process test over both orders.
- `-a` sanitizes. A control character inside an argument used to reach the terminal raw;
  procps maps a newline to a space while reading (`read_unvectored`) and every other C0 control
  and DEL, and a UTF-8 lead byte it cannot use, to `?` (`escape_str`), byte by byte. `text.rs`
  does the same two steps, with unit tests for each class, and the fixture's 95 carries a tab
  and a newline for the golden `pgrep-list-full-control-chars`.
- `--signal <bad>` has no `pgrep: `. procps writes that one error with a plain `fprintf` and
  then `usage ('?')` (pgrep.c:918-927); the core prefixes a `UsageError`, so `run()` prints the
  message and the usage itself, status 2, before any criteria check, pattern or process table.
  The one corner the applet cannot make exact — a bad option after `--signal` — is NOTES.md
  known difference 2 and CONTRACT_REQUEST.md §2.
- The core's draft `tests/procdiff/pgrep.yaml` is superseded (its 13 cases are among the 62 in
  `applets/pgrep/tests/procdiff.yaml`) but still on `main`: it is outside `applets/pgrep/`, so
  the hub keeps its removal off a qwen push. Nothing references it any more.

## 0.1.0 — unreleased

- procps-ng 4.0.4's `pgrep` for the pilot: the pattern and its match flags (`-x -f -i`), the
  selection lists (`-P -g -s -t -u -U -G`, with names resolved through the account database and
  `0` meaning this process's own group and session), `-v`, `-n`/`-o`, `-c`, `-d`, `-l`, `-a`,
  `-h`/`-V`; procps' option loop (operands between options, values inside a cluster, a repeated
  option keeping its last value, glibc's long abbreviations), its usage and error text, its
  exit codes, and the `[name] <defunct>` command line of `-a`.
- Rows of `proc.process@1`, so `--sql`, `--select`, `--emit` and routes work on every field.
- The flags outside the pilot (spec card §3) are declared in `--help` and answered
  `not supported by gvnix yet`; NOTES.md carries that and the one regex message the core's
  engine still classifies differently.
