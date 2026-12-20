# `tac` notes

## Known differences from GNU

The port follows `tac.c`: a seekable operand is walked from its end in blocks
(`tac_seekable`); standard input and any other non-seekable input is copied to a
temporary file (`copy_to_temp`) and walked the same way. The one deliberate deviation
(the memory fallback when the spool temporary file cannot be created) is listed below;
the rest are measured against the pinned reference (GNU coreutils 9.4, in the reference
image, 2026-12-05) and not matched:

- Self-overlapping separators across a block boundary: `x` + 8193×`a` + `y` with `-s
  aa`. GNU ends its output `…xaa`; gvnix ends `…xaaa`. Both move every byte, and the
  difference is where the separator that straddles the 8 KiB block comes out: GNU's is
  a buffer-boundary quirk of its search, gvnix follows the rfind rule (a separator never
  straddles the one before it) that the record walk and the golden
  `tac-separator-overlap` case pin.
- A long record GNU refuses: `tac -b -s '' f f` with a 140000-byte `f` (one
  unterminated record). GNU 9.4 prints the first operand's 139264 bytes and dies with
  `tac: memory exhausted` (exit 1), where gvnix succeeds and prints both operands.
- The standard input's offset before the run: `{ head -n1 >/dev/null; tac; } < f` with
  `f` = `1\n2\n3\n`. GNU prints `3 2 1` — its backward walk starts at the file's end
  whatever offset the descriptor was left at, so the whole file comes out. gvnix prints
  `3 2`: its walk reads forward from the current offset first, so a record below it is
  past before the walk starts. GNU's `tac.c` lseeks to the file's start only for a
  regular file it opened by name, and matching it here would need a seek-to-start on the
  stage input, which `gvnix-applet-api` does not offer; the case is documented, not
  matched.
- The standard input's offset after the run: gvnix gives the stage input back to offset 0
  after a `-` operand (`run.rs`'s `unread(u64::MAX)` give-back), so a `cat` after `tac`
  prints the whole file and `tac - -` reads it twice. GNU leaves the descriptor where
  its last backward read ended — after its first block, which for an input that fits one
  block is the end, so a `cat` after `tac` prints nothing.

## Deliberate deviations (approved by Claude)

- The memory fallback above. The ported upstream suite pins it —
  `test_stdin_bad_tmpdir_fallback` in `tests/uutils.rs`, a G5 gate input — which runs `tac`
  with an unusable `$TMPDIR` and expects success; GNU, which has no such fallback, fails.
  `run.rs` keeps the two apart as `Fail::NoTemp`, which only `walk_in_memory` handles.
- `-r`/`-R`/`--regex` are refused until step 2 (card §3); the recorded case is parked under
  "Step 2" below.

## Open questions for review

None.

## Memory

The two pipeline cases that pin a peak (`tests/golden/pipeline.yaml`) are `tac-holds-stdin`
and `tac-long-line`; their numbers live here. Measured with
`/usr/bin/time -f %M target/x86_64-unknown-linux-gnu/release/gvnix-dev run "<pipeline>"` —
the static release build the pipeline suite runs — on 2026-12-05. `C` is
`target/ubox-corpus/long-line-64mib`: one record of 67108864 bytes plus its newline. `S` is
`target/ubox-corpus/random-1mib-x100`: 100 MiB in 1 MiB records. Peak resident set, KiB,
"text" being the run as `--output-format` chooses for a text consumer and "rows" being the
same run forced onto rows with `GVNIX_TEST_FORCE_ROWS=1` (which is how G7 checks both paths
with one case):

| pipeline | text | rows |
|---|---|---|
| `cat C \| tac \| cat > /dev/null` | 155064 | 155340 |
| `tac C \| cat > /dev/null` | 154692 | 154748 |
| `tac C > /dev/null` | 153792 | 153744 |
| `cat S \| tac \| cat > /dev/null` | 9676 | 9676 |
| `tac < S` — the bench's seekable stdin redirect | 6912 | 6656 |
| `cat C \| cat > /dev/null` — the two stages either side, no `tac` | 8192 | 7680 |

`gvnix-dev --version` alone is 2560 KiB, the baseline the golden harness measures growth
over. It allows 200 MiB of growth for `tac-long-line` and 32 MiB for `tac-holds-stdin`
(measured peak there about 13 MiB, against the 100 MiB input: the bound pins the
pipe-copy path, not the held-whole one the 260 MiB it replaced allowed). The worst row
above is `tac-long-line` on rows at 155340 KiB, about 149 MiB of growth.

The walk is GNU's. A seekable operand is read from its end in blocks (`tac_seekable`), so a
file is never held whole; standard input and any other non-seekable input is first copied to
a temporary file in `RunCtx::tmp_dir()` — the core's own `$TMPDIR`-following rule — created
(exclusive, 0600), opened again for reading, and unlinked before the first byte is copied
(as GNU's `record_or_unlink_tempfile` leaves it): from then on it has no name, so no exit
path (error, `SIGPIPE`, cancel, panic) can leave it behind; the kernel frees it when both
handles close. That copy is then read from its end the same way. The card marks `bounded_memory:
false` for one reason: a single record longer than the read buffer is held whole to reverse
it, as in GNU. Everything else is bounded by the read buffer.

Copying stdin to a temporary file is what bounds the 100 MiB shape. The design this replaced
held stdin whole — the card records it costing 108 MB against GNU's 1.8 MB — while copying
to a temporary file brings `cat S | tac | cat` to 9676 KiB, near the read buffer. GNU's
reference buffers stdin to a temp file the same way and stays near 1792 KiB.

What the remaining bytes are, on the rows path of a single record longer than the read
buffer — `tac-long-line`'s question:

- the record as the walk's window, reached a block at a time as the walk moves back. A
  record longer than the block doubles the block, as GNU's buffer does, so one record of
  64 MiB is held whole: there is no way to reverse a record before its first byte is seen;
- the record's bytes as the `Value` its row holds. Unavoidable in the row model (04 §4): a
  row's field owns its bytes, so a record leaves the window as a copy, not a view. `tac C >
  /dev/null` shows the price on its own — 153792 KiB writing bytes against 153744 KiB
  writing rows, the row's copy and the window's costing about the same once the window is
  handed back;
- the record on its way out, into the frame the next stage reads.

On the rows path the window is handed back before the record is serialized into that frame,
so the peak is two record-sized things at once — the window while the record is copied into
its value, then the value and the frame — and not three. That hand-back is what keeps
`tac-long-line`'s rows path under its 200 MiB bound: holding the window through the framing
would add a third record-sized copy. On the text path the writer is handed slices of the
window, so there the window stays whole until the walk is through with it; that is the
155064 KiB above.

Below the scale of one long record, memory is the read buffer and the record in flight, on
whichever path the input arrives: `cat S | tac | cat` (100 MiB through a pipe) peaks at
9676 KiB on both paths, because the pipe's bytes go to the temporary file and the walk only
ever holds one 1 MiB record. `bench.yaml`'s stdin rows run the same 100 MiB volume
(`{corpus:random-1mib-x100}`) through standard input, but the harness redirects a file in,
so tac's stdin is seekable and walks in place: `tac < S` peaks at 6912 KiB (text) and 6656
KiB (rows), near the reference under the default RSS bound (2× GNU + 8 MiB, 11776 KiB against
GNU's 1792).

## Step 2: the recorded -r case

Recorded from the reference with `cargo xtask golden tac --record-from-gnu tac-regex`; moved out of `tests/golden/text.yaml` for step 1 (which refuses `-r`, see the errors suite) and goes back into it with step 2:

```yaml
  - id: tac-regex  # `-r -s '[0-9]+'`
    args: ["-r", "-s", "[0-9]+"]
    files: {}
    stdin: "a1b22c\n"
    expect:
      stdout: |-
        c
        2b2a1
      stderr: ''
      code: 0
```
