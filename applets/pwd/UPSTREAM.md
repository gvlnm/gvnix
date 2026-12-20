# `pwd` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/pwd` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/pwd`). Behaviour reference: GNU coreutils 9.4

Everything below was read in the vendored tree; line numbers are from those files. GNU
line numbers are coreutils 9.4 (`https://ftp.gnu.org/gnu/coreutils/coreutils-9.4.tar.xz`,
`src/pwd.c`); measurements are `cargo xtask gnu-run pwd -- …` and the reference image,
2026-12-02, recorded in NOTES.md.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| option ids (`OPT_LOGICAL`, `OPT_PHYSICAL`, `ARG_DIR`) | `src/uu/pwd/src/pwd.rs:17-19` | verbatim | same ids, so `command()`/`parse()` read as upstream's; `ARG_DIR` is `operands` here |
| `command()` (`uu_app`) | `pwd.rs:139-166` | adapted (08 §1.1) | same options and `infer_long_args(true)`; `--help`/`--version` declared as `SetTrue` flags with the ids `help`/`version` (GNU has no `-h`/`-V`, so clap's built-ins are disabled and the core's 04 §2 handling applies); GNU's help wording; `require_order(true)` added — GNU's optstring is `"+"` (`pwd.c:198`), everything after the first operand is an operand (`pwd x --help` warns, it does not print help; measured), while upstream leaves it to clap's permuting default; `args_override_self(true)` kept, though the last-of-`-L`/`-P` decision does not use it (next row); the hidden `Append` positional kept — operands warn, they do not error |
| mode selection (the option half of `uumain`) | `pwd.rs:99-122` | adapted | upstream asks clap `get_flag(Physical)` / `get_flag(Logical)` (testing the physical branch first) and declares `-P`.overrides_with(`-L`), which does not depend on argument order: GNU's getopt keeps the *last* option seen, in both orders (measured 2026-12-02). `parse()` replays glibc's option loop over `ParseCtx::args` (`args::scan`): every `-L`/`-P` occurrence in command-line order, clusters included (`-PL` ends on `P`), and the first `--help`/`--version` occurrence, which ends the loop (`pwd.c:200-215`); the `$PWD`/`POSIXLY_CORRECT` half stays in `run()` |
| `looks_reasonable` | `pwd.rs:63-96` | verbatim (logic), copied into `src/upstream/paths.rs` | same three checks, including the `as_encoded_bytes` component scan ("use `as_encoded_bytes` since `.` and `..` are valid unicode", `pwd.rs:70-71`) and the `(dev, ino)` identity compare; only the `sys` source is swapped: `std::fs::metadata` → `ctx.fs().metadata(p, true)` so the policy applies (04 §5). GNU 9.4 does the same thing: strace in the reference image shows `newfstatat(AT_FDCWD, "$PWD")` + `newfstatat(AT_FDCWD, ".")` and no `getcwd` for a good `$PWD`; a failing stat is a mismatch there too |
| `physical_path` | `pwd.rs:21-37` | adapted | on Unix the stage's directory *is* the physical name — `getcwd(3)` reconstructs it from the inode chain — so `env::current_dir()` becomes `RunCtx::cwd` (04 §6 forbids `std::env::current_dir` in applet code; the core resolved it, `crates/gvnix-cli/src/lib.rs:440`). The `#[cfg(not(unix))]` `std::fs::canonicalize` branch is kept under its cfg |
| `logical_path` | `pwd.rs:40-115` | verbatim (logic), copied into `src/upstream/paths.rs` | same body, same `#[cfg(windows)]` early return ("`getcwd()` on Windows seems to include symlinks"); upstream reads `std::env::var_os("PWD")` at the call site, here the caller passes `ctx.env("PWD")` (04 §6) |
| `uumain` (mode default, operands, printing) | `pwd.rs:99-137` | adapted where forced | the `POSIXLY_CORRECT` default is upstream's (`else if logical \|\| env::var_os(POSIXLY_CORRECT).is_some()`); `env::var_os` → `ctx.env` (04 §6). `show_error!("ignored operands")` → `io.err().line(b"pwd: ignoring non-option arguments")`: GNU's message is that exact line, one per run however many operands (`pwd.c:236-239`, measured); `println_verbatim` → `io.out().line(bytes)` |
| the `\\?\` prefix strip | `pwd.rs:124-131` | verbatim | kept with its `#[cfg(windows)]`, including upstream's own `to_string_lossy` note |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_deleted_dir` | the state is unreachable for a gvnix stage: the applet must read the directory from `RunCtx::cwd` (04 §6), and when `getcwd(3)` fails the core hands the stage `PathBuf::from(".")` (`crates/gvnix-cli/src/lib.rs:440`, `unwrap_or_else`). Measured 2026-12-02: GNU 9.4 in the reference image, in a removed directory — stderr ``pwd: couldn't find directory entry in ‘..’ with matching i-node``, exit 1; `gvnix-dev pwd` there prints `.` with exit 0. The applet cannot tell that stage from one the core pointed at `.` deliberately, and calling `getcwd` itself is 04 §6's forbidden path. The gap is core-side (the fallback should be a startup error, or the errno carried); recorded in NOTES.md for the owner. Upstream's own expected string, `pwd: failed to get current directory: No such file or directory`, is upstream's message, not GNU 9.4's — the ported tests are compared against GNU, so this exclusion loses nothing that G4/G5 could pin |

## Upstream differences found

| # | Where | What | Evidence |
|---|---|---|---|
| 1 | `pwd.rs:114-122, 152-157` | the mode is `if get_flag(Physical) … else if get_flag(Logical) …` with `-P`.overrides_with(`-L`): the branch order happens to get one of the two mixed orders right, but `overrides_with` is not order-sensitive, so nothing in upstream makes `pwd -L -P` print the physical name when `-P` should win *only because it came last* — and `pwd --physical --physical` vs. permuting (`pwd x -L`) depends on clap's operand handling, not on GNU's `"+"` optstring. | GNU keeps the last option seen: measured both orders in the reference image 2026-12-02 (`-P -L` → `$PWD`, `-L -P` → resolved); `pwd.c:206-213` sets `logical = 1` / `physical = 1` without clearing the other, and `main` tests `physical` first (pwd.c:223-227) |
| 2 | `tests/by-util/test_pwd.rs` (`test_deleted_dir`) | upstream asserts its own message `failed to get current directory: No such file or directory`; GNU 9.4 prints ``couldn't find directory entry in ‘..’ with matching i-node`` | measured in the reference image 2026-12-02 (host GNU 9.4 agrees) |
| 3 | `pwd.rs:101` | upstream reads `$PWD` with `std::env::var_os`, i.e. the *process* environment, not a stage environment | forbidden in applet code (04 §6); `ctx.env("PWD")` here — no behavioural difference while the core's environment is the process's, and the golden suite can pin `$PWD` per case |
