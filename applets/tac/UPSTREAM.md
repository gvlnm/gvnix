# `tac` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/tac` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag
`0.12.0`; `vendor/uutils-coreutils/src/uu/tac`, 518 lines in one source file plus
`error.rs`). Behaviour reference: GNU coreutils 9.4 `tac` (`docs/applets/tac.md` header),
whose `src/tac.c` is quoted below where it decides a case.

Upstream's `tac` has three engines behind one option set: `buffer_tac` (the literal
separator, the whole input in memory), `buffer_tac_regex` (the same walk, cutting at regex
matches), and the plumbing in `tac()`/`buffer_stdin()` that puts the input in memory in the
first place — for standard input it copies it to an unlinked temp file so it can be
`mmap`ed, which is where upstream's `TMPDIR` handling and its
[SIGBUS-on-truncation](https://github.com/uutils/coreutils/issues/9748) history come from.
The pinned GNU has the same three shapes (`tac_seekable`, `tac_non_seekable`, and
`copy_stdin` into a temp file) but one difference that matters here: it *seeks a regular
input and reads it backwards in blocks*, so it never holds more than a block plus the last
record. The literal engine's arithmetic is what this applet reuses; the temp-file plumbing is
not needed at all, because a stage is handed an [`Input`] and not a `FILE *`.

[`Input`]: ../../crates/gvnix-applet-api/src/input.rs

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `mod options` (`BEFORE`, `REGEX`, `SEPARATOR`, `FILE`) | `src/uu/tac/src/tac.rs` | verbatim (plus `HELP`, `VERSION`) | the ids and long names are what `--help`, glibc's abbreviation handling and our manifest hang off; upstream relies on clap's automatic `--help`/`--version`, which is why they have no id there |
| `separator` default (`"\n"`) and the empty-`-s` rule | `src/uu/tac/src/tac.rs` (`uumain`'s `raw_separator.is_empty()`), GNU `tac.c:130-135` | as `TacArgs::separator()`, upstream's rule | The rule is upstream's and the reference's and is kept as both give it: no `-s` means newline, `-s ''` means the NUL byte. It is `[adapted]` only in that the value is read back out of the replay's `Option<OsString>` (`None` = `-s` was not given) instead of clap's `get_one().map_or()`, so `-s ''` and "no `-s`" stay distinguishable. Measured in the reference image and pinned by the golden `tac-separator-empty`, `tac-separator-empty-before` and `edge`'s `tac-empty-separator-on-lines`, and by the `-s ""` rows of the G5 matrix |
| `buffer_tac()` → `upstream::tac::Reverser` | same file | **adapted** | The reverse walk is upstream's, line for line in its arithmetic: search for the right-most separator before `limit`, cut the record at it, move `limit` to the end of the separator just found (`following_line_start` here is `following`), stop at an empty leading piece. `[adapted]` it yields `Record { content, terminated }` instead of writing bytes, because a stage hands records to an output port and the separator is structure, not data, in the row model (04 §9.1); `run.rs` decides per record whether the separator travels with it. `[adapted]` upstream keeps the input beside the offsets (`data: &[u8]`, `tail_line_start`, `following`, `limit`) and prints as it walks, so the whole input is held for the whole scan; here the walk keeps `separator`, `before` and the two offsets and takes the region it searches as the argument of `next`. That is what lets `run.rs` hand back the part of a read-ahead the walk is past as its records turn into rows (`handed_over`; NOTES.md "Memory"), and it answers the same records either way — `releasing_the_handed_over_tail_changes_no_record` compares the two. `[added]` the `limit` field is spelled out (upstream gets it from `memmem::rfind_iter`, which never returns overlapping matches): it is what a caller that walks a *window* of a file rather than all of it needs to stop a search at the window's left edge, and it is also what makes `-s aa` over `aaaa` non-overlapping (`test_multi_char_separator_overlap`, `tac-separator-overlap`). `[added]` an empty *unterminated* leading piece prints nothing, which is what both `tac.c` and upstream do and which `-b` on an empty input depends on (`test_before_empty_file`). `[adapted]` the search is `gvnix_applet_api::prelude::memchr::memmem` (the API re-exports the crate; the applet declares no dependency of its own). |
| `buffer_tac_regex()`, `translate_regex_flavor()`, the `-r` half of `tac()` | same file | **not used** | `-r` is step 2's. It is declared in `command()` so `--help` lists it (08 §2) and glibc's own option messages stay the reference's, and `parse` answers it with `UsageError::unsupported("-r")`. NOTES.md, "`-r` is step 2" |
| `tac()`, `uumain()`, `buffer_stdin()`, `StdinData` | same file | **not copied**, re-expressed in `src/run.rs` | everything they do is I/O the stage owns: `File::open`/`stdin` → `io.open_operands` (authorization, the stage input, `-`), `show!`/`set_exit_code` → `io.soft_error` and `io.status` (04 §7), the buffered read → `Input::chunks`. `[adapted]` the *shape* is kept: operands in argv order, `-` and no-operands both mean the stage input, a bad operand is reported and skipped with status 1, and each operand is reversed on its own. `[added]` after a `-` operand the bytes it read are given back with `ChunkIter::unread` (api-0.19), because the reference seeks a seekable stdin and reads it again for the next `-`, while a pipe gives nothing back — both measured (`-`, `-` rows of the G5 matrix, golden `tac-two-dash-operands`). upstream needs none of this: its temp-file copy of stdin can be `mmap`ed twice. |
| option loop (`tac()`'s `ArgMatches` reads) → `args::scan()` | not in upstream (`tac.c:145-167`'s `getopt_long`) | **fresh**, transcribed from the reference | `[fresh]` clap's matches cannot carry GNU's order or its wording: `tac -x` is `invalid option -- 'x'` + the `Try 'tac --help'` line and exit 1, `tac -s` is `option requires an argument -- 's'`, `tac --s` names the *resolved* long option, `--help`/`--version` end the loop before a refused `-r` or a missing operand is noticed, `-b` may be given twice (`b+s:`), and a `-s` value may be `-` or contain spaces. The replay walks `c.args` the way glibc walks one token at a time and answers with the reference's text; measured against the pinned GNU in the G5 matrix and `tests/golden/errors.yaml` |
| `uu_app()` → `args::command()` | same file | **adapted** (structure and every in-scope argument kept; changes marked) | `[adapted]` `Command::new(uucore::util_name())` → `Command::new("tac")`, and `format_usage!` → a literal `override_usage`/`help_template` pair, because the macros need uucore (04 §1) and the text follows GNU's help. `[adapted]` operands and `-s` values are `OsString` with `ArgAction::Append`/`value_parser!(OsString)` and `allow_hyphen_values` (paths and separators are bytes, 04 §8; `tac -s - file` takes `-` as the separator). `[adapted]` the flags are `ArgAction::Count`, not `SetTrue`: glibc takes a flag as often as it is given, and clap's `SetTrue` answers `-b -b` with "cannot be used multiple times" (measured: `tac -bb` is exit 0 and exactly `tac -b`; golden `tac-repeated-before`). `[added]` `.infer_long_args(true)` (04 §8; the golden `tac-abbreviated-options`, `--separator=; --bef`). `[added]` `--help`/`--version` are declared long-only with the ids `help`/`version` and clap's own are disabled, because GNU's tac has no `-h`/`-V` (08 §2; the pattern `basename` and `fold` use). Those two are `ArgAction::SetTrue`, not `Count` like the flags: the core's getopt walk ends option processing only at a `--help`/`--version` declared that way, so `tac --help --definitely-invalid` prints the help and exits 0, as glibc's loop does (golden `tac-err-help-ends-options`). `[added]` `-r` is declared and refused (above) |
| `src/uu/tac/src/error.rs` (`TacError`) | same file | **not used** | its three messages are uucore's `UError` text, not the reference's. The two messages GNU prints for an unreadable operand are transcribed in `run.rs` (`failed to open … for reading`, `…: read error: …`), with gnulib's quoting rules (`quoteaf` quotes always in the first, as-needed in the second) reproduced through `quote_name`; pinned by `tac-err-names-quoted`, `tac-missing-file`, and `edge`'s directory case |
| `tests/by-util/test_tac.rs` (33 tests) | `tests/by-util/` | **24 ported, 9 excluded** | `applets/tac/tests/uutils.rs`, same names, bodies unchanged except the imports. The five fixtures (`prime_per_line.txt/.expected`, `delimited_primes.txt`, `delimited_primes.expected`, `delimited_primes_before.expected`) are copied from `vendor/uutils-coreutils/tests/fixtures/tac/` into `applets/tac/tests/fixtures/tac/`; each `.expected` was checked against the pinned reference first (`cargo xtask gnu-run tac -- prime_per_line.txt`, and the same with `-s :` and `-b -s :`): all three match GNU 9.4 byte for byte, so they are used as they came. The nine excluded tests are below |

## Deviations from upstream that the reference forced

| Ported test | Upstream expects | GNU 9.4 and we produce |
|---|---|---|
| `test_failed_write_is_reported` | `tac: failed to write to stdout: No space left on device` (uutils' own wording, and its `TacError`) | `tac: write error: No space left on device` — gnulib's `fwrite_error` wording, which is what the pinned `tac.c` prints through `error (0, errno, …)`; the test is ported with the reference's text, as `fold`'s and `cut`'s equivalents are |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_regex` | `-r` is step 2's; step 1 refuses it (`UsageError::unsupported("-r")`, NOTES.md). Its card row is the golden `tac-regex`, recorded from the reference and red until step 2 |
| `test_regex_before` | as `test_regex` (`-b -r`) |
| `test_regex_or_operator` | as `test_regex` (BRE `\|`) |
| `test_regex_bare_anchors` | as `test_regex` (`^`, `$`, `^$` as separators) |
| `test_unescaped_middle_anchor` | as `test_regex` (`1^2`, `a$b` mid-pattern) |
| `test_escaped_middle_anchor` | as `test_regex` (`c\^b`, `c\$b`) |
| `test_regular_start_anchor` | as `test_regex` (`^abc`, `^b`) |
| `test_regular_end_anchor` | as `test_regex` (`abc$`, `b$`) |
| `test_non_utf8_regex_separator` | as `test_regex`, and it is the non-UTF-8 half of it; the *literal* non-UTF-8 separator half **is** ported (`test_non_utf8_separator`) |

When step 2 lands, all nine move into `tests/uutils.rs` unchanged: nothing in them depends
on a fixture, and none of them asserts a uutils-specific message.

## Upstream bugs found

None. The one place upstream and the reference disagree is the write-error wording, listed
above; the ported test takes the reference's answer, not upstream's.
