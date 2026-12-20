# `printenv` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/printenv` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/printenv`). Behaviour reference: GNU coreutils 9.4

Upstream's whole `printenv` is one file of 74 lines: a clap table of one flag and one operand,
and one function that decides which entries to print and whether the run fails. What is worth keeping
is that decision, and it is kept — as `crate::upstream::printenv::collect`. Everything around it
is where gvnix and upstream part company: upstream prints from inside the decision and reads
`std::env`, while a gvnix stage decides what to emit and reads the *stage's* environment, and the
core checks argv (04 §2, §7). GNU's `printenv.c` is cited beside the upstream lines wherever the
two differ in a way that matters, because 9.4 — not upstream — is what the goldens record.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uumain` — `variables`, the `=` test, the lookup loop, `error_found` | `src/printenv.rs` (`uumain`) | adapted → `upstream/printenv.rs::collect` | The decision is upstream's, line for line, and its consequences are what `Report` carries. Only the *effects* are pulled out: it returns the entries instead of writing them, and reports `failed` instead of returning `Err(1.into())`, because an applet decides and the core writes (04 §4). |
| `uumain` — `print_all_env_vars(separator)` | `src/printenv.rs`, `uucore::display` | fresh → `collect`'s `all` iterator + `run::entries` | Upstream hands the printing to a uucore helper that walks `std::env::vars_os`. Here the caller supplies the stage environment as an iterator in the core's order (04 §7), and `collect` only says "everything" for it (`printenv.c:87-97` is the same branch). |
| `uumain` — `stdout.write_all_os(&var)` + `write!(stdout, "{separator}")` | `src/printenv.rs` | fresh → `text.rs::entry` | The bytes of one entry are decided in one place that both the row path and the text path go through (04 §9.1), so `-0` cannot be applied to one and not the other. |
| `uumain` — `env::var_os(env_var)` | `src/printenv.rs` | adapted → `platform/{linux,windows,unsupported}.rs::env_entry` | A name comparison over `environ` is a platform matter (byte-wise on Unix, case-insensitive on Windows), and 04 §6 keeps platform code in `src/platform/`. It never touches the process environment: it is given the stage's map. |
| `uu_app()` — the clap `Command` | `src/printenv.rs` | adapted → `args.rs::command` | Same table (`-0/--null` as `SetTrue`, `variables` as `Append` with `num_args(1..)`), in GNU's `long_options` order (`printenv.c:183-187`) because that order is what an ambiguity message lists. |
| `OPT_NULL`, `ARG_VARIABLES` | `src/printenv.rs` | verbatim → `args.rs` (`NULL`, `HELP`, `VERSION`, `VARIABLES`) | Ids only; upstream has two, GNU's option table has three because it handles `--help`/`--version` in `long_options`. |
| `infer_long_args(true)` | `src/printenv.rs` | fresh by the core | glibc's longest-abbreviation rule (`--n` → `--null`, `--he` → `--help`), which the core's option check implements for every applet. Pinned by `printenv-abbrev-null` / `printenv-abbrev-help`. |
| `handle_clap_result_with_exit_code(…, 2)` | `src/printenv.rs` | adapted → the core's usage error, `USAGE_EXIT` in `plan.rs` | Upstream formats clap's own message; gvnix answers with glibc's (`invalid option -- 'Z'`, `unrecognized option '--bogus'`, `option '--=x' is ambiguous; possibilities: …`), which is what 9.4 prints. Only the exit code 2 is upstream's number, and it is kept. |
| `LineEnding::from_zero_flag(matches.get_flag(OPT_NULL))` | `uucore::line_ending` | adapted → `PrintenvArgs::separator()` | Two values, NUL or LF; the uucore enum (with its `-t` third case for other tools) is not needed, and the flag lives in the validated args. |
| `Display::Help` / `Display::Version`, `help_text()`, `version_text()` | `src/printenv.rs` (`--help`, `--version` via clap) | fresh | The bytes are gvnix's (`printenv (gvnix 0.1.0)`, our own usage line), so they are ours to write. Where they win — inside the option loop, before any operand (`printenv.c:214-219`) — is GNU's, and `args.rs` reproduces that. |
| `translate!("printenv-about")` etc. (localization) | `src/printenv.rs`, `uucore::clap_localization` | fresh | No localization framework here; the strings are inline in `args.rs`. |
| `#[uucore::main(no_signals)]` | `src/printenv.rs` | fresh | Cancellation is the core's (04 §4): `run` checks `ctx.cancelled()` and returns `Status::cancelled()`. |
| `META`, `schema.rs`, `plan.rs`, `actions.rs`, `lib.rs` | — | fresh | The gvnix contract (04 §1-§6); no upstream counterpart. |

## Excluded upstream tests

| Test | Reason |
|---|---|
| — | None. All nine of `tests/by-util/test_printenv.rs@dc1efd89` are ported to `tests/uutils.rs` under their upstream names (`cargo xtask uutils-tests printenv`: 9 upstream, 9 ported, 0 excluded, 0 unaccounted). |

Two ported tests needed no change but are worth naming here: `test_get_all` and
`test_non_utf8_env_vars` assert with `stdout_contains` on a whole-environment listing, which is
the one thing whose *order* upstream and GNU share and gvnix does not (spec card §7 pitfall 5).
The order is pinned instead by the golden cases `printenv-all`, `printenv-all-null` and
`printenv-whole-environment`, which start both sides from `env -i`.

`test_invalid_option_exit_code` is ported with its stderr assertions changed and its exit code
kept: upstream asks for clap's `unexpected argument`, we answer with glibc's `invalid option --
'/'` because that is what the pinned GNU prints (`cargo xtask gnu-diff printenv`, the row
`["-/"]`). The wording is the deviation NOTES.md records, not a difference from upstream's
behaviour.

## Upstream bugs found

None.
