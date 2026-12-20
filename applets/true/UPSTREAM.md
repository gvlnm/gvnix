# `true` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/true` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/true`). Behaviour reference: GNU coreutils 9.4

Upstream's whole program is eight lines: skip the binary name, and if exactly one argument
remains and it is spelled `--help` or `--version`, print that text; otherwise return 0. That
decision is copied (approach 2: its printing moved behind `StageIo`) into
`src/upstream/uumain.rs`; everything else here is either that decision's plumbing or GNU's
help bytes, which upstream does not reproduce (see "Upstream differences" below).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uumain`'s argument decision → `upstream::uumain::request` | `src/uu/true/src/true.rs` | adapted (08 §1.1 approach 2) | the same `let (Some(flag), None) = (args.nth(1), args.next())` and the same two exact string comparisons, on `ParseCtx::args` (04 §8, api-0.3 — upstream skips the binary name itself, which `ParseCtx` has already done); returns the request instead of printing it, because a gvnix stage writes through `StageIo` and the core owns its stdout |
| `uumain`'s write-failure path (`show_error!`, `return 1`) | `src/uu/true/src/true.rs` | not copied | a gvnix stage does not own its stdout: the core notices the failed write and prints `true: write error: No space left on device`, exit 1 — GNU's shape, measured (see `tests/uutils.rs::test_full` and NOTES.md) |
| `uu_app()` → `args::command()` | `src/uu/true/src/true.rs` | fresh (one all-data positional, no options) | 04 §8: a `VERBATIM_ARGS` applet "reads its arguments from `ctx.args` … and declares no options in `command()` beyond what `--help` needs". Upstream declares `--help`/`--version` with `ArgAction::Help`/`ArgAction::Version`, which clap would act on itself: `true --help x` must print nothing (spec card §7.2) and `true --bogus` must be accepted silently (§7.1), neither of which clap gives you (`--bogus` is an unknown option to it). Same shape as `echo`'s `command()`, which is why the core's clap pass accepts every argument vector instead of reporting "unknown argument" |
| `uu_app().print_help()` → `args::help_text` / `HELP` | `src/uu/true/src/true.rs` (`uu_app`'s `help_template`/`about`) + `src/uu/true/locales/en-US.ftl` | fresh (GNU's bytes, pinned) | upstream prints clap's own rendering of `uu_app()` (localized `true-about`, clap-generated usage line, no `[ignored command line arguments]` / `or:  true OPTION` pair); GNU 9.4 prints the `[ignored command line arguments]` usage, the option rows, and the shell-note. GNU wins (spec card §7.2); `cargo xtask gnu-run true -- --help` and our output are byte-identical (670 bytes, recorded as the golden case `true-help`) |
| `crate_version!` → `args::version_text` | `src/uu/true/src/true.rs` | fresh (`true (gvnix <AppletMeta.version>)` + gvnix's copyright/license lines) | gvnix's own banner, as in every applet (`echo`, `dirname`); see NOTES.md "Deliberate deviations" |
| `args::parse` | `uumain` (the call site) | adapted | stores `request(&ctx.args)` in `TrueArgs`; nothing else is recorded, because GNU ignores every other word |
| `args::text` | `uumain`'s two printing branches | fresh (3 lines) | selects the one text `request` asked for |
| `run::run` | `uumain` | adapted | writes that text with `io.out().bytes()` and honours `Flow::Stop`; a plain run writes nothing at all |
| `schema::schema` | none | fresh (`Schema::text()` + `with_present(["line"])`) | spec card §4/§4.1 |
| `actions::MANIFEST`, `actions::actions` | none | fresh | spec card §5: one action, `Read`, no resources |
| `plan::describe` | none | fresh | spec card §4.2 `opaque`, §4.3 no pushdown |
| `src/platform/*` | none | scaffold stubs kept | spec card §6: no platform notes |

## Excluded upstream tests

None: all 7 tests in `tests/by-util/test_true.rs` are ported to `tests/uutils.rs` under their
upstream names and all 7 pass
(`cargo xtask uutils-tests true` → 7 upstream, 7 ported, 0 excluded). There are no
`tests/fixtures/true/` fixtures upstream (spec card §1.1).

## Adapted upstream tests

Two ported tests were edited; each change is marked `// gvnix:` in `tests/uutils.rs`:

| Test | Change | Why |
|---|---|---|
| `test_version` | regex `^true .*\d+\.\d+\.\d+\n$` → `^true \(gvnix \d+\.\d+\.\d+\)\n`, i.e. our banner instead of uutils' | the behaviour under test (`--version` as the sole argument prints one version line on stdout, exit 0) is unchanged; `echo` adapts its version test the same way |
| `test_full` | expected stderr `true: No space left on device` → GNU's `true: write error: No space left on device` | the card's behaviour reference is GNU 9.4, and the host's `/bin/true` **is** 9.4: `/bin/true --help > /dev/full` prints exactly that and exits 1. uutils' own wording comes from `show_error!("{}", strip_errno(&e))`. Upstream is not wrong for GNU here — GNU 9.4 prints the same text as our core (`close_stdout`'s "write error" since coreutils 9.x) — so the expectation follows the reference, not uutils |

## Upstream differences and bugs found

No bug in upstream's logic: `uumain` makes exactly GNU's decision. Two differences are
deliberate on our side, both because the gvnix core — not the applet — owns the process's
stdout:

| Upstream | Ours | Evidence |
|---|---|---|
| `--version` prints `true <uutils version>` | `true (gvnix <AppletMeta.version>)` + gvnix's license lines | NOTES.md "Deliberate deviations"; every gvnix applet does this |
| `--help` is `uu_app().print_help()` — clap's rendering of its two options | GNU 9.4's help bytes, pinned in `args::HELP` | `cargo xtask gnu-run true -- --help` is byte-identical to `gvnix true --help` (670 bytes); upstream's text is not |
| `uumain` prints and returns `1` when the write fails | the applet ignores the write result; the core reports `true: write error: …` and exits 1 | `./target/debug/gvnix-dev true --help > /dev/full` → exit 1, that message; same as GNU 9.4 |
