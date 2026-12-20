# `false` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/false` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag
`0.12.0`; `vendor/uutils-coreutils/src/uu/false`). Behaviour reference: GNU coreutils 9.4

Upstream's whole program is nine lines: skip the binary name; if exactly one argument remains
and it is spelled `--help` or `--version`, print that text; return 1 either way. That decision
is copied (approach 2: its printing moved behind `StageIo`) into `src/upstream/uumain.rs`;
everything else here is either that decision's plumbing or GNU's help bytes, which upstream does
not reproduce (see "Upstream differences" below). `src/upstream/uumain.rs` is `true`'s copy of
the same function with the header line changed — the two upstream `uumain`s differ only in their
`return 1` and in which text they print, and so do ours.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uumain`'s argument decision → `upstream::uumain::request` | `src/uu/false/src/false.rs` | adapted (08 §1.1 approach 2) | the same `let (Some(flag), None) = (args.nth(1), args.next())` and the same two exact string comparisons, on `ParseCtx::args` (04 §8, api-0.3 — upstream skips the binary name itself, which `ParseCtx` has already done); returns the request instead of printing it, because a gvnix stage writes through `StageIo` and the core owns its stdout |
| `uumain`'s `return 1` (both branches) → `run::FAILURE` | `src/uu/false/src/false.rs` | adapted (one constant) | upstream's status is a literal in two places; ours is `pub const FAILURE: Status = Status::code(1)`, so the number this applet exists for appears once and `run::tests::the_status_is_always_one` can assert it |
| `uumain`'s write-failure path (`show_error!`, `strip_errno`) | `src/uu/false/src/false.rs` | not copied | a gvnix stage does not own its stdout: the core notices the failed write and prints `false: write error: No space left on device`, exit 1 — GNU's shape, measured (see `tests/uutils.rs::test_full` and NOTES.md). For `false` the status cannot distinguish the two, which is why dropping the branch is safe here in a way it is not for `true` |
| `uu_app()` → `args::command()` | `src/uu/false/src/false.rs` | fresh (one all-data positional, no options) | 04 §8: a `VERBATIM_ARGS` applet "reads its arguments from `ctx.args` … and declares no options in `command()` beyond what `--help` needs". Upstream declares `--help`/`--version` with `ArgAction::Help`/`ArgAction::Version`, which clap would act on itself — and clap's help action **exits 0**, where GNU exits 1. Also `false --help x` must print nothing (spec card §7) and `false --bogus` must be accepted silently, neither of which clap gives you. Same shape as `echo`'s and `true`'s `command()` |
| `uu_app().print_help()` → `args::help_text` / `HELP` | `src/uu/false/src/false.rs` (`uu_app`'s `help_template`/`about`) + `src/uu/false/locales/en-US.ftl` | fresh (GNU's bytes, pinned) | upstream prints clap's own rendering of `uu_app()` (localized `false-about`, clap-generated usage line, no `[ignored command line arguments]` / `or:  false OPTION` pair); GNU 9.4 prints the `[ignored command line arguments]` usage, the option rows, and the shell-note. GNU wins; `cargo xtask gnu-run false -- --help` and our output are byte-identical (675 bytes, recorded as the golden case `false-help`) |
| `crate_version!` → `args::version_text` | `src/uu/false/src/false.rs` | fresh (`false (gvnix <AppletMeta.version>)` + gvnix's copyright/license lines) | gvnix's own banner, as in every applet (`true`, `echo`, `dirname`); see NOTES.md "Deliberate deviations". Upstream prints it with `writeln!` and avoids `uu_app()` "for smaller binary size" — the same reason our `version_text()` is a `format!` and not a clap render |
| `args::parse` | `uumain` (the call site) | adapted | stores `request(&ctx.args)` in `FalseArgs`; nothing else is recorded, because GNU ignores every other word |
| `args::text` | `uumain`'s two printing branches | fresh (3 lines) | selects the one text `request` asked for |
| `run::run` | `uumain` | adapted | writes that text with `io.out().bytes()` and returns `FAILURE` whatever the write did (see NOTES.md on `Flow::Stop`); a plain run writes nothing at all and also returns `FAILURE` |
| `schema::schema` | none | fresh (`Schema::text()` + `with_present(["line"])`) | spec card §4/§4.1 |
| `actions::MANIFEST`, `actions::actions` | none | fresh | spec card §5: one action, `Read`, no resources |
| `plan::describe` | none | fresh | spec card §4.2 `opaque`, §4.3 no pushdown |
| `src/platform/*` | none | scaffold stubs kept | spec card §6: no platform notes |

## Excluded upstream tests

None: all 7 tests in `tests/by-util/test_false.rs` are ported to `tests/uutils.rs` under their
upstream names and all 7 pass
(`cargo xtask uutils-tests false` → 7 upstream, 7 ported, 0 excluded). There are no
`tests/fixtures/false/` fixtures upstream (spec card §1.1).

Upstream's six non-`test_full` tests needed no change at all — they already assert `.fails()`,
which is the part that distinguishes this applet from `true` — so unlike `true`'s port this one
is six verbatim tests and one regex.

## Adapted upstream tests

Two ported tests were edited; each change is marked `// gvnix:` in `tests/uutils.rs`:

| Test | Change | Why |
|---|---|---|
| `test_version` | regex `^false .*\d+\.\d+\.\d+\n$` → `^false \(gvnix \d+\.\d+\.\d+\)\n`, i.e. our banner instead of uutils' | the behaviour under test (`--version` as the sole argument prints one version line on stdout and the run fails) is unchanged, `.fails()` kept; `true` and `echo` adapt their version test the same way |
| `test_full` | expected stderr `false: No space left on device` → GNU's `false: write error: No space left on device` | the card's behaviour reference is GNU 9.4, and the host's `/bin/false` **is** 9.4: `/bin/false --help > /dev/full` prints exactly that and exits 1. uutils' own wording comes from `show_error!("{}", strip_errno(&e))`. Upstream is not wrong for GNU here — GNU 9.4 prints the same text as our core (`close_stdout`'s "write error" since coreutils 9.x) — so the expectation follows the reference, not uutils |

## Upstream differences and bugs found

No bug in upstream's logic: `uumain` makes exactly GNU's decision. Two differences are
deliberate on our side, both because the gvnix core — not the applet — owns the process's
stdout:

| Upstream | Ours | Evidence |
|---|---|---|
| `--version` prints `false <uutils version>` | `false (gvnix <AppletMeta.version>)` + gvnix's license lines | NOTES.md "Deliberate deviations"; every gvnix applet does this |
| `--help` is `uu_app().print_help()` — clap's rendering of its two options | GNU 9.4's help bytes, pinned in `args::HELP` | `cargo xtask gnu-run false -- --help` is byte-identical to `gvnix false --help` (675 bytes); upstream's text is not |
| `uumain` calls `show_error!` when the write fails | the applet ignores the write result; the core reports `false: write error: …` | `./target/debug/gvnix-dev false --help > /dev/full` → exit 1, that message; same as GNU 9.4. The status is 1 on both paths in both implementations, so nothing is lost |
