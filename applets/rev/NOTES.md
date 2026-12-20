# `rev` notes

Behaviour reference: util-linux **2.39.3** (`docs/applets/rev.md`: `Compatible with
util-linux 2.39`; the reference image reports `rev from util-linux 2.39.3`). Everything
below was measured with `cargo xtask gnu-run rev -- …` / `cargo xtask gvnix-run rev -- …`
in the reference container, or read in `util-linux-2.39.3/text-utils/rev.c`.

## Known differences from GNU

### 1. GNU never finishes input it cannot decode, or an operand it cannot read

`rev.c` reads with `fgetwc` in the current locale (the container runs `LC_ALL=C.UTF-8`):

```c
while (!feof(fp)) { len = read_line(sep, buf, bufsiz, fp); if (len == 0) continue; … }
```

`read_line` stops at `WEOF`, which `fgetwc` returns for an invalid multibyte sequence
without consuming the byte — and `feof` never becomes true, so the loop spins forever. The
same happens for any read error (`ferror` set, `len == 0`): an operand that `fopen` opened
but cannot be read, e.g. a **directory**.

Measured, with `timeout 3` added so the probe ends:

| Input / operand | util-linux 2.39.3 |
|---|---|
| `printf 'ok\nbad\200rest\n' \| rev` | prints `ko\n` and then `dab` (4096 bytes reached the flush, nothing after), **exit 124** (timeout) |
| `rev` on a file whose only line is `\377\376` | prints nothing, exit 124 |
| `rev <dir>` | prints nothing, exit 124 |
| `printf 'a\303b\n' \| LC_ALL=C rev` | exit 124 — the C locale is ASCII, so byte 0303 is invalid there too |

What we do instead is a deliberate deviation, approved in review (see "Deliberate
deviations" 5); this section only records what the reference does, so the difference is not
lost. Where the difference is observable: `rev: d: Is a directory` and exit 1 for a
directory operand, versus a run that has to be killed. Note the shape of that message: it
is the *read*-time `soft_error` form (`<applet>: <path>: <strerror>`), not `cannot_open`.
The core's `open_read` succeeds on a directory — like `fopen` — and the first read of the
chunk loop is what fails with `EISDIR`; we report it and move to the next operand.
util-linux' own message on that path is `warn("%s: %ju", filename, line)`, which it can
only reach by hanging, so it could not be recorded.

Pinned by two hand-written `skip_gnu` cases (`rev-invalid-utf8`,
`rev-operand-is-a-directory` in `tests/golden/edge.yaml`) and by unit tests. The G5 matrix
leaves `invalid-utf8` out of `inputs`, because two runs that stop at different points
produce different byte counts and the row would say nothing (the reason is in
`tests/gnu-diff.yaml` too).

### 2. `--help` and `--version` print gvnix's text, not util-linux's

Same flags, same streams, same exit codes (0), different bytes — our help is rendered from
the argument definitions (08 §2). Two deliberate extras: ours lists `-0, --zero`, which
util-linux implements but does not document, and it lists `[FILE]...` where util-linux's
usage line says `[file ...]` (we print that line verbatim). G11 checks that every in-scope
option appears.

### 3. A file name that is not valid UTF-8 is reported approximately

`cannot open <name>: <strerror>` prints the operand raw in util-linux. Our message text is
a `String` (`ErrRecord::message`), so such a name is rendered lossily; the structured
error's `path` field keeps the bytes. Ordinary names — including spaces and quotes, which
util-linux prints unquoted and we do too (`rev-err-name-needs-no-quoting`) — are exact.

### 4. Nothing else

Everything else is byte-identical: 270/270 G5 matrix rows (15 argument vectors × nine
corpus items, each on stdin and as an operand), the 22 recorded text cases — 44
executions, because `cargo xtask gate` runs every one of them again with
`GVNIX_TEST_FORCE_ROWS=1` — the 9 recorded error cases, and 8/8 upstream tests.

## Deliberate deviations (approved by Claude)

1. **`-0`/`--zero` is in scope although `rev --help` does not list it.** Spec card §2 makes
   it conditional on the pinned build. util-linux 2.39.3 implements it: `rev.c` has
   `{ "zero", no_argument, NULL, '0' }` in `longopts` and `"Vh0"` in the optstring — it is
   simply missing from the help text. Measured: `printf 'ab\0cd\0' | rev -0` → `ba\0dc\0`;
   `rev --zero` the same; `rev -0` on `ab\ncd` → `dc\nba` (with NUL as the separator a
   newline is an ordinary character). Recorded in `rev-zero-*`, and the option appears in
   our `--help`.
2. **Long-option abbreviations are accepted** (`rev --zer`, `rev --z`): `getopt_long`
   matches a unique prefix, and upstream's `.infer_long_args(true)` is kept for that reason.
   `rev --0` is `unrecognized option '--0'` on both sides.
3. **A flag may be repeated** (`rev -00`, `rev -0 -0`): getopt tolerates it, so
   `command()` adds `.args_override_self(true)` (as the `cat` applet does).
4. **`-` is an operand, not the stage input** — util-linux `fopen`s every operand. This is
   now the core's own rule for tools like this one: `StageIo::open_files` and
   `Action::files` (api-0.13, from this applet's `CONTRACT_REQUEST` 1; see "Contract
   requests" below). Pinned by `rev-err-dash-operand` (recorded from GNU) and matrix row
   `["-", "-0"]`.
5. **We finish input util-linux would hang on** (review, follow-up 1: "the hang: approved").
   Invalid multibyte bytes and an operand that was opened but cannot be read end the run
   normally: each byte that is not part of a complete valid UTF-8 sequence is reversed as a
   unit of its own, a directory operand is reported. G9 forbids hanging, and a tool that
   never returns cannot be a pipeline stage. The alternative — copying the spin — is one
   `loop {}` in `run.rs`; it is not what we want.

## Contract requests: both answered

`CONTRACT_REQUEST.md` is deleted; it is resolved.

1. **An operand mode in which `-` is a file.** Accepted and implemented by Claude as
   **api-0.13**: `StageIo::open_files(ctx, files)` (`open_operands` except that `-` is a
   file name, opened and authorized like any other; no operands still reads the stage
   input), `Operand::is_stdin()` reporting the real thing, and `Action::files(&[OsString])`
   (`Action::paths` without skipping `-`). `run.rs` now has one chunk loop for every
   operand, and `actions.rs` is `Action::new("rev.read").files(&a.operands)`.
2. **"clap loses a bare `-`" was the wrong cause** — my finding 4 below. It is not a core
   gap: the FILE positional is `ArgAction::Set` upstream, and with
   `.args_override_self(true)` a *second occurrence* of a positional replaces the first, so
   any operand split by an option was dropped, `-` or not (`rev a -0 b` → `["b"]`). Fixed
   by `.action(ArgAction::Append)`; `operands_of()` and its reasoning are deleted. The
   `docs/CHANGELOG.md` api-0.13 entry records the same conclusion.

## Findings

1. **We are 6× faster than the reference.** G10 `rev-1` (the spec card's `rev
   {corpus:random-1mib}x100`, expressed as the same file as 100 operands): wall **118.9 ms**
   vs GNU **753.8 ms** → **×0.16** (limit ×1.5); peak RSS **3584 KiB** vs GNU 1536 KiB
   (limit 11264 KiB). The margin is not cleverness: `rev.c` calls `fgetwc`/`fputwc` per
   character and re-widens every line, while we run `memchr` over chunks and reverse bytes in
   place. util-linux allocates a `wchar_t` buffer of `BUFSIZ` and doubles it per long line;
   our buffer holds one line and is reused across operands.
2. **Character-wise reversal needs no decoder.** Reversing the bytes and then repairing each
   character gives exactly code-point order for valid UTF-8, in two in-place passes and no
   allocation. Cross-checked against `chars().rev()` over eleven inputs (several scripts,
   combining marks, an emoji, NULs) in
   `upstream::rev::tests::agrees_with_char_reversal_on_valid_utf8`.
3. **The repair must check the sequence, not just the bytes** (review, follow-up 1). My
   first version repaired a run of continuation bytes against *any* following byte ≥ 0xC0,
   which glues an invalid lead (or an over-long run) to bytes that are not its own:
   `printf '\xc3\xa9\x80x\n' | rev` gave `78 c3 a9 80 0a` while the documented rule (é one
   unit, the stray 0x80 another) gives `78 80 c3 a9 0a`. Now a group is repaired only when it
   is exactly one valid sequence — `C2..DF` + 1, `E0..EF` + 2, `F0..F4` + 3 continuation
   bytes, taken nearest the lead — and everything else stays a byte-sized unit. Because the
   reference hangs on all of these inputs, they are pinned by unit tests and `skip_gnu`
   cases only; `rev-invalid-utf8` in edge.yaml is unaffected (its 0x80 sits between ASCII).
4. **An option between operands used to drop the earlier operands.** I first wrote
   `operands_of()` to re-derive the operand list from `ctx.args`, believing clap dropped a
   bare `-` before an option token. That was the symptom: the positional is
   `ArgAction::Set`, and with `args_override_self(true)` (needed so `rev -00` is accepted,
   as getopt does) the second run of the positional *replaced* the first — `rev a -0 b`
   yielded `["b"]`. The G5 matrix row `["-", "-0"]` found it (9 rows differing); the real
   cause is in `clap_builder`'s `ArgAction::Set` documentation and the fix is
   `ArgAction::Append` (finding recorded in `UPSTREAM.md` as an upstream bug too, since
   upstream's `Set` positional refuses or drops those operands). **Lesson for the next
   util-linux applet:** with `num_args(1..)` on a positional, check
   `args_override_self` and the action together, and put an option between two operands in
   the matrix.
5. **Two read loops meant two bug sets.** The private loop I had written for the `-`
   operand returned `Ok(())` on `Flow::Stop`, so `run` went on to open and report the next
   operand after the reader was gone (`rev - nope | head -1`), and it never checked
   `ctx.cancelled()`. `open_files` (api-0.13) removes the second loop, and with it both
   bugs: one chunk loop, cancellation checked per operand and per chunk, `Flow::Stop`
   returning out of the run.
6. **`-0` and the row model do meet, via `text_formatter(args, schema)`.** `rev -0` installs
   a formatter whose rows end with NUL (`src/text.rs`), so the separator survives when our
   rows are rendered as text (`rev -0 | cat`, `GVNIX_TEST_FORCE_ROWS=1`). Byte-exact in every
   measured shape — with or without a final NUL, through a pipe and through a file:
   `rev-rows-path-zero`, `rev-rows-path-zero-no-final-nul`, `rev-middle-stage-zero`.
   Without `-0` we return `None` and keep the core's default rendering. Worth noting for
   `cat -z`: `cat`'s pipeline.yaml says a "`-z`-aware TextFormatter" is deferred to M3, but
   the hook exists today and needs about these fifteen lines — no core change.
7. **The read-error message in `rev.c` is unreachable in practice** (it hangs), so it could
   not be recorded from GNU; see "Known differences" 1.

## Timing and memory

From `cargo xtask gate rev` (reference container, hyperfine; `x100` = the same 1 MiB corpus
file as 100 operands, 100 MiB of text):

| Case | gvnix wall | GNU wall | ratio | gvnix RSS | GNU RSS | limit |
|---|---|---|---|---|---|---|
| `rev-1` | 118.9 ms | 753.8 ms | ×0.16 | 3584 KiB | 1536 KiB | ×1.5 / 11264 KiB |

Stream memory (`G7 rev-bounded-mem`, `cat {corpus:1g-lines} | rev | cat`, 1 GiB): exit 0
with peak RSS growth under the 64 MiB bound. `edge-stdin-long-line-64mib` /
`edge-operand-long-line-64mib` pass inside the edge-suite limits.

## Answers recorded in review (follow-up 1) and what followed from them

1. **`-` as an operand** → api-0.13: `open_files`, `Action::files`, `Operand::is_stdin`.
   The applet-side loop is deleted; every operand goes through one loop.
2. **The hang** → we finish. Moved to "Deliberate deviations" 5; the measurements stay in
   "Known differences" 1.
3. **G6 `SKIP (core not ready)`** → fine for M2; the eight structured case ids stay written
   as they are, for whoever records them when `--emit`/`--sql`/`--route` land.
4. **`lineno` across operands** → follow the core: continuous numbering across operands, as
   `cat -n` does; no per-operand restart. That is already what `Output::line_with` gives, so
   nothing to change — recorded here so M3 does not have to ask again.

## Still open

Nothing in the interface. Two notes for whoever extends this:

- `tests/golden/structured.yaml` carries the eight §8 case ids with their arguments and no
  expectations; they cannot be recorded before M3 (`--emit` answers "not supported … yet").
- Whether a rows-*consuming* stage should see `-0` line boundaries as anything other than
  rows is a question for M3's structured `rev`; today every consumer of our rows gets rows,
  and the text renderers get NUL separators.
