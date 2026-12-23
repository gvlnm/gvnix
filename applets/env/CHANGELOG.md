# `env` changelog

## 0.1.1 — regression tests for the uutils CVEs

- Golden case `cve-2026-35377-S-single-quote-backslash-literal` (docs/etc/cve1.md):
  `env -S "V='a\bc'" printenv V` prints `a\bc` — a backslash inside single quotes is text,
  as in GNU 9.4 (uutils processed escapes there too). Expectation is GNU's; no code change
  was needed (the row passed on 0.1.0).

## 0.1.0 — unreleased

- Initial implementation: `-i`, `-0`, `-u NAME`, `-C DIR`, `-S S`, `NAME=VALUE`,
  `COMMAND [ARG]…`, and a mere `-` implying `-i`.
- `-S` splits with uutils' state machine, adapted to bytes and corrected to GNU 9.4 in three
  places (`\<newline>`, `#`, an unset `${VAR}`) — `UPSTREAM.md`.
- The environment is never mutated: `-i`/`-u`/`NAME=VALUE` become an `EnvDelta` for the
  command, and the printed list follows glibc's `putenv`/`unsetenv` order.
- A `COMMAND` that names a gvnix applet runs in the stage (`run_applet`); anything else is
  spawned, with GNU's `126`/`127` and the `use -[v]S` hint. From api-0.62 the core runs both
  as GNU's `exec` would: `-C DIR` moves either kind (`RunCtx::with_cwd`), the child gets the
  stage's own streams when they are OS files, a file with no `#!` is run by `/bin/sh`, a
  command ends when the command does, and a signal is `128 + signal`.
- An empty `-C DIR` is `cannot change directory to '': No such file or directory`, 125. That
  is the core's answer (api-0.63 makes an empty path `ENOENT` in every `AuthFs` call); with
  api-0.62 the applet ran the command instead. `env-chdir-empty`.
- `-u NAME` with a name `unsetenv` refuses (empty, or holding `=`) is
  `cannot unset ‘NAME’: Invalid argument`, exit 125 — and not attempted under `-i`, as GNU
  9.4's `env.c:824-832` does not attempt it.
- `-v`/`--debug` and the four signal options are listed in `--help` and refused
  (spec card §3). The refusal comes last of the argument answers, because `env.c` accepts
  those options and its loop carries on: a glibc error, `--help`/`--version`, an invalid
  `-u` name, and the two consistency checks of `env.c:849-859` are all answered first
  (`env-err-refused-then-help`, `-null`, `-chdir`, `-unset`).
- CONTRACT_REQUEST.md asked for five core pieces; api-0.62 answered 1, 2, 3
  and 5, and §4 (a message that holds a byte) stays open. NOTES.md records what differs from
  the reference today.
