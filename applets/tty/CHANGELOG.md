# `tty` changelog

## 0.1.1 — unreleased

Polish from the G12 review of 0.1.0 (job 225). No behaviour change to any GNU-measured
output:

- `--help` no longer shows an `Arguments: [OPERAND]...` section: the operand positional is
  declared only so `parse()` can print GNU's `extra operand ‘x’` with GNU's quoting, and
  GNU's help has no `Arguments:` section (measured, GNU 9.4). It is hidden as
  `applets/hostid` hides its own. `tty x` is still refused at status 2.
- `quiet` is declared once in `src/args.rs`: `.visible_alias("quiet")` alone (the pairing
  `.alias` + `.visible_alias` said the same thing twice). It is still accepted and still
  listed in the help, as GNU's `-s, --silent, --quiet` line has it (G11).
- `NOTES.md` carries the Windows line spec card §6 asks for: the core answers `Unsupported`
  there, which the not-a-terminal branch turns into GNU's `not a tty` at status 1.
- New unit tests for spec card §7 pitfall 5, which no golden can pin (a runner's stdin is
  never a terminal, so `echo | tty` passes even if the carried `ParseCtx::stdin_tty` flag
  were ignored): `src/run.rs` drives `run()` with that flag set by the test and asserts GNU's
  `not a tty`/1 for a stage behind a pipe. The pin's precedence over the flag
  (`GVNIX_TEST_TTY=NAME` names a terminal even for a stage reading a pipe, api-0.122) is
  pinned by `the_pin_names_a_terminal_for_a_stage_that_reads_a_pipe` and analysed in
  `NOTES.md` under "Open questions for review": inverting it would empty the four `[hook]`
  golden cases, including the card's required `tty-terminal`.

## 0.1.0 — unreleased

- Initial implementation: the terminal on standard input's name via
  `RunCtx::stdin_tty_name` (api-0.122), `-s, --silent, --quiet`, GNU's refusals at
  status 2 (`TTY_FAILURE`), a failed write at 3, the `GVNIX_TEST_TTY` test hook.