# `sha256sum` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/sha256sum` + `src/uu/checksum_common` +
`uucore/src/lib/features/checksum` @
`dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/`; upstream
split `hashsum` into per-algorithm utilities, so `sha256sum` itself is a 20-line `lib.rs` that
instantiates `checksum_common` with the `Sha256` algorithm — the code that matters lives in the
shared module and in uucore).

Two reference sources are in play, and the rule "reuse uutils first" only covers one of them.
uutils is a Rust rewrite of GNU; where uutils and GNU 9.4's `src/digest.c` agree, uutils is
copied. Where they disagree, GNU wins — the spec card's §2 line numbers are `digest.c`'s, and
G4/G5 compare against the GNU 9.4 binary — so those parts are ports of `digest.c` (`line.rs`,
`run.rs`, `text.rs`, `args.rs`'s option loop) with each deviation from uutils marked. Every
"uutils differs here" claim below is either a source quote or a measurement against the
reference image.

**api-0.110 (2026-12-01):** every file this table names (`src/upstream/cli.rs`,
`src/upstream/verbose.rs`, `src/args.rs`'s option loop, `src/line.rs`, `src/run.rs`,
`src/text.rs`) moved, with its unit tests, to the core's `gvnix_applet_api::checksum`
(`crates/gvnix-applet-api/src/checksum/{cli,report,args,line,run,text}.rs`), where the whole
checksum family (`md5sum` … `sha512sum`, `b2sum`, `cksum`) shares it. The approach and reasons
below are unchanged and now describe those files; this applet keeps its `Program` (GNU's help
text), schema, actions and plan, and the whole-run tests that prove the move changed nothing.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `src/upstream/cli.rs`: `options`, `check_and_opts`, `binary`, `text`, `tag`, `zero`, `files` | `uu/checksum_common/src/cli.rs:10-201`, `lib.rs:99-140`; `sha256sum` itself is one macro call (`uu/sha256sum/src/sha256sum.rs:6` → `declare_standalone!`, `lib.rs:39-55`) | adapted | This is upstream's `uu_app()`, which the playbook says to start from: same option ids, same short/long names, same `ArgAction`s. Adapted because (a) the six `cksum`-only args (`ALGORITHM`, `LENGTH`, `RAW`, `BASE64`, `UNTAGGED`, `DEBUG`) have no `sha256sum` entry in GNU's `long_options` (`digest.c:373-406`), (b) `FILE` gets no `default_value("-")` — `StageIo::open_operands` handles the no-operand case and the row's `file` field must read `-`, (c) upstream's `overrides_with_all`/`overrides_with` are dropped because GNU's option loop, not clap, decides which of `--status`/`-w`/`--quiet` and of `-b`/`-t`/`--tag` is in effect (`digest.c:1420-1441`), replayed in `args::parse`, (d) `-b`/`-t` are visible, since G11 wants every in-scope option in `--help` (upstream hides them), and (e) the help strings are GNU's, so `--help` matches the reference |
| `src/upstream/verbose.rs`: `CheckReport`, `Verdict`, `over_*`, `can_display` | `uucore/src/lib/features/checksum/validate.rs:30-70` (`ChecksumVerbose`), `211-236` (`FileChecksumResult`) | adapted (verbatim but for one line) | Upstream's four reporting levels are GNU's `status_only`/`warn`/`quiet` tri-state plus `Normal`, and its `over_*` rules are exactly GNU's option loop (`--status` clears both, `-w` clears both, `--quiet` clears `--status`). The one change: upstream's `can_display` returns true for `CantOpen` unconditionally (`validate.rs:215-221`), while GNU prints the `FAILED open or read` line only `if (!status_only)` (`digest.c:1229`) — measured, see "Upstream bugs found" |
| `src/args.rs`: `command`, `parse`, the nine checks after the loop | `uu/checksum_common/src/lib.rs:151-189` (the equivalent checks) | fresh around the adapted CLI | The result is the same shape as upstream's `Behavior`/`ChecksumOptions`, but the checks GNU runs after the loop are ordered and worded differently: `--tag` with `--check`, `--tag` with `--text`, `--strict`/`--quiet`/`--ignore-missing` without `--check`, and `-w` alone, each with its own message and `usage (EXIT_FAILURE)` (`digest.c:1520-1591`). Upstream refuses the same combinations — `TextAfterTag`, `TagCheck`, `BinaryTextConflict` and `CheckOnlyFlag` (`checksum_common/src/lib.rs:151-189`) — but in its own order and its own words, so the checks are replayed here in GNU's order and GNU's wording; recorded from the reference as `tests/golden/errors.yaml: sha256sum-err-tag-check`, `…-err-tag-text`, `…-err-binary-check`, the five "meaningful only when verifying checksums" cases, and `…-err-status-before-strict`, which is where the two orders give different answers |
| `src/line.rs`: `split_3`, `bsd_split_3`, `filename_unescape`, `valid_digits`, `hex_equal`, the escape rules | — | fresh port of GNU | Upstream's parser is a different shape and does not implement three of GNU's rules, each read from the vendored source: (i) `LineInfo::parse_single_space` (`uucore/.../checksum/validate.rs:374-391`) accepts any non-empty run of hex digits of any length, and `validate_checksum_format` (398-420) admits base64 as well, where GNU's `valid_digits` requires exactly `digest_hex_bytes` hex digits for a non-`cksum` build (`digest.c:659-667`); (ii) there is no minimum line length, where GNU refuses a line shorter than `MIN_DIGEST_LINE_LENGTH` (160-163, applied at 847); (iii) `unescape_filename` (`mod.rs:629-650`) keeps an unknown escape (`\x` → `\x`) and drops a trailing lone backslash, while GNU's `filename_unescape` rejects the line in both cases (`digest.c:595-600`, `613-616`) and stops at a NUL (619-621). Upstream's one-format-per-file rule is a `LineFormat` cache passed through the parse (`validate.rs:475`), not GNU's `bsd_reversed` (`digest.c:885-901`, global at 201). GNU's rules are what the golden cases record, so `split_3` (763-912), `bsd_split_3` (679-717) and the helpers were ported line by line with the line numbers in comments |
| `src/run.rs`: digest mode, check mode, the tallies and the summaries | `uu/checksum_common/src/lib.rs:143-205`, `uucore/.../checksum/{compute,validate}.rs` | adapted structure, fresh bodies | The loop shapes follow upstream (per-operand digest; per-line check with `matched`/`malformed`/`missing` tallies), because both mirror `digest.c`. The bodies are GNU's: `output_file`'s three forms and its marker byte (`digest.c:1029-1091`, the marker at 1085-1086), `print_filename`'s escaping (914-941) behind the leading-backslash rule (1044-1048), the check-mode order of the two `FAILED` forms (1225-1272), and the four end-of-list messages with their `ngettext` plurals (1291-1328). Upstream reports the summaries through `show!`/`show_error!` and prints the `--status`/`CantOpen` line as in bug 1 above |
| `src/text.rs`: both output forms | `uucore/.../checksum/compute.rs:write_legacy_checksum`/`write_tagged_checksum` (135-330) | fresh | The three forms GNU reaches from one function (`digest.c:1029-1091`) are a `match` on the row here, because the same bytes have to be produced after `--sql` has filtered the rows (04 §2.2), which upstream's compute path never does; escaping follows `print_filename` (914-941) rather than upstream's `escape_filename` (`mod.rs:652-668`), which normalizes backslashes on Windows and so would not round-trip a name through `-c` |
| digest computation (`sha2` crate, streaming) | `uucore` uses the `sha2` crate too | same dependency | The card's §11 allows exactly one dependency and the workspace already pins `sha2`; upstream's `Sha256` impl of its `Digest` trait is 15 lines of the same calls, so there is nothing to copy that the crate does not already give |
| `src/plan.rs`, `src/schema.rs`, `src/actions.rs`, `src/lib.rs` | — | fresh | The linkage contract has no upstream counterpart |

## Excluded upstream tests

| Test | Reason |
|---|---|
| (none) | All 7 upstream tests in `vendor/uutils-coreutils/tests/by-util/test_sha256sum.rs` are ported into `tests/uutils.rs` under their upstream names; `cargo xtask uutils-tests sha256sum` reports `7 upstream tests, 7 ported, 0 excluded, 0 unaccounted` |

The ported file also carries the tests from upstream's shared `tests/by-util/test_hashsum.rs`
that apply to `sha256sum` (`test_single_file`, `test_stdin`, `test_check`, `test_zero`,
`test_missing_file`, `test_stdin_with_dash_directory`), which upstream does not count as
`test_sha256sum.rs` tests and `cargo xtask uutils-tests` therefore does not see; they are
marked with their source in comments. 13 tests run in total.

## Upstream bugs found

1. **`--status` prints the `FAILED open or read` line for an unopenable file.**
   `uucore/src/lib/features/checksum/validate.rs:215-221` —
   `ChecksumVerbose::can_display` returns `true` for `CantOpen` before consulting the level,
   so `ChecksumVerbose::Status` still prints it. GNU guards that print with
   `if (!status_only)` (`src/digest.c:1229`), and `sha256sum -c --status l` over a list naming
   a missing file prints nothing and exits 1 (measured:
   `printf '%s  nosuch.txt\n' <digest> > l; sha256sum -c --status l; echo $?` → no stdout,
   `1`). `src/upstream/verbose.rs` keeps upstream's `can_display` with that arm corrected, and
   `tests/golden/errors.yaml: sha256sum-c-err-missing-entry-status` pins it. The errno line on
   stderr stays, because GNU's `error (0, errno, …)` in `digest_file` is not guarded by
   `status_only` (`digest.c:994-996`).

2. **The nine checks after the option loop run in a different order.**
   `uu/checksum_common/src/lib.rs:151-189` tests the five check-only flags first
   (`ignore-missing`, `warn`, `quiet`, `strict`, `status`, applied in that order at 159-163),
   then `--tag` with `--text` (174-176), then inside the `--check` branch `--tag` (184-186)
   and `-b`/`-t` (187-189). GNU's order (`src/digest.c:1520-1591`) is `--tag` with `--text` (1520-1533),
   `--tag` with `--check` (1543-1548), `-b`/`-t` with `--check` (1551-1556), and then
   `--ignore-missing` (1558), `--status` (1566), `-w` (1573), `--quiet` (1580), `--strict`
   (1587). With one conflict present the two agree; with two, they name different options.
   `sha256sum --status --strict a.txt` is the case: GNU says
   `the --status option is meaningful only when verifying checksums` (measured with
   `cargo xtask gnu-run sha256sum -- --status --strict a.txt`), upstream's loop would report
   `--strict` first. The applet follows GNU, and the case is recorded from the reference as
   `tests/golden/errors.yaml: sha256sum-err-status-before-strict`. Upstream's messages are
   also its own (`uucore/.../checksum/mod.rs:440-465`), not GNU's strings; the applet prints
   GNU's, which is what every `sha256sum-err-*` golden case compares.
