# `basename` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/basename` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/basename`)

Everything upstream has is here: the algorithm (`src/upstream/basename.rs`) and the option
definitions (`src/args.rs`, from `uu_app()`). Only the I/O and the error plumbing changed.
Since `api-0.4` the core models GNU's `+` optstring (04 §2), so the applet has no fresh
option-parsing logic at all — the one function that used to supply a glibc message the core
could not produce (`missing_suffix_value`) is gone.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `basename(fullname, suffix)` | `src/uu/basename/src/basename.rs` | **verbatim** | pure (no I/O); the trailing-separator trim, the `foo/./` → `.` special case, `PathBuf::components().next_back()`, "a suffix equal to the whole name stays", and the byte-oriented suffix strip are all kept exactly as written |
| …its `uucore::os_str_as_bytes(x)?` calls | same | adapted (2 lines) | 04 §1 forbids a `uucore` dependency; `OsStr::as_encoded_bytes()` gives the same bytes on unix and has no error case, so the `UResult`/`.into()` wrappers fall away and the return type is `Vec<u8>` |
| `options::{MULTIPLE,NAME,SUFFIX,ZERO}` ids | same | verbatim | same ids in `args::options`, so `command()`/`parse()` read as upstream's |
| `uu_app()` → `args::command()` | same | **adapted** | same flags, same `short`/`long`/`value_name`, same `overrides_with` self-repetition, same `infer_long_args(true)` and `trailing_var_arg`. Changed: GNU `basename.c` `long_options` order (`multiple, suffix, zero, help, version`) so the core's ambiguity wording matches; GNU's English help text instead of `uucore::translate!`; `--help`/`--version` declared long-only because clap's automatic `-h`/`-V` would accept options GNU rejects ("Upstream bugs found" 1). Kept from upstream and required by 04 §2: `allow_hyphen_values(true)` on `-s` (glibc takes the next argv as a value, so `basename -s -a x/y` has the suffix `-a`) and `trailing_var_arg(true)` on the command *and* on the last positional, no `allow_hyphen_values` there — that is how the core reads GNU's `+a s: z` optstring (`OptTable::is_require_order`, api-0.4): options are checked up to the first operand, everything after it is an operand, and every glibc message, `option requires an argument -- 's'` included, comes from the core |
| `uumain()` option mapping → `args::parse()` | same | **adapted** | the same `multiple_paths = -s or -a`, the same suffix-from-second-operand rule for the single-name form, the same two operand errors — as `UsageError`s whose text is GNU's, in GNU's order (`missing operand` before `extra operand`), with `quote_name(.., Locale)` for GNU's `quote()` |
| `help_command()`, `help_text()`, `version_text()` | same (`uu_app` help rows) | **fresh** (rendering only) | `--help` must show `-s, --suffix=<SUFFIX>`, the way GNU's help row reads it, but `command()` must not require `=` there (`basename --suffix .h` is legal in GNU), and clap then renders the value as it parses it. A rendering twin is what `echo` does for the same reason. The version banner names gvnix, as `echo`'s does. Never used for parsing |
| `uumain()` output loop → `run.rs` | same | **adapted** | `stdout().write_all(&basename(..)?)` + `write!("{line_ending}")` → `io.out().line_with(&buf, term)`, `uucore::line_ending::LineEnding::from_zero_flag` → the terminator byte, one reused buffer, `Flow::Stop` → `Ok(Status::OK)`, and `ctx.cancelled()` per name |
| `main.rs` | same | not needed | the multicall binary is the core's dispatcher |

## Excluded upstream tests

**None.** All 31 tests in `tests/by-util/test_basename.rs` are ported to `tests/uutils.rs`
with their upstream names: `cargo xtask uutils-tests basename` → “31 upstream tests, 31
ported, 0 excluded, 0 unaccounted”, all passing.

### Adapted upstream tests (ported, under the upstream name, with the difference marked `// gvnix:` in place)

| Test | What changed and why |
|---|---|
| `test_help` | tests `--help` and its glibc abbreviations, and asserts `-h /x/y` is rejected. GNU 9.4 has no short help option for `basename` (`basename -h x` → `invalid option -- 'h'`, proven with `cargo xtask gnu-run`); upstream accepts `-h` only because clap adds it. See “Upstream bugs found” 1 |
| `test_version` | same for `-V`: GNU rejects it (`invalid option -- 'V'`), so the ported test checks `--version` and pins the rejection |
| `test_no_args_output` | **verbatim** (api-0.4): `gvnix-test`'s `usage_error()` now expects gvnix's own "Try 'basename --help'" line, which is what the core prints, so the upstream call works unchanged |
| `test_too_many_args_output`, `test_simple_format` | `extra operand ‘c’` with the locale's quotation marks, which is what GNU 9.4 prints in the reference container (`LC_ALL=C.UTF-8`) and what `quote_name(.., QuoteStyle::Locale)` produces; upstream's expected text uses ASCII `'c'`. The call is upstream's `usage_error(..)` apart from those two characters. Same for `test_invalid_utf8_args`, which builds its arguments with `OsStringExt::from_vec` because `uucore::os_str_from_bytes` is not available (no `uucore` dependency) |

## Upstream bugs found

1. **`-h` and `-V` are accepted where GNU rejects them.** `uu_app()` sets
   `Command::version(..)`, so clap contributes `-h/--help` and `-V/--version`. GNU
   coreutils 9.4 `basename.c` uses the optstring `+a s: z` with long-only
   `--help`/`--version`, so `basename -h x` and `basename -V` are
   `invalid option -- 'h'` / `invalid option -- 'V'` there (exit 1). Verified with
   `cargo xtask gnu-run basename -- -h x` and `-- -V`. Our `command()` declares the two
   long options explicitly and disables clap's automatic flags, so we match GNU.
2. **`basename --suffix` (option missing its value) reports clap's wording, not glibc's** —
   upstream has the same gap (it shows `error: a value is required for '--suffix <SUFFIX>'
   but none was supplied`), and no upstream test covers it. GNU prints
   `option requires an argument -- 's'` / `option '--suffix' requires an argument`. We
   match GNU without any code of our own for it: since api-0.4 the core's option check is
   `+`-aware and prints those words before clap runs (04 §2). The `errors` golden cases
   `basename-err-usage-suffix-value{,-long,-abbrev,-cluster}` and the ported tests above
   pin it.
3. Not an upstream bug, but the same difference upstream has with GNU and no test covers:
   `basename a -s .h b.h` — with a `+` optstring glibc never looks at `-s`, so GNU reports
   `extra operand ‘.h’`. Upstream's `trailing_var_arg` gives the same operand list, and we
   reproduce GNU's error; the `basename-option-after-operand` golden case and the
   `a -s .h b.h` row of the G5 matrix pin it.
