# `pwdx` upstream reuse record (08 §1.1)

Upstream: uutils/procps `src/uu/pwdx` @ `7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c` (`vendor/uutils-procps/src/uu/pwdx`, vendored 2026-12-07). The reference — the code this applet is — is procps-ng 4.0.4's `src/pwdx.c` (`check_pid_argument`, `usage`, `main`), read from the upstream tree and measured case by case in the pinned reference image (`tests/gnu-ref/Dockerfile`, `procps=2:4.0.4-*`); the measurements are `applets/pwdx/tests/procdiff.yaml` and the recorded `tests/golden/errors.yaml`.

uutils' `pwdx` is close to procps' — the same operand loop shape, the same `/proc/` prefix rule, the same three messages — but it decides what a pid *is* with Rust's `usize::parse` where procps runs glibc's `strtol`, and it speaks through clap where procps speaks through `getopt_long` and its `usage()` macros. Where it differs from procps-ng 4.0.4 on a `gnu-run` check, the reference wins (card §1.1); the differences are below, each with a measurement behind it.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `command` (the option table) | `pwdx.rs::uu_app` | adapted | procps' option loop is `getopt_long` over `Vh` only: `-h`/`--help` and `-V`/`--version` with no arguments, and the core's option walker checks the rest. uutils' `override_usage` is procps' usage shape minus the procps header/footer, so the usage *text* is procps' (recorded from the reference, `args::USAGE_TEXT`), not uutils' |
| `check_pid` (the operand check) | `pwdx.rs::uumain`'s `strip_prefix`/`parse::<usize>` | fresh (procps' `check_pid_argument`) | the reference runs glibc's `strtol` base 10 after stripping a leading `/proc/`: white space and `+`/`-` are its, `pid < 1` refuses `0`, trailing junk refuses (`1x`, `1 1`), and overflow is `ERANGE` (`18446744073709551616` is invalid where uutils' `usize::parse` would refuse it too but for a different reason and print it differently). `args::check_pid` reproduces `strtol`'s acceptance set; measured in `pwdx 077`, `pwdx 99999999999999999999`, procdiff `overflow` |
| the operand loop (`run`) | `pwdx.rs::uumain`'s `for pid_str in pids` | adapted | same loop, same three outcomes (`println!("{pid_str}: {}")` / `eprintln!("{pid_str}: No such process")` / `Permission denied`), with two reference-faithful changes: the invalid-operand check is *inside* the loop and ends the run at the bad operand after the lines of the good operands before it stay (measured:
`pwdx 77 self` prints `77: No such process` first, then `pwdx: invalid process id: self`), and the lines come in argument order, not pid order (measured: `pwdx 1 99999 77` interleaves the streams in operand order — NOTES.md known difference 1 against the card's §7 sentence) |
| the pid used to read | `pwdx.rs::uumain`'s `sys.process(Pid::from(pid))` | adapted | procps reads `/proc/<pid>/cwd` with `readlink` and takes `errno`: `ENOENT` is `No such process`, anything else prints `strerror`'s text (`EACCES` is `Permission denied`) and goes on. gvnix reads it with `ctx.process(pid, Want { cwd: true, .. })` (card §1) and maps `Ok(None)` to the first and a `cwd: None` to the second; a pid past `u32::MAX` names no process the API can open, so it is the same `No such process` (measured: the reference answers it for `9223372036854775807`) |
| `-h`/`-V` | `pwdx.rs::uumain`'s clap actions | fresh (procps' loop) | procps exits *inside* its option loop (`usage(EXIT_SUCCESS)` for `-h`, the version line for `-V`), so operands after them are never read: `pwdx invalid -h` prints the usage with status 0. The core's option walk already reproduces that (the ids `help`/`version` end the loop, 04 §2); `args::Display` picks up the result and `run` prints the recorded bytes |
| `describe`, `schema`, `plan`, `actions`, `run` (typed half), `text` | none | fresh (gvnix-native) | the card's §4/§5: `gvnix.pwdx@1` rows `{pid, cwd}`, `pwdx.read` always, `OutputKind::Bytes` for `-h`/`-V` (as pidof has). The text formatter binds rows to operands by pid so the operands the run did not find never take a row |

## Excluded upstream tests

None. `cargo xtask uutils-tests pwdx` finds 9 tests in `vendor/uutils-procps/tests/by-util/test_pwdx.rs`; all 9 are ported under their upstream names in `tests/uutils.rs`.

## Upstream bugs found

1. **The messages are clap's, not glibc's.** uutils reports through clap and `USimpleError`:
   `--definitely-invalid` gets `error: unexpected argument '--definitely-invalid' found` where
   procps' `getopt_long` says `pwdx: unrecognized option '--definitely-invalid'` and prints the
   usage, and `--version` prints uutils' own version line where the reference prints
   `pwdx from procps-ng 4.0.4`. uutils' tests assert only `stderr_contains` of the message body
   and the exit code, so the ported tests pass on either; the reference's bytes are what the
   recorded goldens (`tests/golden/errors.yaml`) and procdiff pin.
2. **`usize::parse` accepts and refuses different text than `strtol`.** Leading white space
   (` 77` is pid 77 on the reference, refused by uutils), `strtol`'s leading `+` (both accept it),
   and overflow (`ERANGE`, so `18446744073709551616` is invalid on the reference — uutils would
   refuse it as unrepresentable anyway, but through a different rule); `args::check_pid` is
   `strtol`'s acceptance set, and `tests/uutils.rs::test_invalid_pid` is the reference's invalid
   set.