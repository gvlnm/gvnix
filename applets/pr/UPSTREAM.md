# `pr` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/pr` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/pr`, vendored 2026-12-07). Behaviour reference: GNU coreutils `pr` 9.4 (`docs/applets/pr.md` header), so the pinned upstream is a *reuse* source, not the behavioural one — upstream's `pr` is a re-implementation from BSD and diverges from GNU in diagnostics and page layout.

Upstream's whole implementation is two files: `src/uu/pr/src/pr.rs` (1702 lines: `mod options`, `uu_app()`, `uumain()`, `build_options()` and the page/merge engine) and its test file `tests/by-util/test_pr.rs` (84 tests).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `mod options` (option ids) | `src/uu/pr/src/pr.rs` | verbatim (names) | the ids are what `--help`, abbreviations and the manifest hang off; `src/args.rs` declares the same set |
| the `-COLUMN` operand | `src/uu/pr/src/pr.rs` (`as_column_operand`) | adapted (`src/args.rs::command`) | upstream carves whole-digit `-N` tokens out before clap sees them (`recreate_arguments`). Here the digits are declared as hidden shorts, one short each (`'1'..='9'`, `8cc4eab1`): over a Rust exclusive range as the first scaffold had it, `'9'` never reached the container and `-9` failed with `invalid option -- '9'` instead of accumulating into the column count. Declaring the shorts is also what makes the core's getopt walk reject `-12x` exactly like glibc. |
| `uu_app()` → `src/args.rs::command()` | `src/uu/pr/src/pr.rs` | **adapted** (structure and every spelling kept; marked changes) | `[adapted]` `Command::new(uucore::util_name())` → `Command::new("pr")`: no uucore (04 §1). `[adapted]` optional values are inline-only, as GNU's `::` optstring: `parse` never lets `-n`, `-e`, `-i`, `-s`, `-S` consume the next argument (upstream's clap types make `-n 2` legal; GNU refuses it — "Upstream bugs found" 1). `[adapted]` the help rows are GNU `pr --help`'s rows verbatim, since the reference for text is GNU, not upstream. The clap `command()` is a container, not the parser: `parse()` walks `ParseCtx::args` GNU-getopt style so every diagnostic is GNU 9.4's exact wording (`src/pr.c` line numbers cited in `args.rs`), which upstream's engine cannot produce. |
| `uumain()`, `parse_column_page_operands()`, `build_options()` | `src/uu/pr/src/pr.rs` | **not copied**, re-expressed in `src/args.rs::parse` | `uumain` → `io.open_operands`/stage input (authorization, `-`, 04 §7); the option scan is GNU's `getopt_long` walk with `OPTIONS_IN_ORDER` (GNU dies where GNU dies, and its `xstrtoul`-style messages — `‘0’: Numerical result out of range` — are glibc's, not upstream's `PrError` strings). The old-style `-s`/`-w` translation (src/pr.c `old_options` triad) has no upstream counterpart at all: fresh. |
| page engine (`pr`, `get_pages`, `write_page`, `write_columns`, `get_line_for_printing`, …) | `src/uu/pr/src/pr.rs` | **not copied**, fresh in `src/run.rs`, ported from GNU `src/pr.c` | upstream buffers whole files (`read_to_end`) and re-implements pagination from BSD; GNU's `write_page`/`write_columns` state machine is the reference and is what `docs/applets/pr.md` §7 describes. The fresh engine streams (`getc` per byte), keeps GNU's page geometry constants (`LINES_PER_HEADER`, `LINES_PER_FOOTER` …) and matches GNU byte for byte (`cargo xtask gnu-diff pr`: 272 cases, 0 different). Where upstream's engine and GNU agree the shape is the same; where they diverge GNU wins and is cited. |
| constants (`LINES_PER_PAGE`, `DEFAULT_COLUMN_WIDTH`, …) | `src/uu/pr/src/pr.rs` | adapted (values, names per GNU) | the values are GNU's (66/63, 72); named after the GNU `pr.c` macros they mirror |
| `test_pr.rs` (84 tests) | `tests/by-util/test_pr.rs` | **ported, all 84** | `applets/pr/tests/uutils.rs`, same names, bodies unchanged except the harness (`uutests` → in-process `gvnix_test`) and the two GNU-exact spellings marked below |

## Excluded upstream tests

| Test | Reason |
|---|---|
| — | none: all 84 upstream tests are in-scope behaviour and are ported (`cargo xtask uutils-tests pr`: 84 upstream, 84 ported, 0 excluded, 0 unaccounted) |

## Upstream bugs found

1. **Upstream's own tests pin a spelling GNU refuses.** `test_pr.rs`
   `test_with_numbering_option_with_number_width` runs `pr -n 2 file`, but GNU's `-n`
   takes its value glued only (`::` optional argument): GNU prints the file as a missing
   operand. Upstream accepts `-n 2` because its clap declares the value as a real
   optional argument. The port runs `-n2` with a `// gvnix:` comment (`38f61a0c`).
2. **Upstream's diagnostics are not GNU's.** `test_number_lines_empty_value_is_rejected`
   expects `extra characters or invalid number in the argument` for `--number-lines=`,
   which is upstream's wording. GNU 9.4 reports the empty glued value as
   `pr: '-n': Invalid argument: ‘’` plus the usage hint, quoting with glibc's `quote()`;
   the port asserts GNU's bytes, and `args.rs::quote` is the api's `quotearg` port
   (`api-0.71`, `8cc4eab1`), which also gets `-n€`'s `\202\254` byte escapes right.

No other upstream defect found: where upstream and GNU agree the port keeps upstream's
shape; where they diverge GNU is the reference and `src/pr.c` is cited.