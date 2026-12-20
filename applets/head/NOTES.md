# `head` notes

What is worth knowing about this implementation, and the places where it is not GNU's
machine code. Scope is the spec card's (§2 in, §3 none); the reuse record is in
`UPSTREAM.md`, the API asks in `CONTRACT_REQUEST.md`.

## The option loop: `args.rs` replays argv, it does not read `ArgMatches`

The core runs the command in `command()` before `parse()` is called (04 §2), so clap sees
the arguments first. It decides what is an option and what is an operand — the shapes, the
`--` handling, the reserved prefixes — and `args::scan` then walks the same argv in
glibc's order, keeping what `head.c`'s option loop keeps. That second pass is not
decoration; every one of these behaviours is a golden case and none of them is what clap
would do:

| Behaviour | Why clap's matches cannot give it |
|---|---|
| `head -c x f` → `invalid number of bytes: ‘x’`, exit 1, **no** `Try 'head --help'` line | a value rejected *inside* the option loop is not a usage error; a `UsageError` always gets the `Try` line from the core. So the refusal is carried as an error record (`args::refused` → `run.rs`) |
| `head -10000000000000000000000 f` → the same message *plus* `: Value too large for defined data type` | `xdectoumax` names the errno; ours comes from the prelude's `parse_gnu_count` (`GnuParseError::Overflow`) |
| `head f -1` → `invalid trailing option -- 1` | glibc reports a digit option that is not the first argument; the optstring `c:n:qvz0123456789` declares those hidden options so the message is GNU's and not `invalid option -- '1'` |
| `head --li f` → `option '--li' is ambiguous; possibilities: '--lines'` | the candidate list is in `long_options` declaration order, so the options are declared in GNU's order |
| `head -c 5 --help`, `head --help --definitely-invalid` | `--help`/`--version` print *from the point in the loop where they appear*: `-c x --help` errors and never prints help, `--help -c x` prints help and exits 0 |
| `head -5l`, `head -5kl`, `head -9x` | the obsolete first argument is expanded by `upstream::parse::parse_obsolete` into the options it stands for, and then read by the same loop, so its errors are the loop's errors |
| `head --presume-input-pipe` → `unrecognized option` | GNU's `long_options` entry is literally `-presume-input-pipe`; clap cannot spell that, so the hidden hook is declared as an alias (`---presume-input-pipe`) and `args::scan` answers GNU's error for the bare spelling |

`command()` is still the source of the *help text* (G11: every in-scope flag listed) and
of the shape checks, so a `--bytes=` with no value is clap's error, which matches glibc's
wording for the long form; the short form's missing value is produced by the replay
(`-c` needs the next argv element).

### In-loop and post-loop checks (api-0.80, `OPTIONS_IN_ORDER`)

glibc reports a getopt error when its loop *reaches* the option, and `head.c` checks its
option values inside that same loop, so which error comes first is decided by where the
check sits in `head.c`. The applet opts in (`lib.rs`: `const OPTIONS_IN_ORDER: bool = true;`)
and the core then calls `parse()` on the arguments before the failing one with
`ctx.options_cut` set (`crates/gvnix-applet-api/src/registry.rs:217-234`; a returned `Ok`
is dropped there, only an `Err` is printed). `args::parse` splits its checks the same way
`head.c` does (`src-ref/gnu94/coreutils-9.4/src/head.c`, cited below as `head.c:…`):

| Where | Check | In `args::parse` |
|---|---|---|
| before the loop | head.c:956 `if (1 < argc && argv[1][0] == '-' && ISDIGIT (argv[1][1]))`: the obsolete first argument is read by `head.c` itself, its trailing letters refused at head.c:1005-1006 (`invalid trailing option`, then `usage (EXIT_FAILURE)`) and its count at head.c:1016 (`string_to_integer`) | `parse_obsolete` runs before `scan`; its `Stop::Usage`/`Stop::Refused` are returned as they are, so they win over a later getopt error (`head -5x -c`, `head -1000000000000000m -c` reach GNU's message, measured) |
| **in the loop** | head.c:1034-1039 `case 'c':` → `n_units = string_to_integer (count_lines, optarg)`; head.c:1042-1047 `case 'n':` — both go through head.c:911-915 `string_to_integer` → lib/xdectoint.c:67-73, which ends the program with `error (EXIT_FAILURE, …)`: one line, no `Try`, exit 1 | `Stop::Refused(msg) if c.options_cut => Err(UsageError::fatal(msg, 1))` (args.rs:530) |
| in the loop, getopt's own | head.c:1024 `while ((c = getopt_long (argc, argv, "c:n:qvz0123456789", …))` and head.c:1066-1069 `default:` (a digit of the optstring) | the core's option table (`OptTable::check_at`) produces these; the applet never does |
| after the loop | head.c:1077-1081 `if ( ! count_lines && elide_from_end && OFF_T_MAX < n_units)` — the `off_t` limit of `-c -N` | guarded by `if !c.options_cut` (args.rs:549): with a cut the applet answers `Ok` and the core's getopt error is printed (`head-order-bytes-offt-after-loop`) |
| after the loop | head.c:1072-1075 `print_headers` from `header_mode == multiple_files && optind < argc - 1` — an operand-count comparison | nothing to skip: `-q`/`-v` override instead of conflicting, and the value `parse()` returns on a cut is dropped, so no header decision is taken from the cut arguments |
| after the loop | head.c:1084-1086 `file_list = (optind < argc ? &argv[optind] : default_file_list)` — "missing operand" is stdin for `head`, and extra operands are never an error | nothing to skip; head has no operand-count error at all |

That is the whole division for this applet: only the two count values are checked in the
loop, and only the `off_t` limit can report anything after it. Both halves are
load-bearing, which the two mutations in `PR.md` show (with `OPTIONS_IN_ORDER` false the
8 in-loop goldens fail; with the cut ignored — the post-loop guard always taken —
`head-err-count-over-off-t-max` fails, and with the limit reported *as if* it were an
in-loop check `head-order-bytes-offt-after-loop` fails).

## One algorithm per mode: streaming

04 §5 gives an applet `Input::chunks()` — since api-0.14 also `next_chunk_max` and
`unread` — and `Input::meta()`, but no seek and no position. GNU `head` has two paths — a
seek-based one for regular files (`head_backwards_{lines,bytes}`, `find_nth_line_from_end`)
and a streaming one for pipes and for `---presume-input-pipe`. Here there is only the
streaming one, which is the path the reference itself uses for unseekable input and which
produces the same bytes:

- first N bytes / first N lines: ask the input for no more than the count
  (`next_chunk_max(left)`), write, and stop — GNU's `read (infd, buf, MIN (bytes_remaining,
  size))` — so nothing is ever taken past what is printed, and the rest of a pipe stays
  with the next reader. In the lines form the part of the chunk after the Nth separator is
  given back with `unread`, as GNU's `head_lines` seeks it back. Stopping reading is also
  what makes the upstream process see `Closed` in a pipeline (spec card §7.4, golden
  `head-upstream-sees-closed`).
- all but the last N bytes / lines: upstream's `TakeAllBuffer`/`TakeAllLinesBuffer` queue,
  bounded by the user's N (spec card §7.3). A count that does not fit a machine word keeps
  nothing back, so nothing is printed — GNU's
  `catch_too_large_numbers_in_backwards_bytes_or_lines`. What the buffers still hold at the
  end of the input is given back to the input, which is what GNU's backwards path leaves to
  the next reader of the descriptor.
- one copy step of the byte form is not upstream's: the part of a chunk that is not held
  back is written from the chunk, and only the held tail is copied (`min(N, chunk)` bytes
  per chunk instead of `chunk`). Upstream must copy because its `Read` buffer is reused as
  well, so this is not a difference of algorithm but of where the bytes already are. The
  stage input has to be copied because `next_chunk` invalidates what it handed out.
  `test_all_but_last_bytes_beyond_one_chunk` covers N = 1 … 131072 over a 1.3 MB input,
  as a pipe and as a file operand.
- a zero count reads nothing: `head -c 0 d` and `head -n 0 d` succeed on a directory,
  because the reference never reaches the failing `read` (golden `head-err-zero-count-directory`).

### Measured (G10, spec card §10, `cargo xtask gate head --only G10`)

| Benchmark | wall | GNU | ratio (limit 1.5) | peak RSS | GNU (limit 2× + 8 MiB) |
|---|---|---|---|---|---|
| `head -n 1000000 numbers-1e6` | 4.35–4.60 ms | 3.46–3.74 ms | ×1.17–×1.33 | 3840–4096 KiB | 1792 KiB |
| `head -c -1 random-1mib` | 0.82–1.02 ms | 0.73–0.78 ms | ×1.12–×1.27 | 3584–4352 KiB | 1792 KiB |

Four runs on this machine, two before api-0.15 and two after, gave ×1.20, ×1.33, ×1.17 and
×1.17 for the first and ×1.17, ×1.26, ×1.12 and ×1.27 for the second (the machine was
carrying other work), so treat a ratio as a range and not a constant; the committed
GATES.md holds the run that counts. Before the copy step above, the second benchmark
measured ×1.14 here and **×1.41 on the CI runner** — the reason the step is worth taking
even though it is not upstream's. The first benchmark is the plain first-N-lines path: one
`memchr` scan and one write per chunk; what is left between it and GNU is the stage's
buffering and the fact that uutils' Linux `splice` fast path for `head -c N`
(`uucore::pipes::send_n_bytes`) has no equivalent through the contract. The first ratio is
still the one to watch. `head-bounded-mem` and `head-bounded-mem-elide` (golden, pipeline)
hold the memory side.

api-0.14 did not move these, and it should not: `next_chunk_max(want)` clamps `want` to
the same 128 KiB the plain read used, so a large count reads the same chunks. Checked
separately on the host (300 runs each, release binary, GNU 9.4 beside it), where what
differs between `-n 1`, `-c 7`, `-c 131072` and `-c 1000000` is the process start, not the
read size: 0.17/0.29, 0.17/0.28, 0.17/0.29, 0.23/0.31 s (GNU/gvnix). The first-N-bytes
path now reads *less* than before for a small count, which is what GNU does.

## What a run leaves on the stage input (api-0.14, fixed for edges in api-0.15)

GNU stops reading at the byte after the last one it prints, so whoever reads the same
descriptor next continues there. Two shapes make that visible:

```
head -c 1 - -          < f     the second `-` starts at byte 1
{ head -n -2; cat; }   < f     `cat` prints the two lines head held back
```

The core owns the answer (04 §5; `CONTRACT_REQUEST.md` §1 is closed by api-0.14):
`next_chunk_max` bounds a read by what the copy still has to print, `unread` gives back
bytes it took and did not print, and at the end of every stage the core gives back what it
read ahead. All three work by seeking, so they do something only on a **shared seekable
file** — the stage's stdin when it is a regular file, or a `< f` redirection. Everywhere
else they change nothing and return 0 (a pipe, a plain operand file, an in-process edge),
which is GNU's `lseek` failing with `ESPIPE` and its read-ahead being lost — including a
pipeline stage's in-process edge, which api-0.15 makes answer 0 rather than panic. So:

| the stage input | `head -n 1 - -` | `head -c 1 - -` |
|---|---|---|
| a file (`< f`) | line 1, then line 2 | byte 1, then byte 2 |
| a pipe | line 1, then nothing | byte 1, then byte 2 (never read) |
| a pipeline stage (`cat f \| head …`) | line 1, then nothing | byte 1, then byte 2 |

Checked by the ported `test_validate_stdin_offset_lines`/`_bytes` (a real file on stdin,
and a shadow handle to read what is left), by the `- -` rows of the differential matrix
(928 cases; both sides get a file stdin there), and by `head-*-dash-twice-file` in the
pipeline suite. The pipe half is `test_dash_twice_from_a_pipe_*` (a pipe filled before the
command starts, so there is no race) and the three unit tests in `run.rs`.

The cross-process shape — `{ head -n -2; cat; } < f`, two processes sharing one descriptor
— is the one the golden harness cannot express: a case is one argv, and a `pipeline:` case
is one `gvnix run`, whose stages do not share a descriptor with `cat`. It is covered by the
ported upstream offset tests, which check the same offset through a shadow handle, and by
the shell probes recorded in PR.md and in the review reply.

## Names, quoting, and the two labels

Everything about an operand is bytes: the name in a header, the name in an error, and the
count's value (`args::scan` works on `OsStr` bytes, `parse_gnu_count` on `[u8]`). GNU
prints `standard input`, not `-`, for the stage input in headers *and* in `error reading
…`; `run.rs` takes that label from `Operand::is_stdin()`, as `head_file` does. Quoting is
the core's `quote_name(…, ShellEscapeAlways)`, which is GNU's `quoteaf`: a name with an
apostrophe is `'d'\''e'`, a name with an invalid UTF-8 byte is `'w'$'\377''x'`
(`edge-name-invalid-utf8`, `head-err-quoted-name`).

## Known differences from GNU

1. **A closed standard descriptor.** `head <&-` and `head f >&-` read as empty or write
   nowhere where GNU says `Bad file descriptor`: Rust's runtime reopens closed fds 0–2 on
   `/dev/null` before `main`, so neither the runner nor an applet can see that the
   descriptor was closed. Approved in head's review as a core-wide deviation for every
   applet (docs/CHANGELOG.md, api-0.14).
2. **`--help` and `--version` text is gvnix's**, not GNU's bytes (clap renders the layout;
   the license and "Written to match GNU coreutils 9.4" line are the project's). Every
   in-scope option is listed, as G11 asks. The two golden cases that involve them pin the
   part that is GNU's — exit status, empty stderr, and where in the argument order the
   help wins over a bad value (`head-err-help-ends-options`,
   `head-err-version-ends-options`, `head-err-help-after-a-count`). Same convention as
   `dirname`'s.
3. **One byte in one message.** For `head -9ÿ`, GNU's `invalid trailing option -- %c`
   emits the raw byte (`0xC3`); an error record's message is a `String`, so we emit the
   same byte value as text (`Ã`, i.e. U+00C3). Only reachable with a non-ASCII byte right
   after the digits of the obsolete form; a *name* with such a byte is quoted byte-exactly
   (see above), because that path goes through the core's quoter.
4. **`---presume-input-pipe` is accepted and does nothing.** It is GNU's hidden hook for
   its own test suite, which selects the streaming algorithm; we only have that one, so the
   flag parses and is ignored, exactly as `head --version` reporting a different build does
   nothing. The spelling `--presume-input-pipe` is refused as GNU refuses it.
5. **No code snippets in diagnostics.** uutils 0.12 can underline the offending part of a
   size (`feat_diagnostics`); GNU 9.4 prints one plain line, so that is what we print
   (`head-err-invalid-count`, and the three excluded upstream snippet tests).

Nothing else in the in-scope behaviour differs: the 928-vector differential matrix
(`tests/gnu-diff.yaml`, G5, whose `- -` rows exercise the stage-input offset), the 432-vector
order matrix of `tests/tools/order-diff.sh` (host GNU 9.4, the four placements of a refused
value against each getopt error), and 201 golden cases (47 text, 42 errors, 17 pipeline, 9
structured — 2 run, 7 wait for M3/M4 — and 86 generated by `xtask` for the edge suite)
compare against the pinned GNU container and are identical, including exit statuses and
stderr wording. The whole gate run is green on this tip (G6 SKIP, G12 pending); the two
cases that were red at the last tip were both core-side and api-0.15 fixes them — see the
end of "Questions from the first review round".

## Deliberate deviations (approved by Claude)

- A closed standard descriptor reads as empty / writes nowhere (Known differences 1).
  Core-wide, approved in head's review round 1.

## Questions from the first review round, and the answers

1. *Should the core own the put-back (`CONTRACT_REQUEST.md` §1), or is applet-side
   carrying acceptable until it does?* The core owns it, as **api-0.14**:
   `next_chunk_max`, `unread`, and giving back the read-ahead at the end of a stage. The
   applet's carry, `into_carry` and the `carry` plumbing in `run.rs` are gone, and the two
   upstream offset tests are ported. See "What a run leaves on the stage input".
2. *`ErrRecord::errno_at` (§2)?* **Declined** — the wording differs per tool; the 15 lines
   in `run.rs::record` stay. *Follow-up, api-0.32:* `ErrRecordExt::io(&e)` is the part that
   was actually missing, so `record` now ends `r.path(p).io(e)` and both diagnostics —
   `cannot open …` from the open site and `error reading …` from the read site, which is
   how a directory operand fails (GNU opens it, the read gives EISDIR) — carry the symbolic
   `errno` and the numeric `code`. The wording stays ours, and the usage-like record in
   `run.rs::run` keeps both fields unset, as 04 §8 requires.
3. *G10: buy back the `head -n 1000000` margin?* **Not now.** Keep the gate green and
   spend the effort elsewhere; the remaining margin is the stage's chunking and the absent
   `splice` path, not a copy. Recorded here so a later round can find it.
4. *The four `/proc` and `/sys` upstream tests (`test_read_backwards_*`): port them or
   exclude them as platform probes?* **Kept ported** as they are, with upstream's own
   `cfg`s; they relax themselves when the file is absent or empty, and they do not run in
   the Windows/macOS check (G1 only compiles those targets).

Two things found while doing this follow-up, both reported to the core rather than worked
around here — **both fixed in api-0.15**, which this branch now carries:

- **`seek_back` underflowed on an in-process edge** (`crates/gvnix-applet-api/src/input.rs`,
  the `read_total - ahead` subtraction before the `frame`/`batch` check; `read_total` counts
  OS reads only). Any stage that stopped reading in the middle of a frame panicked at the
  end of the stage — `cat a.txt | head -n 2 | head -c 4 | cat`,
  `seq 1 100000000 | head -c 3 | cat` — which was G7's `head-middle-stage-flags` and
  `head-early-close-bytes`. Fixed by putting the check first: an in-process edge answers
  `unread` with 0, the same as a pipe, which is what the table above assumes.
- **A golden case recorded from a file stdin and run against a pipe.** `run_host` fed
  `stdin:` through `Stdio::piped()` while `--record-from-gnu` and the live comparison used
  `< /work/cN.in`, a regular file (`xtask/src/exec.rs:88` against `:343`). GNU answers
  `-n 1 - -` differently for the two shapes (`a`,`b` for a file; `a`, nothing for a pipe),
  so `head-dash-twice` could only ever pass while the applet carried the read-ahead itself.
  Fixed by making the host feed `stdin:` from an unnamed regular file, as the container
  does; no recorded `expect:` was touched.

That leaves the four tables' behaviour as the only definition of "what a run leaves
behind", and it is GNU's: bounded reads, and put-back where a put-back is possible.
