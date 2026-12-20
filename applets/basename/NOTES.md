# `basename` notes

## Known differences from GNU

None for in-scope behaviour. Every case in the text suite (31), the errors suite (15), the
GNU differential matrix (105 argument vectors), the pipeline suite (10), and all 31 ported
uutils tests match the pinned GNU coreutils 9.4 in the reference container — including the
argument-splitting rules of its `+a s: z` optstring, the glibc order in which its options
are checked, and the glibc wording of every usage error.

## Deliberate deviations (approved by Claude)

- `basename --help` and `basename --version` print gvnix's text (`args::help_text()` renders
  `help_command()`: a clap option list with GNU's option rows, usage line and examples, so
  `-s, --suffix=<SUFFIX>` reads as GNU's does; `version_text()` is a `basename (gvnix …)`
  banner like the other M2 applets), not GNU's bytes. G11 requires the in-scope options to
  be listed, not GNU's wording, so those two are kept out of the G5 matrix; their
  *recognition and their position* are GNU's exactly — any unambiguous long-option
  abbreviation (`--he`, `--ver`) is accepted, and one ends option processing right there, so
  `basename --help --definitely-invalid` prints the help and exits 0 as GNU does (api-0.4,
  04 §2) while `basename --definitely-invalid --help` is an error in both. `-h` and `-V` are
  rejected, as in GNU 9.4.
- `basename` is not a `VERBATIM_ARGS` applet, so the gvnix options (04 §8) are recognised
  anywhere in its arguments: `basename a/b --emit jsonl`. A consequence, shared with every
  non-verbatim applet: a NAME operand that happens to spell a reserved option belongs to the
  core, not to us. `basename -s --emit jsonl a.h` has the suffix `--emit` in GNU; here the
  core claims `--emit` (today: `basename: --emit is not supported by this gvnix build yet`,
  until M3). The G6 cases are written the gvnix way.
- Inside a gvnix pipeline a downstream stage that stops reading is not an error: `basename`
  stops and succeeds (02 §8). Standalone, a stdout whose reader went away gives 141, as
  SIGPIPE does for GNU `basename`.
- Windows: the applet compiles for the Windows targets (G1) and its separator handling comes
  from upstream (`std::path::is_separator` covers `\`), but no Windows behaviour is claimed
  or tested — spec card §6 allows deferring it; the pilot runs on Linux.

## Open questions for review — both closed by `api-0.4`

Both questions in this section were real gaps in the core; Claude's review of this branch
asked for them, and `api-0.4` (04 §2, [CHANGELOG](../../docs/CHANGELOG.md)) implements both.
This applet merged the tag and deleted the workaround code; nothing is open now.

- **A `+`-aware option table in the core?** GNU's optstring for `basename` is `+a s: z`:
  option parsing stops at the first operand. *Now in the core:* a `trailing_var_arg` command
  whose last positional takes no hyphen values is checked as `+` does
  (`OptTable::is_require_order`, `OptTable::check`) — options up to the first operand, that
  operand and everything after it untouched — so `basename -s`, `--suffix`, `--su`, `-as`
  and `-zs` get glibc's own words (`option requires an argument -- 's'`, `option '--suffix'
  requires an argument`) with no applet code. Removed here: `args::missing_suffix_value`
  (40 lines) and the `num_args(0..=1)` + `default_missing_value("")` pair on SUFFIX in
  `command()`; `allow_hyphen_values(true)` stays, because glibc really does take `-a` as the
  value in `basename -s -a x/y`. `trailing_var_arg(true)` stays on the command and on NAME:
  that is how the core sees the `+`. `dirname`, `uniq`, `tr` and `cut`-style applets get the
  same messages for free.
- **`gvnix-test`'s `usage_error()` helper** built its "Try …" line as
  `Try '<bin_path> <util> --help'` (uutils' multi-call convention) while a gvnix applet names
  itself, exactly as GNU does. *Now in the core:* `api-0.4` switched the helper to
  `Try '<util> --help'`, so `test_no_args_output` and `test_too_many_args_output` are ported
  back to upstream's `.usage_error(..)` call — the only remaining difference in those two is
  GNU's locale quotation marks around the extra operand (UPSTREAM.md).
- The same tag also made `--help`/`--version` end option processing in the core, which is why
  the "one order differs" deviation is gone from the list above: `check` returns how many
  arguments matter, and clap only sees those (04 §2).

## G7.3, a source applet and "1 GiB streamed"

As accepted for `echo` (the other M2 source applet): a source stage's input is its argument
vector, whose size is bounded by `ARG_MAX` (128 KiB per argument, ~2 MiB total on Linux), so
1 GiB cannot be streamed *through* `basename`. `basename-early-close` and
`basename-bounded-mem` use the largest practical vector (500 names) and assert the
observable contract: right bytes, no hang, exit 0, RSS growth under 64 MiB. The real
streaming guarantee of this applet is that it emits one line per name and returns on
`Flow::Stop`, which the early-close case exercises and `run::tests::many_names` covers.

## Timing (spec card §10 waives G10 and asks for one timing)

`cargo xtask bench basename` (release build with fat LTO, inside the GNU reference
container, hyperfine with 3 warmups + 10 runs, peak RSS via `/usr/bin/time -f %M`): all
three cases pass the default thresholds, so G10 reports PASS even though the spec card
waives it. For a command this small the numbers are process startup, not work:

| case | wall | GNU | ratio (max x1.5) | RSS (limit 2× + 8 MiB) |
|---|---|---|---|---|
| `basename-single` (`/usr/bin/sort`) | 0.60 ms | 0.51 ms | **x1.16** | 2816 KiB vs 1792 KiB |
| `basename-suffix` (`include/stdio.h .h`) | 0.56 ms | 0.50 ms | **x1.12** | 2816 KiB vs 1792 KiB |
| `basename-many` (`-a -s .py` + 20 names) | 0.59 ms | 0.56 ms | **x1.06** | 2560 KiB vs 1792 KiB |

The runs before merging `api-0.4` gave x1.13/x1.16/x0.94, then x1.14/x1.12/x1.09 and
x1.13/x1.14/x1.06 on this machine — the same spread. With sub-millisecond commands the noise
is a few percent and the largest case is not the slowest, which is the point: the algorithm
is a byte scan per name with a reused buffer, and `api-0.4` only took away one scan of the
argument vector (`missing_suffix_value`); the option check itself moved into the core, where
every applet pays for it once. In a gvnix pipeline no process is forked per stage, so
`basename` as a stage costs one scan plus one write.
