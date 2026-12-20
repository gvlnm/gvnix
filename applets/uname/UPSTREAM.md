# `uname` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/uname` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag 0.12.0; `vendor/uutils-coreutils/src/uu/uname`), tests from
`vendor/uutils-coreutils/tests/by-util/test_uname.rs`.

`uname` is one system call and a fixed-format print. Upstream's whole `uname.rs` is ~250
lines, of which the argument program and the "which fields, in which order, joined how"
logic are reusable and are copied; the value source is not, because upstream reads it through
the `platform_info` crate and because its answers for `-p`, `-i` and `-o` are not the pinned
GNU's. Everything fresh in this applet is listed below with its reason.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `mod options` (the nine flag ids) | `src/uu/uname/src/uname.rs` | **verbatim** — same ids (`all`, `kernel-name`, …) so `command()`/`parse()` read as upstream's | `ALL_LABELED` is not copied: not an option of GNU 9.4 (see "Excluded upstream tests") |
| `uu_app()` → `args::command()` | same | **adapted** (08 §1.1 approach 3) | kept: every option name, short and long, the obsolescent hidden aliases `sysname`/`release`, `infer_long_args(true)`, the help text of each option. Changed: the options are declared in GNU 9.4 `uname.c`'s `long_options` order instead of upstream's order (04 §2 — the core's ambiguity wording lists them in that order; golden `uname-err-ambiguous-k`/`-h`), `-A/--all-labeled` is dropped, `-p`/`-i` are **not** `.hide(true)` (both are in scope per spec card §2 and GNU lists them in `--help`), and clap's automatic `-h`/`-V` are replaced by long-only `--help`/`--version` flags (GNU has no short forms: `invalid option -- 'h'`, golden `uname-err-no-short-help`), English text from GNU's usage instead of `uucore::translate!` |
| `uumain()` (build `Options` from the matches) → `args::parse()` | same | **adapted** | the same `get_flag` reads into the same nine booleans. Added: GNU's operand check (`decode_switches`: `if (argc != optind) error (0,0,"extra operand %s", quote (argv[optind]))`, exit 1), which upstream has no equivalent of, and the `--help`/`--version` reading (upstream leaves those to clap, which writes to the process's stdout — forbidden here, 04 §7) |
| `UNameOutput` (one `Option` per field) → `upstream/uname.rs::Output` | same | **adapted** | same shape: `None` means "not printed". Types: `OsString` → bytes, so a uname(2) field is never re-encoded (04 §7, no lossy conversion) |
| the activation expressions `opts.x \|\| opts.all \|\| none` → `UnameOptions::wants` / `UnameOptions::none` | `UNameOutput::new` | **verbatim** in structure | they are GNU's `toprint` mask, including the "no option means `-s`" rule (`if (toprint == 0) toprint = PRINT_KERNEL_NAME`) |
| `UNameOutput::new`'s `-p`/`-i` handling → `Output::new` | same | **adapted** | kept the rule that matters for GNU ("except omit -p and -i if unknown", GNU's `if (! (toprint == UINT_MAX && element == unknown))`): an `unknown` processor/hardware-platform is dropped only under `-a`. Replaced: upstream's `opts.processor.then(|| translate!("uname-unknown"))` — upstream "never determine[s] either one", the pinned GNU prints the machine (see "Upstream differences found" 1) |
| `UNameOutput::display()` → `Output::display()` | same | **adapted** (approach 2, types only) | join the printed fields with one blank, in the field order — the same order GNU's `print_element` produces; the newline GNU adds with `putchar ('\n')` is added once, in `text::render` |
| `UNameOutput::display_labeled()` | same | **not reused** | `-A/--all-labeled` is a uutils extension; GNU 9.4 rejects `-A` |
| `PlatformInfo::new()` / `sysname()` … (the `platform_info` crate) | same | **not reused**: the core's `ctx.uname()` (api-0.12) supplies the five `uname(2)` fields; the three derived ones are **fresh** in `src/platform/linux.rs` | `platform_info` is a dependency an applet may not take (04 §1, spec card §11 allows nothing beyond the API and its re-exports), and upstream's values for `-p`, `-i` and `-o` differ from the pinned GNU's. This applet now asks the core for the system call (spec card §6; it was this branch's contract request, and api-0.12 added `Sys::uname`/`RunCtx::uname`), and `src/platform/linux.rs` holds only what really is platform policy: `-p` = the machine, `-i` = the machine with the `i?86` → `i386` rewrite, `-o` = `GNU/Linux` for a glibc build. That is GNU 9.4 **as pinned in the reference container**: Ubuntu carries Debian's `80_fedora_sysinfo.patch`, whose Linux branch is `element = u.machine`; proven with `cargo xtask gnu-run uname -- -p` / `-i` / `-o` and recorded in the `uname-p`, `uname-i`, `uname-o` golden cases and the whole gnu-diff matrix |
| `print_verbatim` / `println_verbatim` / `UResult` / `USimpleError` / `format_usage!` / locales | `src/uu/uname/src/{uname.rs,main.rs}`, `locales/*.ftl` | not needed | the contract's own surfaces: `StageIo` + `TextFormatter` for output, `Status`/`UsageError` for exit codes, the core's generated help/usage (04 §2), and gvnix has no message catalogue — the same choice the `cat`, `echo` and `sleep` applets made |
| `Values`, `text::UnameText`, `schema.rs`, `plan.rs`, `actions.rs`, `row_values` | — | **fresh** | the structured layer (schema `coreutils.uname@1`, the field-activation mask, the actions table) has no upstream counterpart; `row_values` is the one place a row is built, called by `run()` and by the `text.rs` tests. `UnameText` is thin on purpose: it calls the reused `Output::display()`, so the row path and the text path have one renderer (04 §9.1) |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_uname_all_labeled` | `-A/--all-labeled` is a uutils extension, not an option of GNU coreutils 9.4 (our `gnu_ref`): the reference binary answers `uname: invalid option -- 'A'` + "Try …", exit 1 (`cargo xtask gnu-run uname -- -A`, recorded as the golden case `uname-err-all-labeled`). It is not in spec card §2, so `command()` must not declare it — with it declared the core could not produce GNU's message. The test therefore has nothing to run. |
| `test_uname_all_labeled_long_flag` | same, for the long form `--all-labeled`. |

All 12 remaining upstream tests of `tests/by-util/test_uname.rs` are ported to
`tests/uutils.rs` with their upstream names and pass
(`cargo xtask uutils-tests uname` → "14 upstream tests, 12 ported, 2 excluded, 0
unaccounted").

The ported `test_uname_processor` / `test_uname_hardware_platform` drive the applet through
`gvnix-dev`; the fake `GVNIX_TEST_UNAME` of spec card §7 pitfall 3 is read by the **core**
since api-0.12 (this branch's `CONTRACT_REQUEST.md` 1, accepted and implemented by Claude),
so the applet has no hook of its own and the golden cases pass the five-word form
(`"<sysname> <nodename> <release> <version…> <machine>"`).

## Adapted upstream tests

Ported tests whose expectation changed; each change carries a `// gvnix:` comment in the file.

| Test | Change | Why |
|---|---|---|
| `test_uname_processor` | `stdout_only("unknown")` → the bytes `-m` prints, and a check that the answer is not `unknown` | "Upstream differences found" 1. Asserting the rule (`-p` = `-m`) instead of one host's value keeps the test portable and still pins the difference from upstream |
| `test_uname_hardware_platform` | same, for `-i` / `--hardware-platform` | same |
| `test_uname_output_for_invisible_chars` | import only: `regex::Regex` from the API's re-export | 04 §1: the applet takes no `regex` dev-dependency of its own |

## Upstream differences found

Differences between the vendored upstream and the pinned GNU coreutils 9.4, each proven by
running GNU in the reference container. Nothing here is a bug in *our* copy: we follow GNU.

1. **`-p` and `-i` print the machine, not `unknown`.** Upstream's comment says "This option
   is unsupported on modern Linux systems … we never determine either one", so it prints the
   translated word `unknown` when they are named and omits them under `-a`. The pinned GNU
   (Ubuntu's `coreutils 9.4-3ubuntu6.3`, which carries Debian's
   `80_fedora_sysinfo.patch`) sets both elements to `uname().machine`, so
   `uname -a` prints **eight** fields there and `uname -p`/`-i` print `x86_64`:

   ```
   $ cargo xtask gnu-run uname -- -a
   Linux 40f08a73d9b1 6.8.0-147-generic #147-Ubuntu SMP … x86_64 x86_64 x86_64 GNU/Linux
   $ cargo xtask gnu-run uname -- -p     →  x86_64
   ```

   Unpatched upstream GNU 9.4 would print `unknown` there — the reference binary is what G4
   and G5 compare against, so `platform::gnu_processor` / `gnu_hardware_platform` implement
   the patched rule. Spec card §4 documents the fields as "`unknown` on most Linux"; on this
   reference platform they are not, and NOTES.md records that.
2. **Upstream has no operand check.** `uu_app()` declares no positional argument, so an
   operand is a clap error for upstream; GNU's `decode_switches` prints
   `uname: extra operand ‘x’` + the "Try …" line and exits 1 (`gnu-run uname -- x`, golden
   `uname-err-operand`). We produce GNU's text in `parse()`.
3. **`-A/--all-labeled`** exists upstream (and in newer GNU) but not in GNU 9.4; see the
   excluded tests.
4. **The i686 branch of the patch.** The patch rewrites an `i686` machine to `athlon` for
   `-p` when `/proc/cpuinfo` says AuthenticAMD. We do not read `/proc/cpuinfo` (the applet
   opens no files: its action has no resources), and the pilot is x86_64, so the case cannot
   arise here. Recorded in NOTES.md as a known difference on 32-bit x86 hosts only.
