# `dirname` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/dirname` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/dirname`)

Upstream is one pure function plus an output loop, and both are reused: `dirname_string_manipulation`
is copied **verbatim** into `src/upstream/dirname.rs`, `command()` starts from its `uu_app()`,
and `run()` keeps the shape of its `uumain` output loop. Nothing in this applet is fresh
except the two doc/test helpers the contract requires (`help_text`, `version_text`).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `dirname_string_manipulation` | `src/uu/dirname/src/dirname.rs` | **verbatim** | pure (no I/O): every line is kept, including the `root_len` guards that are no-ops when `root_prefix_len` returns 0 — which is exactly what upstream's Linux build compiles to |
| `is_sep` | same | **verbatim** (upstream's `#[cfg(not(windows))]` version, attribute dropped) | 04 §7 and 04 §6: a platform `#[cfg]` may not appear outside `src/platform/`. The body is unchanged (`std::path::is_separator`), and it is what upstream uses on Linux |
| `root_prefix_len` | same | **verbatim** (upstream's `#[cfg(not(windows))]` version, attribute dropped) | same reason |
| `#[cfg(windows)] root_prefix_len` (reads `Component::Prefix`, `unsafe`, `OsStr::from_encoded_bytes_unchecked`) | same | **not copied** | Windows separators are deferred (spec card §6); `unsafe` and `std::os::*` are also only allowed under `src/platform/` (04 §6–§7). Recorded here so the omission is visible; `src/platform/windows.rs` holds the required stub |
| `#[cfg(windows)] is_sep` (`b == b'/' \|\| b == b'\\'`) | same | **not copied** | same reason |
| `mod options::{ZERO, DIR}` | same | **verbatim** (ids `zero`, `dir`) | so `command()`/`parse()` read as upstream's. `HELP`/`VERSION` ids are ours: upstream gets those from clap |
| `uu_app()` → `args::command()` | same | **adapted** | same option (`-z/--zero`, `SetTrue`), same hidden `dir` positional with `ValueHint::AnyPath`, same `infer_long_args(true)` and `args_override_self(true)`. Changed: GNU `dirname.c` `long_options` order (`zero, help, version`) so the core's ambiguity wording matches glibc; GNU's English help text and examples instead of `uucore::translate!`/`format_usage!`; `--help`/`--version` declared as long-only flags with `disable_help_flag`/`disable_version_flag`, because clap's automatic `-h`/`-V` accept options GNU rejects ("Upstream bugs found" 1). No `trailing_var_arg`: GNU's optstring here is plain `z`, not `+z` ("Upstream bugs found" 2 explains why this differs from `basename`) |
| `uumain()` (line ending, operand collection, missing-operand error) → `args::parse()` | same | **adapted** | the same `-z` → line ending and the same `missing operand` check; as a `UsageError` whose text is GNU's, with the core adding the program name, the "Try …" line and GNU's exit code 1 (`USAGE_EXIT` stays 1, which is what GNU `dirname` uses). `UUsageError::new(1, …)` becomes `UsageError::new("missing operand")` |
| `uumain()` output loop → `run::run` | same | **adapted** | `uucore::os_str_as_bytes(path).unwrap_or(&[])` → `name.as_encoded_bytes()` (04 §1 forbids a `uucore` dependency, and on unix `as_encoded_bytes` is total — no `unwrap_or(&[])` fallback needed); `print_verbatim(result_os)` + `write!("{line_ending}")` → one `io.out().line_with(result, term)`; `LineEnding::from_zero_flag(matches.get_flag(ZERO))` → the terminator byte; a closed downstream is `Flow::Stop` → `Ok(Status::OK)` instead of a write error; `ctx.cancelled()` per operand. Upstream's `#[cfg(unix)]`/`#[cfg(not(unix))]` write split is dropped with the rest of the Windows code |
| `uu_app().print_help()`, `uucore::crate_version!()` | same | **fresh** (`help_text`, `version_text`) | the banner and license lines name gvnix, as `echo`/`basename` do; G11 asks for every in-scope option to be listed, not GNU's bytes. `command()` renders the help directly — `dirname` has no value-taking option, so unlike `basename` it needs no rendering twin |
| `src/uu/dirname/src/main.rs` | same | not needed | the multicall binary is the core's dispatcher |
| upstream `#[test]`s in `src/uu/dirname` | none exist | n/a | |
| unit tests for the algorithm | none upstream (only `tests/by-util`) | **fresh**, in `src/upstream/dirname.rs` | G3 item 4 asks for the core logic to be tested directly; every expectation is the byte string the pinned GNU prints for the same name |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_win_backslash_as_separator` | `#[cfg(windows)]` in upstream: it exercises `\` as a separator, which is deferred for this applet (spec card §6 "Windows separators deferred"). The code that decides it (upstream's `#[cfg(windows)] is_sep`) is deliberately not copied, so the behaviour cannot be shown here; the applet still compiles for the Windows targets (G1) |
| `test_win_path_prefixes` | same, and additionally needs upstream's `#[cfg(windows)] root_prefix_len` (`std::path::Component::Prefix`, `unsafe`), which may not live outside `src/platform/` (04 §6–§7) |

All 21 remaining tests in `tests/by-util/test_dirname.rs` are ported to `tests/uutils.rs`
with their upstream names and pass **verbatim** — no assertion was changed:
`cargo xtask uutils-tests dirname` → "23 upstream tests, 21 ported, 2 excluded, 0
unaccounted", 21 passed, 0 failed. (`test_dirname_non_utf8_paths` and
`test_trailing_dot_non_utf8` pass unchanged: the applet writes the operand's bytes back out.)

## Adapted upstream tests

None.

## Upstream bugs found

1. **`-h` and `-V` are accepted where GNU rejects them.** `uu_app()` sets
   `Command::version(..)`, so clap contributes `-h/--help` and `-V/--version`. GNU coreutils
   9.4 `dirname.c` uses the optstring `z` with long-only `--help`/`--version`, so
   `dirname -h` and `dirname -V` are `invalid option -- 'h'` / `invalid option -- 'V'` there
   (exit 1). Verified with `cargo xtask gnu-run dirname -- -h` and `-- -V`. Our `command()`
   declares the two long options explicitly and disables clap's automatic flags, so we match
   GNU. No upstream test covers this (`test_help`/`test_version` do not exist upstream).
2. **Upstream has no test for the option *position* rules**, which is where `dirname` differs
   from its sibling `basename`: GNU's `dirname` optstring is plain `z` (no leading `+`), so
   options are recognised anywhere — `dirname a -z` prints `.` NUL-terminated, and
   `dirname x -q` is `invalid option -- 'q'`. Proven with
   `cargo xtask gnu-run dirname -- a -z` and `-- x -q`. We match it with no applet code
   (no `trailing_var_arg`); the golden cases `dirname-option-after-operand` and
   `dirname-err-usage-bad-option-after-operand` and the gnu-diff rows `["a/b", "-z"]`,
   `["a","-x"]`, `["--zero","-h"]` pin it. Note that `docs/04-linkage-contract.md` §2 lists
   `dirname` among the `+` optstring examples — see NOTES.md.
3. Not a bug, and recorded because it is the reason the `#[cfg(windows)]` code was dropped:
   upstream's Windows branch treats `\` as a separator and understands drive/UNC prefixes,
   while GNU on Linux does not; the spec card defers Windows behaviour, so the two Windows
   tests are excluded rather than made to pass with a half-copied implementation.
