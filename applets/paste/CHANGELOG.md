# `paste` changelog

## 0.1.0 — unreleased (applet/paste, M5)

- New applet, spec card `docs/applets/paste.md`: merge lines of FILE operands side
  by side (`paste_parallel`, `src/paste.c:169-328`), or one operand at a time
  (`-s`, `src/paste.c:336-413`), byte-exact to GNU coreutils 9.4 for every in-scope
  flag: `-d/--delimiters` (cycled list, escapes `\\0 b f n r t v \\`, `-d ''` as the
  empty delimiter, fatal unescaped trailing backslash), `-z/--zero-terminated`,
  repeated `-` operands.
- Upstream `src/uu/paste` reused per 08 §1.1 (see `UPSTREAM.md`): option names
  verbatim, the delimiter-list parser adapted to the reference's BYTE-wise
  stepping (upstream character-wise — "Upstream bugs found"), `command()` from
  `uu_app()` with GNU's option order and help text, the single-source stream kept;
  the merge loops fresh (stage ports, `soft_error` per file, `Flow::Stop`).
- All 21 upstream tests ported into `tests/uutils.rs` (none excluded); five
  multibyte expectations corrected to the reference, marked `// gvnix:`.
- Golden suites: 18 text cases, 9 structured (text-schema rows, SQL, select,
  routing, err-records), 10 pipeline (middle stage, early close, 1 GiB bounded-mem,
  pipefail, cancel, panic isolation, diamond), 13 errors, real gnu-diff matrix
  (37 rows × corpus: every option alone and in combinations).
- `tests/diamond.rs`: the two-port (`in0`/`in1`) diamond with spill AND bounded
  edges proves inputs are read in turn (02 §2.4).
- G0-G11 green (`GATES.md`); G10: wall ×1.12 of GNU, RSS inside the limit.

## 0.1.0 — review round 1 (M5)

The review found the merge logic correct (its own differential: 169 cases against the
host's GNU 9.4, stdout+stderr merged and the exit code, under `C.UTF-8`, `C` and
`en_US.UTF-8` — 166 identical in each locale; the three that differed are exactly
REQUIRED 1) and asked for three changes. The version stays 0.1.0: nothing in the schema,
the actions table or the option set moved. After these fixes all 169 match in all three.

- `-s`: the operand's terminator is now written BEFORE its read error is reported, as
  the reference does (`src/paste.c:398-399`, then 401-410). Measured on the host:
  `paste -s dir 2>&1` answers a blank row, then `paste: dir: Is a directory`; so do
  `paste -s a dir b 2>&1` and `paste -s dir dir 2>&1`. In parallel mode the order was
  already the reference's and is unchanged. Pinned by unit tests on both output paths
  (a stage whose two ports share one buffer) — the golden pipeline cases for this
  shape need descriptor duplication (`2>&1`) in `gvnix run`, which the core has not
  implemented: kept as `CONTRACT_REQUEST.md` §1 with the two cases drafted.
- On a terminal the merge now shows each row as it is made: `Output::is_terminal()`
  (api-0.78) is read once, next to `renders_text()`, kept in `Em`, and the collected
  bytes are handed to the port at every row end — GNU's stdio line-buffers a terminal,
  and held to 64 KiB nothing appeared while the input waited. Off a terminal nothing
  changes (G10's batching). Measured with the review's `interactive.py`: `paste -`,
  `paste - -` (both GNU: yes) and `paste -s` (GNU: no) now agree.
- NOTES.md: the one real difference from GNU, recorded instead of claimed away — GNU
  writes a long line byte by byte, this applet holds one line per column (what `nl`
  and `comm` do), with a release-build RSS table; USAGE.md states the bound. Alongside
  it, `seg` now sends a segment that fills a batch straight to the port, so a long
  line is held once rather than twice: the measured peaks fell from 133.7/198.8/133.6
  MiB to 67.8/133.6/68.3 MiB against GNU's 2.1 MiB on a 64 MiB line.
- The review's answers to the three open questions are recorded in NOTES.md: the
  non-UTF-8 `-d` octal rendering is confirmed by the review's own cases and unit tests
  are enough; question 2 is REQUIRED 1 above; question 3 — `run_diamond` with
  `["in0", "in1"]` is the expected spelling until F9.
