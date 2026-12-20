# `echo` notes

## Known differences from GNU

None for in-scope behaviour. Every case in the text suite (24), the GNU differential matrix
(50 argument vectors), the errors suite, and all 65 ported uutils tests match the pinned GNU
coreutils 9.4, including `POSIXLY_CORRECT=1`.

## Resolved: the leading `--` (contract request → api-0.3)

While this branch was based on `api-0.2`, `echo -- a` printed `a`: the core handed the
arguments only to clap, and clap 4.6 removes a *leading* `--`
(`clap_builder-4.6.7/src/parser/parser.rs`, the `arg_os.is_escape()` branch), so the token
never reached the applet. `CONTRACT_REQUEST.md` asked for the applet's own argv; the core
added it as `ParseCtx::args` in **api-0.3** (04 §8: a `VERBATIM_ARGS` applet reads its
arguments from there and declares no options in `command()` beyond what `--help` needs).

Merging `api-0.3` and calling `filter_flags`/`filter_flags_posix` on `ctx.args` fixed it:
`args::tests::a_leading_double_dash_is_data` is enabled again, `echo-double-dash` passes,
the three matrix rows are identical to GNU, and the four ported uutils tests
(`test_double_hyphens*`, `test_flag_like_arguments_which_are_no_flags`,
`test_backslash_n_last_char_in_last_argument`) pass. `CONTRACT_REQUEST.md` is deleted, as
review asked. `command()` still declares the all-data positional, but only so the core's clap
pass accepts every argument vector; `parse()` never reads its values.

The review also accepted the `POSIXLY_CORRECT` design (GNU's second reading of the same
arguments is prepared in `parse()`, chosen in `run()` via `ctx.env()`, because `ParseCtx`
carries no environment) — that contract gap stays closed and nothing is validated in `run()`.

## Deliberate deviations (approved by Claude)

- `echo --help` and `echo --version` print gvnix's text (a clap-rendered option list with
  GNU's option rows and escape table, and an `echo (gvnix <version>)` banner), not GNU's
  bytes. G11 requires the in-scope options to be listed, not GNU's wording; these two are
  therefore kept out of the G5 diff matrix. Their *recognition* rule is GNU's exactly.
- Inside a gvnix pipeline a downstream stage that stops reading is not an error: echo stops
  and succeeds (02 §8). Standalone, a stdout whose reader went away gives 141, as SIGPIPE
  does for GNU echo.
- `--` is data in every position, as GNU does, so `echo --sql x` prints `--sql x`; the gvnix
  options are reachable only after the `--gvnix` marker (04 §8).

## Review answers (recorded here as asked)

- **G7.3 "1 GiB streamed"** — a source applet is exempt from the streaming clause;
  `echo-early-close` and `echo-bounded-mem` stay as they are (largest practical argument
  vector, 4001 lines, with the RSS and timing assertions).
- **`echo-err-usage`** — accepted as written: GNU `echo` has no usage error, so the case
  pins "an unknown option is data, exit 0". There is no "Try 'echo --help'" path for this
  applet.
- **live pipeline cases without `-e`** — accepted: the reference container's `sh` runs its
  builtin `echo`, which supports `-n` but not `-e`, so `-e` there would compare us with a
  different program.
- **`Cargo.lock` not committed** — correct: the hub refuses an `applet/*` push touching files
  outside `applets/echo/`; `xtask sync-applets` regenerates it at merge time.
- **G10** — waived by spec card §10; `benches/bench.yaml` is intentionally empty, which the
  gate tool reports as "no benchmarks" (FAIL) rather than as a waiver. One timing is recorded
  below, as §10 asks.

## Timing (spec card §10 waives G10 and asks for one timing; both are here)

`cargo xtask bench echo` (release build, inside the GNU reference container, hyperfine with
3 warmups + 10 runs, `/usr/bin/time -f %M` for RSS): both cases pass the default
thresholds, so G10 reports PASS even though the spec card waives it — for a command this
small the numbers are process startup, not work:

| case | wall | GNU | ratio (max x1.5) | RSS (limit 2× + 8 MiB) |
|---|---|---|---|---|
| `echo-words` (`echo hello world`) | 0.55 ms | 0.48 ms | **x1.13** | 2816 KiB vs 1536 KiB |
| `echo-escapes` (`echo -e '\a\b\e…'`) | 0.55 ms | 0.53 ms | **x1.03** | 3072 KiB vs 1536 KiB |

(A second run of the same file measured x1.14 and x1.11: with sub-millisecond commands the
noise is a few percent, and the margin to the threshold is large.)

A debug-build host measurement (500 `fork`+`exec` pairs) shows the same thing with more
startup noise: `gvnix-dev echo hello` 1.09 ms vs `/bin/echo hello` 0.57 ms; adding 2 KB of
`\n` escapes costs us ≈0.12 ms per run against GNU's ≈0.02 ms. Peak RSS stays ≈3 MiB. In a
gvnix pipeline no process is forked per stage: `echo` runs in-process, so its cost is one
scan plus one write.
