# `tail` notes

M2, api-0.20 (the review rounds merged `api-0.19`, then `api-0.20`). Everything marked *measured* was
produced by the command next to it. Expectations are recorded only from the pinned
reference container — `cargo xtask golden tail --record-from-gnu <id>` and
`cargo xtask gnu-run tail -- …`, and for the few cases `gnu-run` cannot express (an
argument that is not UTF-8, a fixture directory under a shell) `docker run …
gvnix-gnu-ref:probe` directly. The host's `tail (GNU coreutils) 9.4` is used for
cross-checks and timings only — never to record an expectation, because for a directory
operand its ext4 gives a different answer from the container's overlay (the approved
deviation recorded under "Deliberate deviations"). Where a line of GNU source is quoted it is from `src/tail.c` of
coreutils-9.4.tar.xz with the real line numbers; uutils quotes are from
`vendor/uutils-coreutils/src/uu/tail` at the pinned 0.12.0 commit.

## The option loop: `args.rs` replays argv, it does not read `ArgMatches`

`command()` builds the clap `Command` (starting from upstream's `uu_app()`, 08 §1.1) and it
exists for two reasons: it declares the option names so `--help`, the manifest and the
core's own getopt model are complete, and it declares the *hidden digit options* of GNU's
optstring `c:n:fFqs:vz0123456789` so that `tail f -1` is the reference's error and not
`invalid option -- '1'`.

The values, however, are read by `args::scan`, which walks `ctx.args` the way glibc's
`getopt` does. Two reasons, both observable:

1. **The two kinds of error are different in `tail.c`.** A bad option letter or an
   unrecognized long option goes through `usage (EXIT_FAILURE)`: the message, then
   `Try 'tail --help' for more information.`, exit 1. A bad *value* —
   `tail -c x`, `-n 5x`, a digit out of context, a bad `-s`, a bad `--pid`, an obsolete
   number that does not fit — goes through `error (EXIT_FAILURE, …)`: one message, exit 1,
   **no `Try` line**. clap cannot make that distinction, so `scan` returns
   `Stop::Usage` for the first kind (a `UsageError`) and `Stop::Refused` for the second
   (an error record, no `Try` line) — `run::run` turns the latter into an `ErrRecord` and
   returns. Measured both: `cargo xtask gnu-run tail -- -x` and `… -- -c x`.
2. **`--help`/`--version` print from inside the loop.** glibc exits where it meets them:
   `tail -x --help` is the option error, `tail --help -x` is the help. `scan` sets
   `Display` at the point in the walk where it meets the option, and `run` prints before
   anything else, so the order is the reference's without a second pass.
3. **`from_start` is a flag, not part of the count.** `tail.c:2155-2167` is
   `count_lines = (c == 'n'); if (*optarg == '+') from_start = true; else if (*optarg ==
   '-') ++optarg; *n_units = xdectoumax (…)` — the flag is never reset, so a later count
   without a `+` keeps counting from the start and only changes the unit and the number.
   `scan` keeps the same flag (`Scan::from_start`), which is why `tail -n +2 -c 2K f`
   starts at byte 2048 (measured; unit test `args::tests::from_start_is_sticky`, golden
   and matrix rows `-n +2 -c 2K`, `-c +1 -n 3`, `--lines=+5 --lines=9999`, `-n +0 -n1`,
   `-n 2 -c +3`). The obsolete form sets the flag once before the loop
   (`tail.c:2128-2130`), and since the form needs one argument, a plain file, or `--`
   (`tail.c:2062-2066`), nothing but operands can follow it.
4. **`OptTable` is built once per process** (`args::opt_table`): the replay looks every
   option up in it. It is pure data, so caching it is safe; it measured no difference in
   the benchmark (the clap work is the core's), and `04 §7` forbids only `static mut`.

The obsolete form (`tail -2 f`, `+10`, `-1c`, `-b`, `-5f`) is expanded by
`upstream::parse::parse_obsolete` into the options it stands for, on the argument's bytes,
for the **first argument only** — `tail.c:2052-2135` with the argument-count guard at
`tail.c:2062-2066`; and it is tried before the getopt walk, which is why `tail -1c` is one
byte and `tail f -1c` is `option used in invalid context -- 1`. Both forms are in the
`tests/gnu-diff.yaml` matrix (`-1c`, `-3c`, `-2b`, `-b`, `-1l`, `-l`, `-c`, `-3z`, `-3v`,
`-3q`, `-10ff`, `-1x`, `-5n`, `+1`, `+2`, `+0`, `+100`, `-0`, `-007`, `+3c`, `+3 --`) and
all 1776 resulting cases are identical to the reference.

### In-loop and post-loop checks (api-0.80, `OPTIONS_IN_ORDER`)

glibc reports a getopt error when its loop *reaches* the option, and `tail.c` checks
its option values inside that same loop, so which error comes first is decided by where
the check sits in `tail.c`. The applet opts in (`src/lib.rs`:
`const OPTIONS_IN_ORDER: bool = true;`) and the core then calls `parse()` on the
arguments before the failing one with `ctx.options_cut` set
(`crates/gvnix-applet-api/src/registry.rs:217-234`; an `Ok` from a cut is dropped —
only an `Err` is printed). `args::parse` splits its checks the same way
(`src-ref/gnu94/coreutils-9.4/src/tail.c`, cited below as `tail.c:…`):

| Where | Check | In `args::parse` |
|---|---|---|
| before the loop | `main` at 2323-2326: `obsolete_option = parse_obsolete_option (…)`, the shape guard at 2062-2066, the oversized count at 2122-2126 (`xstrtoumax … error (EXIT_FAILURE, errno, "invalid number", …)`) | the obsolete expansion runs before `scan`, and its answer wins as-is — but it is never *tried* on a cut: the guard (2062-2066) allows only operands or `--` after the obsolete argument, and a cut exists only when a getopt error is among the arguments, so the cut prefix's shorter argv cannot mis-open the form (`tail -5 -c`, `tail -5 f -Q` reach GNU's `option used in invalid context -- 5` — the digit case of the loop at 2228-2231 — measured both sides; unit test `a_cut_never_reads_the_obsolete_form`) |
| **in the loop** | 2143-2233 `while ((c = getopt_long (…)) != -1)`; `case 'c': case 'n':` 2155-2165 → `*n_units = xdectoumax (…)` → `lib/xdectoint.c:66-73`, `case 'f'/LONG_FOLLOW` 2169-2177 → `XARGMATCH`, `case MAX_UNCHANGED_STATS` 2183-2188, `case PID_OPTION` 2194-2196, `case 's'` 2206-2213 (`xstrtod … && 0 <= s`), `case '0'…'9'` 2228-2231 — all end the program inside the loop: `error (EXIT_FAILURE, …)`, one line, no `Try`, exit 1 (xargmatch is the one that ends with `usage (EXIT_FAILURE)`, **with** the value list and the `Try` line) | `Stop::Refused(msg) if c.options_cut => Err(UsageError::fatal(msg, 1))` (args.rs:1004); the `--follow`/bare-hook refusals are `Stop::Usage` and already returned `Err` — on a cut they win the same way; `apply_max_unchanged` checks the value in **both** modes (a good N stays refused as an option, §3); the digit and the hidden-hook refusals are `scan`'s, never the core's |
| in the loop, getopt's own | the optstring itself, 2143-2144, `default: usage (EXIT_FAILURE)` 2232-2233 | the core's option table (`OptTable::check_at`) produces these; the applet never does — that is what a cut means |
| after the loop | end of `parse_options`, 2237-2256: `warning: --retry ignored…` (2242-2243), `warning: --retry only effective…` (2246), `warning: PID ignored…` (2249-2251), `warning: --pid… not supported` (2252-2255) | `run.rs` prints them (unchanged); on a cut `run` is never reached and `parse` answers `Ok`, so only the core's getopt error appears (goldens `tail-order-afterloop-retry`, `tail-order-afterloop-pid`) |
| after the loop | `main` 2337-2345: the operand list — no operand is stdin, and **extra operands are never an error** | nothing to skip: `parse` reports nothing about operands |
| after the loop | `main` 2357-2358: `if (found_hyphen && follow_mode == Follow_name) error (EXIT_FAILURE, …)` — `cannot follow '-' by name`, the one post-loop check that can report something fatal ("options that conflict" in 04 §2's list) | the decision is taken in `parse` — and only when **not** cut — recorded as `TailArgs.name_required` (args.rs:1017, helper `follows_name_without_a_name`), printed by `run.rs` exactly where `main` does (before any open, after the warnings); on a cut nothing is recorded and the core's error answers (golden `tail-order-afterloop-name`, unit test `a_cut_takes_no_decision_gnu_makes_after_its_loop`) |
| after the loop | `main` 2331-2333 (`if (from_start) if (n_units) --n_units;`), 2364-2375 (the `isatty (STDIN_FILENO)` warning — never in a pipe), 2379-2380 (`! n_units && ! forever && ! from_start` → exit 0), 2386-2389 (the header decision) | `s.mode.adjusted()`, `run.rs`'s early return and header count — no error, and on a cut `run` is not reached (golden `tail-order-afterloop-zero`) |

That is the whole division for this applet. Both halves are load-bearing, which the
two mutations in `PR.md` measure (with `OPTIONS_IN_ORDER` false 23 of the 34
`tail-order-*` goldens fail — all but the ones that ask for the core's own error, which
the model gives either way — `option_values_reach_the_user_in_gnus_order` fails and
`tests/tools/order-diff.sh` drops to `order runs=204 differ=133`; with the cut ignored —
`c.options_cut` read as true everywhere — the post-loop `tail-F-stdin`/`tail-F-stdin-dash`
goldens fail, because `name_required` is then never recorded, `tail-err-obsolete-number-too-big`
loses the pre-loop obsolete expansion, and 16 unit tests fail with it).

## Two ways to read, chosen by the input

`tail.c` picks its algorithm from `fstat` and `lseek` (`tail_lines`/`tail_bytes`,
lines 1806-1930): a regular file is walked backwards from its end, anything else is read
once into a ring of line/byte buffers. api-0.19 gave the contract the same reach —
`ChunkIter::unread` now seeks an operand's descriptor as well as the stage's stdin — so
`run::one` makes the same two choices and no others:

| the input | what runs | the reference |
|---|---|---|
| a regular file (FILE operand **or** the stage input) | `end_of_file()` (`skip_sized`) then `unread` one `BUFSIZ` block at a time, each block scanned in place with `memrchr` | `file_lines` (tail.c:515-590), `tail_bytes`' `lseek (fd, -n_bytes, SEEK_END)` (1837-1861) |
| a pipe, FIFO, socket, character device, `/proc` file, in-process edge | `upstream::chunks::{LineRing, ByteRing}` | `pipe_lines` (602), `pipe_bytes` (740) |
| `-c +K` on anything | seek then copy for a regular file or a directory; read-and-discard (`start_bytes`) elsewhere | `tail_bytes` 1817-1829 |
| `-n +K` on anything | `start_lines` then copy | `tail_lines` 1880-1886 |

What was here before api-0.19 — a second `ctx.fs().open_read()` pass for a FILE operand
too big to hold, with a `HELD_MAX` crossover and a whole-file delimiter count — is gone,
along with `reopen_bytes`/`reopen_lines`/`count_lines`/`Skip`. It existed only because the
applet could not seek an operand; `CONTRACT_REQUEST.md` §1 asked for the seek and §2
described the workaround, and both are now closed.

The walk's block is `BUFSIZ` (8192), like `file_lines`: "reading 'BUFSIZ' bytes at a time"
(tail.c:506-507), with the first, possibly short block aligned as GNU aligns it —
`(end - start) % BUFSIZ` (527-531), which `unread (prev + blk)` reproduces exactly.
Nothing is allocated per block: the block is scanned where it lies (`next_chunk_max` hands
out the core's buffer), the delimiters are walked with `memrchr` from the end, and the scan
stops at the wanted count. The copies ask for at most what is left, as
`dump_remainder (…, end_pos - (pos + bytes_read))` does. And when the boundary is inside
the block being scanned, that block's remainder is written **from the block** (559-561):
the descriptor already sits past it, so there is nothing to seek back and re-read.

### How the end of the file is found (this reads like a scan; it is not)

`end_of_file` is called **once per operand**, before the walk, never inside it. It asks
`ChunkIter::skip_sized` — which is `gvnix_sys::sized_file`, an `fstat`, and a `lseek` to
that size, reading nothing — and then adds whatever is still unread:

```
$ strace gvnix tail -n 10 < numbers-1e6           # size 6888896, not a page multiple
lseek(4, 6888896, SEEK_SET) = 6888896            # the stat's size. No read at all.
lseek(4, -8192,  SEEK_CUR)  = 6880704            # first BUFSIZ block, and the answer is in it

$ strace gvnix tail -n 1 /tmp/pr/pm2.txt          # size 131072 = 32 pages, blocksize 4096
lseek(7, 127007, SEEK_SET) = 127007              # skip_sized stops a page short, on purpose
read (7, "…", 131072) = 4065                    # ← the loop in end_of_file
read (7, "", 131072) = 0                        # the real end
```

The second case is why the loop exists. `input.rs:225-257` trusts the `fstat` size only
when `size % page_size != 0`; for a size that is a whole number of pages it seeks to
`size - size % (blksize + 1)` instead, because the last page of such a file can be a hole
or short and `st_size` then lies about the end. The loop reads at most that gap — bounded
by a block, not by the file — and also covers a file that grew after the `fstat`. For a
size that is not a page multiple `skip_sized` sets `eof`, and the loop runs zero times.

Why not use `st_size` as the offset directly: the offsets in the walk are relative to the
start of **this operand's data**, which for a shared stage input is partway into the file
(`{ head -c 5000; gvnix tail -n 3; } < f`), and `unread` only hands back bytes the iterator
itself passed. So the applet moves the iterator to the end and counts what it moved over,
which is also what keeps `test_stdin_redirect_offset*` honest.

One limit worth knowing when reading `input.rs`: `Core::seek_back` seeks `Src::File` and
`Src::OwnedFile` only. An **in-process** edge — a stage fed by another applet's frames or
batches, reachable only inside a pipeline — has no descriptor, so `unread` returns 0 and
those inputs take the ring path whatever their size. `-c +K` there reads and discards as
`start_bytes` does instead of seeking. Same bytes either way; the difference is only syscalls.

### Measured

The review's target for the walk: `tail -n 10 F` and `tail -n 10 < F` within about 50 µs
of `tail -c 10 < F` on the host. Met — the same release binary, median of 400 runs
(`subprocess.run` around each invocation, `time.perf_counter`), the host's GNU 9.4 beside
it, `F = tests corpus numbers-1e6` (6 888 896 bytes):

```
gvnix tail -c 10 < F      779 µs        gnu tail -n 10 < F   415 µs
gvnix tail -n 10 < F      766 µs        gnu tail -n 10 F     416 µs
gvnix tail -n 10 F        769 µs        gnu tail -c 10 < F   410 µs
gvnix tail -c 10 F        777 µs        gvnix --version       528 µs
```

Finding ten lines of a 6.9 MB file costs nothing over finding ten bytes of it: the four
`gvnix` timings are the same number, within their noise. The review measured `-c 10 < F`
755 µs and `-n 10 < F` 1012 µs at the first-review tip; the +250 µs of 128 KiB blocks,
per-block `Vec` copies and a `Vec` of ~18 000 line starts is gone, and the walk's own cost
is below what this harness can resolve.

`strace` shows why the file now costs nothing — one seek to the end, one `BUFSIZ` block,
and the answer written straight out of that block, exactly `file_lines` (tail.c:530-532,
554-561):

```
$ strace -e trace=lseek,read,write target/x86_64-unknown-linux-gnu/release/gvnix-dev tail -n 10 < numbers-300k
lseek(4, 0, SEEK_CUR)      = 0          # tell() for the from-start case
lseek(4, 7388824, SEEK_SET) = 7388824  # skip_sized: to the end, without reading
lseek(4, -8192,  SEEK_CUR)  = 7380632  # one BUFSIZ block back
read (4, "299671 xxxxx\n…", 8192) = 8192
write(5, "line 299990 xx\n…", 195) = 195   # from the buffer: no seek, no second read
```

G10 (`cargo xtask bench tail`, the container, hyperfine `--runs 10 --warmup 3`), at this
tip with api-0.20's static release binary (`target/x86_64-unknown-linux-gnu/release/
gvnix-dev` — since api-0.20 the release build G10 measures is static, non-PIE glibc on
Linux x86_64, and it lands under that path, not `target/release/`):

| benchmark | gvnix wall | GNU wall | ratio (limit 1.5) | gvnix RSS |
|---|---|---|---|---|
| `tail-1` `tail -n 10 numbers-1e6` | 0.60 ms | 0.55 ms | **×1.09** | 3584 KiB |
| `tail-c-big` `tail -c 1000000 random-1mib-x100` | 0.66 ms | 0.70 ms | **×0.95** | 3584 KiB |
| `tail-2` `tail -n 100000 < numbers-1e6` | 1.03 ms | 1.16 ms | **×0.89** | 3584 KiB |

The same three commands in the reference container, hyperfine `--runs 200 --warmup 10`,
two rounds, so this is not a sample of ten:

| command | gvnix | GNU | ratio |
|---|---|---|---|
| `tail -n 10 numbers-1e6` | 584-592 µs | 518-519 µs | ×1.13 |
| `tail -c 1000000 random-1mib-x100` | 620-628 µs | 724-731 µs | ×0.85 |
| `tail -n 100000 < numbers-1e6` (both through `sh -c`) | 1.4-1.5 ms | 1.5 ms | ×0.93-1.0 |

Host timings, median of 400 runs, the same binary as above, the host's GNU 9.4 beside it
(the host ratio is not what G10 scores; G10 runs in the container):

```
gvnix tail -c 10 < F      552 µs        gnu tail -c 10 < F   421 µs
gvnix tail -n 10 < F      549 µs        gnu tail -n 10 < F   423 µs
gvnix tail -n 10 F        549 µs        gnu tail -n 10 F     424 µs
gvnix tail -c 10 F        561 µs        gnu tail -c 10 F     421 µs
gvnix --version           333 µs        gnu -c 1e6 of 100MiB 614 µs   gvnix: 598 µs
```

### What the numbers looked like before api-0.20, and what they proved

Kept because this is the record of how the cause was found, and the second review round
asked for the measurements to stay. Same code, api-0.19, **dynamic** release binary. The
gate (`--runs 10`) gave `tail-1` ×1.20-×1.84 across runs — ×1.20 in the one full-gate run
committed in git history at `23b1945`, and ×1.73/×1.57/×1.56/×1.61 in the hub's CI at
`ae0ebc8`/`aa4d97f`/`cd71104`/`fde5434`/`ebd594c` — with our wall time at 0.78-0.83 ms
each time and GNU's at 0.50-0.66 ms. The 200-run means were 843-852 µs against GNU's
508-527 (×1.61-1.67), `tail-c-big` ×1.15-1.27, `tail-2` ×1.13.

Reading was not in that number: `tail -n 10 numbers-1e6` and `tail -n 10 /dev/null`
measured the same (843-852 vs 826-842 µs), and so did two other applets with the same
binary (`wc -c /dev/null` 791-812, `head -n 1 /dev/null` 807-831). The user/system split
put it in the kernel: `user 320-394 µs, sys 423-492 µs` for us against GNU's
`user 295-354 µs, sys 183-306 µs` — equal user time, 1.6-2.6× the system time, for a
4,158,736-byte dynamically-linked position-independent image against `/usr/bin/tail`'s
64,032. api-0.20 removed the loader and its 10,190 relative relocations, and that is
exactly the delta: our user time is unchanged (327-334 µs) and our system time fell from
423-492 µs to 212-226 µs, at or below GNU's 194-202 µs. `gvnix --version` went from 528 µs
to 333 µs on the host. So the second round's conclusion stands: the residual was never the
file, and it is now the core's no longer.

Memory: no path buffers an input. The review's case — one line of 300 MiB with no
newline, a FILE operand, `/usr/bin/time -f %M`:

```
$ /usr/bin/time -f "rss %M KiB" sh -c 'tail -n 1 /tmp/pr/one300m >/dev/null'
rss 2048 KiB        148 ms   (GNU)
$ /usr/bin/time -f "rss %M KiB" sh -c '…-dev tail -n 1 /tmp/pr/one300m >/dev/null'
rss 4352-5376 KiB    81 ms   (us: two blocks of memory, one pass, and faster)
```

Through a **pipe** the same input is the ring's worst case — the answer is one unbroken
line, so both implementations hold it: GNU 310272 KiB / 232 ms, us 311552 KiB / 165 ms.

The chunk-boundary cases (an unterminated last line, and state carried across the core's
128 KiB reads, `crates/gvnix-applet-api/src/input.rs:16`) are covered by
`run::tests::state_carried_across_the_chunk_boundary`,
`run::tests::the_unterminated_last_line_across_chunks`,
`run::tests::a_big_file_operand_is_walked_backwards` (a 9 MB operand, counts of 2 and 5000
lines and 17 bytes), `tests/uutils.rs`'s `stdin_file_backwards_walk` and
`test_pipe_when_*_buffer_size` (run at both 8 KiB and 128 KiB multiples), and the
`no-trailing-nl` and `random-1mib` rows of `tests/gnu-diff.yaml`.

## One error path per GNU function

Which read failures stop the run is not a property of the mode; it is the function the
read is in (`tail.c`, coreutils 9.4):

| the read | the reference | here |
|---|---|---|
| `dump_remainder` | `error (EXIT_FAILURE, errno, _("error reading %s"), …)` (445-446) — the program ends, the remaining operands are never opened | `Abort::IoFatal` → the message, then `run` returns |
| `pipe_lines` (678), `pipe_bytes` (805) | `error (0, …)`, `ok = false`, on to the next operand | `Abort::Io` |
| `start_lines` (890), `start_bytes` (853) | same | `Abort::Io` |
| `file_lines`' probe reads (537, 585) | same | `Abort::Io` |

So `tail -c +1 dir f` stops (the skip is a seek of 0, the first read is
`dump_remainder`'s), `tail -n +1 dir f` stops (the skip of 0 lines returns from
`start_lines` at once, tail.c:879-880, and the read is `dump_remainder`'s again),
`tail -n +2 dir f` goes on (`start_lines`' read), and `tail -n 1 dir f` goes on
(`pipe_lines` — a directory is not a regular file). All five forms are recorded from the
reference container as `tail-err-dir-bytes-plus-stops`, `tail-err-dir-bytes-stops`,
`tail-err-dir-lines-continues`, `tail-err-dir-lines-from-start-stops` and
`tail-err-dir-lines-from-start-2-continues`, and unit-tested in
`run::tests::a_dump_remainder_read_error_ends_the_run`.

**api-0.32 (0.1.1): the records carry the errno.** Both messages are built by
`run.rs::record`, so the table above is also the list of places an errno is attached:
`cannot_open` takes it from the operand's `OperandError` (`AuthFs::open_read` — ENOENT,
EACCES, ENOTDIR, ELOOP, …), and `error_reading` from `Abort::Io` or `Abort::IoFatal` —
EISDIR for a directory operand or a directory on the stage input, EIO/EBADF/EINTR from a
failing read. It ends `r.path(p).io(e)` (`ErrRecordExt`, 04 §8), the same fields
`soft_error` fills; `soft_error`'s own sentence is not GNU's here, which is why the 15
lines stayed in the applet (head's `CONTRACT_REQUEST.md` §2, declined — the errno half was
answered by api-0.32). A record with no `io::Error` behind it — the option loop's
`invalid number of bytes: ‘x’` — keeps both fields unset, and the `warning:` lines are not
records at all (they do not change the status, so `warn` writes text). Routing changes
nothing else: `err_record` sets the status before the router is asked, and `IoFatal` still
returns. Goldens `tail-err-route-enoent`, `-eisdir-errno`, `-route-eacces`,
`-eisdir-fatal-still-stops`, `-usage-has-no-errno`.

One case is file-system dependent in the reference and we follow the one the tests live
on: for `tail -c N dir` (no `+`), `tail_bytes` first tries `lseek (fd, -n_bytes,
SEEK_END)` (1841). That succeeds on a directory on ext4 — the file system both the host
and the container's bind-mounted fixtures use — so the read is `dump_remainder`'s and the
run stops; on the container's own `/etc` (an overlay) it fails, so GNU takes
`pipe_bytes` and the run continues. Measured both, in the container:

```
$ cargo xtask gnu-run tail -- -c 1 /work/d /work/f     # d, f created under /work (ext4)
==> /work/d <==                                        … and nothing about f: it stopped
$ docker run … 'tail -c 1 /etc /nope'                  # /etc is on overlay
==> /etc <==
tail: error reading '/etc': Is a directory
tail: cannot open '/nope' for reading: No such file or directory
```

We seek for any descriptor the reference can seek (`S_ISREG`, and a directory's
`SEEK_CUR`), which is the ext4 answer; the `/etc` shape is the one case where that
differs, and it is unreachable from a test because a fixture directory is never on an
overlay. `tail -c +N dir` is the same everywhere, because that seek is a `SEEK_CUR`.

## Names, quoting, and the order of messages

`-` is called `standard input` in every header and every message about it, as
`tail_file`'s `pretty_name` does; a real operand is named by its bytes, quoted the way GNU
quotes (`'…'` with `$'…'` for a byte that is not printable — the core renders `Value::Bytes`
paths, so a file named `+<0x80>` is reported as `'+'$'\200'`, measured). Headers:
`==> name <==`, a blank line before each but the first, `-q` suppressing them, `-v`
forcing them, present whenever there is more than one operand — decided **before opening
anything**, like `tail.c`, so `tail -v missing` prints the header and then the error.

A header is written only for an operand that opened; `cannot open … for reading` and
`error reading …` are emitted as they happen and the loop continues to the next operand
(`test_no_skip_after_error`, `test_when_argument_file_is_non_existent_unix_socket_address_then_error`).
Every message flushes the output port first (`warn`, `cannot_open`, `error_reading` call
`io.out().flush()` before writing), which is what makes `2>&1` interleaving match the
reference; the golden pipeline suite checks the merged order.

## Known differences from GNU

1. **`-f`, `-F`, `--follow[=…]` and `--max-unchanged-stats` are refused, not implemented.**
   Follow mode is M5 (spec card §2). The refusal is the project's wording, with the
   `Try` line, exit 1:
   `tail: option '-f' is not supported by gvnix yet`. `--retry`, `--pid` and
   `--sleep-interval` *are* parsed and validated (their errors and warnings are the
   reference's, measured) because they are in the spec card's in-scope table; without
   following, GNU only warns about them, and so do we.
2. **A byte ≥ 0x80 inside an option is quoted as U+FFFD, not as the byte.** The reference
   quotes the raw byte, and it walks **bytes**, so a valid UTF-8 non-ASCII option letter
   is reported as its first byte only. Measured with

   ```
   $ python3 -c 'import subprocess as s; print(s.run(["tail", "-\udc80b"], capture_output=True, input=b"x\n").stderr)'
   b"tail: invalid option -- '\\x80'\n…"                      # GNU 9.4, the raw byte 0x80
   $ python3 -c 'import subprocess as s; print(s.run(["target/x86_64-unknown-linux-gnu/release/gvnix-dev", "tail", "-\udc80b"], capture_output=True, input=b"x\n").stderr)'
   b"tail: invalid option -- '\\xef\\xbf\\xbd'\n…"             # us: U+FFFD
   $ printf x | tail $'-\xc3\xa9'; printf x | gvnix-dev tail $'-\xc3\xa9'
   tail: invalid option -- '<0xc3>'                            # GNU: the first byte of é
   tail: invalid option -- '<0xc3><0xa9>'                      # us: the whole character
   ```

   (`cargo xtask gnu-run` refuses an argument that is not UTF-8, which is why the raw-byte
   form is shown through python.) Our message is produced before `args::scan` sees the
   argument, by the core's clap fallback (`crates/gvnix-applet-api/src/registry.rs:90-103`,
   `clap_message`), whose context value is a `String`, so the byte arrives already
   replaced. The status, the single message and the `Try` line match; only the quoted byte
   differs. A non-UTF-8 **operand name** is *not* affected — paths go through
   `Value::Bytes` and are quoted exactly: `tail $'+\x80'` reports
   `cannot open '+'$'\200' for reading`, as GNU does (measured). The applet cannot fix
   this; `CONTRACT_REQUEST.md` §3 asks the core to. It is also why
   `test_obsolete_encoding_unix` asserts the shape it can see (see `UPSTREAM.md`).
3. **A character device with no end is read to no end.** `tail -c 1 /dev/zero` does not
   terminate, for us and for the reference alike (measured:
   `timeout 3 tail -c 1 /dev/zero` → exit 124). It is upstream's test
   `test_dev_zero` that terminates, by seeking a character device; excluded in
   `UPSTREAM.md`.
4. **`--help` and `--version` text is gvnix's**, not GNU's bytes: `command()` renders the
   layout, and the version line and "Written to match GNU coreutils 9.4" are the project's.
   Every in-scope option is listed, as G11 asks. What *is* the reference's, and pinned:
   the exit status, the empty stderr, and where in the argument order help/version wins
   over a bad value — `tail-err-help-ends-options`, `tail-err-error-before-help`,
   `tail-err-version-ends-options` (same convention as `head`'s and `dirname`'s).
5. **A closed standard descriptor reads as empty / writes nowhere.** Measured:
   `tail -n 1 <&-` → GNU exit 1, `cannot fstat 'standard input': Bad file descriptor`
   then `tail: -: Bad file descriptor`; we exit 0 with no output. `tail -n 1 f >&-` →
   GNU exit 1, `write error: Bad file descriptor`; we exit 0. Rust's runtime reopens
   closed fds 0–2 on `/dev/null` before `main`, so neither the runner nor an applet can
   see that the descriptor was closed. This is the core-wide deviation recorded in
   `head`'s notes (approved there, docs/CHANGELOG.md api-0.14); `tail` inherits it, and
   `tail … 2>&-` behaves like GNU's (exit 0, output written).
6. **No code snippets in diagnostics.** uutils 0.12 can underline the offending part of a
   size behind its `feat_diagnostics` feature; GNU 9.4 prints one plain line, so that is
   what we print (`tail-err-invalid-count`, `test_plain_message_when_stderr_is_a_pipe`),
   and `test_snippet_points_at_the_unknown_unit` is excluded for that reason.
7. **Closed in 0.2.1 (api-0.80): the order in which an unknown option and a bad
   value are reported** was the project-wide deviation — the core's usage check ran
   before the applet's option loop, so `tail --pid=x -x` reported `-x` where the
   reference reports the value first. `OPTIONS_IN_ORDER` (see
   "In-loop and post-loop checks", above) removed the difference: `tail -n x -c`,
   `tail --pid=x -x` and every vector of `tests/tools/order-diff.sh` answer the
   reference's message now, and the fuzzer's "getopt-order" class is gone for
   `tail` (`head`'s round did the same there).
8. **`---presume-input-pipe` and `---disable-inotify` are accepted and do nothing**; they
   are GNU's undocumented hooks for choosing its own reading algorithm (`tail_lines`
   1899-1913, `tail_bytes` 1837-1843 take the pipe path for a regular file when given);
   for this applet both shapes produce the same bytes and the same memory, so the flag
   parses and is ignored. The *bare* spellings `--presume-input-pipe` and `--disable-inotify` are
   refused, as `tail.c`'s `long_options` (lines 239-242, names that literally begin with
   `-`) requires — golden `tail-err-bare-hidden-hook`, `tail-presume-input-pipe`,
   `tail-disable-inotify`.

Nothing else in the in-scope behaviour differs: the 111-vector differential matrix of
`tests/gnu-diff.yaml` (1776 cases: every in-scope flag form, the long forms with `=` and
with a separate value, abbreviations, the obsolete forms with each trailing letter, both
`-` operands repeated, counts past the end of the input, the option-loop errors — over
eight input corpora including a 1 MiB random file, NUL bytes, invalid UTF-8 and CRLF, each
as stdin and as a FILE operand) is identical to the pinned container in stdout,
normalized stderr and exit status; so are the 198 hand-written golden cases
(89 text, 68 errors — the 34 `tail-order-*` cases of 0.2.1 included — 21 pipeline,
20 structured; all run, the text and pipeline suites a second time through the
rows path), the 204-vector order differential of `tests/tools/order-diff.sh`
(host GNU 9.4, a refused value against each getopt error in four placements),
the 146 `xtask`-generated edge cases, and 600 s of `cargo-fuzz` over both
targets found nothing.

## Deliberate deviations (approved, with the place that approved them)

- **The usage-check order** (Known differences 7): approved project-wide in `head`'s review
  round 1 and recorded in `applets/head/NOTES.md`; the reviewer's fuzzer counts that class
  separately.
- **A closed standard descriptor** (Known differences 5): core-wide, approved in `head`'s
  review and recorded in docs/CHANGELOG.md (api-0.14).
- **`--help`/`--version` text is gvnix's** (Known differences 4), and **no diagnostic code
  snippets** (Known differences 6): the same conventions `head`, `dirname` and the rest of
  the applets use, approved in those reviews.
- **A non-UTF-8 option byte is quoted as U+FFFD** (Known differences 2): ruled "not in M2"
  by `tail`'s first review round; recorded in docs/CHANGELOG.md under api-0.19.
- **A directory operand with `-c N` stops the run** (was Known differences 2; approved as
  *deviation 1* by the second review round). `tail_bytes` chooses between its seek path and
  `pipe_bytes` by whether `lseek (fd, -n_bytes, SEEK_END)` works (tail.c:1839-1841), and
  whether it works is a property of the file system: on ext4 — the host, and the container's
  bind-mounted fixtures where the goldens and the gate run — it succeeds, the read of the
  directory fails with `EISDIR` inside `dump_remainder`, and the run ends there. On the
  container's own overlay (`/etc`) the seek fails, GNU takes `pipe_bytes`, and the run goes
  on to the next operand. We follow the first, pinned by `tail-err-dir-bytes-stops`. The
  two reference answers, from the container:

  ```
  $ cargo xtask gnu-run tail -- -c 10 /etc /nope        # overlay: goes on
  tail: error reading '/etc': Is a directory
  tail: cannot open '/nope' for reading: No such file or directory      [exit 1]
  $ cargo xtask gnu-run tail -- -c +1 /etc /nope        # SEEK_CUR: stops, everywhere
  ==> /etc <==
  tail: error reading '/etc': Is a directory                             [exit 1]
  ```

  `-c +N dir` is the second shape on every file system (that seek is `SEEK_CUR`), and any
  `-n … dir` is `pipe_lines`/`start_lines` everywhere; those three are also goldens.
- **`tail-2` is recorded in the standalone form the runner can express** (accepted as it is
  by the second review round: a pipeline form for the benchmark runner is not M2 work). The
  spec card writes it as `cat numbers-1e6 | tail -n 100000`; 05 §G10 runs benchmarks
  standalone and `xtask/src/tools.rs` cannot build a shell pipe, so `benches/bench.yaml`
  measures `tail -n 100000` with the corpus as `stdin:` — a regular file on both sides —
  and says so in a comment. The pipe shape is measured by hand instead, container and host,
  and we are **faster** there: 3.7-3.8 ms against GNU's 5.8 ms, because the ring drops
  whole chunks while `pipe_lines` copies every line — which is also why the ring was not
  turned into per-line buffers. The standalone form measures 1.03 ms against GNU's 1.16
  (×0.89).

## Rulings from the first review round, and what they changed

| the ruling | what changed here |
|---|---|
| Q1: the floor is not the cause; take CONTRACT_REQUEST §1 (api-0.19: `unread` seeks an operand too) | `run::one` now picks the reference's two paths and no others: every regular file, operand or stage input, is walked backwards through `skip_sized` + `unread` like `file_lines`/`tail_bytes`; non-seekable inputs keep the ring. `tail -c +K` seeks. Measured: `tail -n 10 F` = `tail -n 10 /dev/null` = the applet's floor, and the review's 1c target (within ~50 µs of `tail -c 10 < F`) is met on the host and in the container ("Measured" above). |
| delete the second-open path | `reopen_bytes`, `reopen_lines`, `reopen_from`, `Skip`, `count_lines`, `Count` and `HELD_MAX` are gone, with the `CONTRACT_REQUEST.md` §2 text and the UPSTREAM.md rows that described them. |
| make the walk cheap | the block is `BUFSIZ` (8 KiB) like `file_lines`, the block is scanned where it lies (`memrchr` backwards, stopping at the wanted count), nothing is allocated per block, and the copies ask for no more than what is left, as `dump_remainder (…, end_pos - X)` does. The first version used the core's 128 KiB read, a `Vec` copy per block and a `Vec` of every line start in the block (~18 000 entries, an mmap per block): 1.92 ms for `tail -n 10 F`, against 0.85 ms then and 0.60 ms with api-0.20's build. |
| add `tail-c-big` | added to `benches/bench.yaml`; passes at ×0.95 (it was ×1.01-×1.39 with the dynamic build). |
| `from_start` is sticky (tail.c:2155-2167) | `Scan::from_start`, as the reference's flag; unit test `args::tests::from_start_is_sticky`, nine matrix rows, and the reviewer's fuzzer now reports 0 in the `sticky-from-start` class for all ten of its runs. |
| a read error inside `dump_remainder` is fatal | `Abort::IoFatal`, chosen per GNU function and documented in "One error path per GNU function"; five rows recorded from the container (`tail-err-dir-*`) and one unit test. |
| Q2 (U+FFFD) not in M2; Q5 yes (parse and validate `--pid`, `-s`, `--retry`); Q6 match GNU (`+c`, `+l`) | recorded as known differences / kept as they were, with the citations. |
| the getopt order is approved | moved from "open questions" to Known differences 7, citing `head`'s review. |

## Rulings from the second review round

| the ruling | what changed here |
|---|---|
| **Q1: "you were right this round"** — the rest was the core's process start, fixed in api-0.20 (static, non-PIE release build; main `dfcf3aa`) | merged `api-0.20`; no applet change. The three benchmarks now pass in the gate's own run at ×1.09 / ×0.95 / ×0.89, and at ×1.13 / ×0.85 / ×0.93-1.0 by 200-run means. The measurements that led to it stay, in "What the numbers looked like before api-0.20"; Q1 below is rewritten as answered, and "nothing in `tail` closes it", the floor argument and the run-count request are dropped as asked. |
| **Q2: approved deviation 1** — keep the ext4 answer | moved from Known differences to the section above with tail.c:1839-1841 and the two container rows. No code change: `tail-err-dir-bytes-stops` already pins it. |
| **Q3: accepted as it is** — no pipeline form for the bench runner in M2 | recorded above, with the hand measurement of the pipe shape kept. |
| the release binary G10 measures is now `target/x86_64-unknown-linux-gnu/release/gvnix-dev` | the paths in the timing and `strace` records here updated; my own measurements re-run with that binary. |

## Questions raised for review, and how they were answered

**Q1. `tail-1` — answered by the second review round: the residual was the core's process
start, and api-0.20 removed it.** The finding came from the measurements in
"What the numbers looked like before api-0.20": at api-0.19 our wall time for this
benchmark was 0.80-0.85 ms whatever the input — the 6.9 MB file and `/dev/null` measured the
same — and it equalled `wc`'s and `head`'s with the same binary, while the user/system
split said the difference was all in the kernel. The core then built the release binary the
way docs/02 says it ships (static, non-PIE, no loader, no 10,190 relocations), which took
212-266 µs of system time out of every run and left our user time untouched. At this tip:
`tail-1` ×1.09 in the gate, ×1.13 by 200-run means; `tail-c-big` ×0.95 and `tail-2` ×0.89,
i.e. faster than the reference, because the walk reads one 8 KiB block and the ring drops
whole chunks. No threshold, benchmark, test or recorded expectation was changed to get
there, and the run count stayed at ten.

**Q2. A directory operand with `-c N`: approved as deliberate deviation 1** — the answer and
its two reference cases are in "Deliberate deviations" above.

**Q3. `tail-2`'s standalone form: accepted** — recorded, with the hand measurement of the
pipe shape, in "Deliberate deviations" above.

## Following (M5): the loop is `tail.c`'s structure, not upstream's

Spec card §7.1 names the reference functions and the port keeps their shape, because the
messages, their order and what changes the exit status all fall out of the structure:

| reference | here |
|---|---|
| `struct File_spec` (tail.c:114-133) | `run::Spec` — name, pretty name, descriptor, `offset`, `tailable`, `ignore`, `errnum`, plus what following needs to notice a change (`dev`, `ino`, `size`, `mtime`) |
| `tail_forever` (1122-1291) and `tail_forever_inotify` (1431-1806) | `run::follow` — one iteration = one wait, then one pass over the specs; the two reference loops differ only in how they wait and in the messages that follow from that, so the wait is a parameter (see the next section) |
| `recheck` (946-1073) | `run::recheck` — a name followed by name: `stat`, compare `dev`/`ino`/`mtime` with the ones recorded at open, re-open if the name moved, say `has become inaccessible` / `has appeared` / `has been replaced` / `has become accessible` |
| `check_fspec` (1380-1424) | inside `run::follow`'s round: `stat` the name, and if the file is gone or replaced, hand it to `recheck` |
| `ignore_fifo_and_pipe` (2262, called at 2395) | `args::apply_follow` + `run::follow`: `-f` on a pipe or FIFO *stage input* is dropped, so the run reads its last part and ends, exit 0 |
| `dump_remainder` (430-459) | `run::drain_new` — `want_header` is answered at the first non-empty read (451-454), and the file must differ from the last one written to (`last` 1130/1238, `prev_fspec` 1548) |
| `write_header`'s `static first_file` (402-407) | `run::Headers` — the "blank line between files" state is one object shared by the first pass and the loop |
| the warnings (2237-2254) | `args` + `run`: all four warnings, with the same conditions |

`run::one` (the first `-n N` pass, ring buffer or backward read) was retargeted from
`Operand` to `Spec` and does not know whether it is being followed — §7.1 point 6 asked
for one reading path, and this is the same one M2-M4 shipped.

## Following: when there is a kernel watch, and when the port polls

The reference decides once, before the loop: `tail.c:2444-2450` sets `disable_inotify`
when any input is a tailable standard input, a remote file, a symlink, something that is
not a regular file or FIFO, or when following by descriptor with a name that did not open;
and `inotify_init` at 2453 failing prints `inotify cannot be used, reverting to polling`
(2468) and polls. Measured against GNU 9.4, that means:

- `tail -f existing.log`, `tail -F existing.log`, `-f a.log b.log` → inotify (the messages
  arrive as soon as the file changes);
- `tail -F missing.log` → **polls**: there is nothing to watch, so the "has appeared"
  notice comes at the `-s` interval, not instantly (`tail-F-missing-then-appears` records
  both sides of that);
- `tail -f -`, or a following run whose only input is the stage input → polls
  (`ignore_fifo_and_pipe` may also drop the following entirely);
- `---disable-inotify` (the reference's own hidden test flag, tail.c:239) → polls.

So `run::follow` asks for `ctx.watcher()` only in the first case, watches
`WatchOn::File` for each open operand and, for `-F`, `WatchOn::Dir` on the parent
directory (the name may be created), and waits in steps of at most 200 ms. Anywhere else
it is `ctx.sleep(interval)` at the `-s` interval (default 1 s, exactly like
`sleep_interval`'s initialiser). A watch event is only a wake-up: after every wait the code
re-reads and re-`stat`s, because inotify can coalesce, and the reference's `struct
select_pipe`/`rd_flag` trick has no counterparty in this contract.

`--pid` is checked once per `-s` seconds, not once per round: the reference's inotify
loop bounds its `poll` by that interval for exactly this reason (`tail.c:1585-1587,
1608-1625`). `ctx.pid_alive` (api-0.39) says `None` where the platform cannot tell, which
is where GNU prints `warning: --pid=PID is not supported on this system` and stops
honouring `--pid` (`tail.c:2250-2254`).

## Following: reading what is new is a seek

An `Input` over a descriptor latches its end of stream: once a read returns 0,
`next_unit` keeps saying `Eof`, and the only thing that clears it is a seek
(`crates/gvnix-applet-api/src/input.rs`, `Input::unread`, taken in api-0.19 for M2). So
after each wait, `drain_new` does `unread(0)` on a regular file whose name still stands
for the same inode — that rewinds the latch to `offset`, which is where the last byte we
printed is, and the read continues from there through the fresh `ChunkIter`. For a pipe, a
device, the stage input, or a name that has moved to a different inode, the descriptor is
kept and read directly: seeking there would be wrong (`ESPIPE`, or would skip data).
Nothing in the loop holds more than one `READ_SIZE` chunk, so memory does not grow with
the file: measured with a release build and 141 MiB appended while following,
`VmHWM` is 5260 KiB for `gvnix tail -f` against 2164 KiB for GNU `tail -f` (both flat in
the file size; the difference is the statically linked runtime, not the reading).

## Following: headers, and what does not change the exit status

Two rules that are easy to get wrong and both come from the reference:

* a header is printed **at the first byte of output** for that file, not at the start of
  a round: `dump_remainder` keeps a `want_header` flag and calls `write_header` inside the
  read loop, after a non-empty read (tail.c:451-454);
* with several files, a header is printed only when the file being written to differs from
  the last one written to: `last = n_files - 1` (`tail_forever`, tail.c:1130) and
  `prev_fspec = &(f[n_files - 1])` (`tail_forever_inotify`, 1548) both start at the *last*
  file, so the first file that produces bytes needs no header and a later one does.
  `run::Headers` carries that state across the first pass and the loop, together with the
  `static first_file` blank-line rule (402-407).

`note()` prints a follow diagnostic that GNU emits with `error (0, …)` — truncation,
rotation, `no files remaining` in the polling loop, `cannot follow end of this type of
file`, the warnings — and leaves the status alone. `record()` (M2, with the errno of
0.1.1) is only for the I/O errors that GNU reports with `error (EXIT_FAILURE, …)`. Getting
this split wrong shows up as `tail -F` exiting 1 after a normal rotation.

One detail: `f->ignore = ! reopen_inaccessible_files` (tail.c:2007) means **`--retry`
alone** keeps an untailable name (a directory) on the list, even with
`--follow=descriptor`; the name is dropped later, by `recheck`. Fixed in
`736ff9f` after a side-by-side run against GNU.

## Following: what ends the run, and the SIGINT detail

The loop ends on: `ctx.cancelled()`, `io.out().reader_gone()` (api-0.38 —
`tail -f log | head -1` ends, pinned by `tail-follow-early-close` and
`tail-follow-quiet-then-close`), `--pid` (exit 0 after one final read, as
`tail_forever_inotify`'s `ok_to_exit` path does), or nothing being live any more
(`no files remaining`, exit 1 where the reference uses inotify — `error (EXIT_FAILURE, 0,
…)` at tail.c:1596-1599 — and, where it polls, the message is `error (0, …)` at 1264 and
the status comes from the open failure instead).

Measuring this from a shell script is a trap: a non-interactive bash gives background jobs
`SIG_IGN` for SIGINT, so `kill -INT $pid` on a following run does nothing at all and the
process looks unkillable. The golden harness's `signal:` step sends SIGINT with
`libc::kill` from Rust (`xtask/src/exec.rs:258-264`) and reads the status with
`wait4`; a `code:` of 130 there is the *signal death* (128+2), not our cooperative path —
worth knowing before citing 130 as evidence of cancellation handling. Use SIGTERM in shell
scripts, or the deterministic `--pid=` form for documentation examples.

## Following: test timing, and why these are golden cases

Every follow assertion needs a file that changes while a run is alive. Upstream does that
with sleeps against its own watcher; a unit test of the same thing against a real clock is
flaky on a loaded machine, and the contract's own answer is the golden suite's `during:`
steps (06 §4), which the harness applies to GNU in the reference container too — so the
expected text is GNU's, produced by the same schedule. The six text cases
(`tail-follow-append`, `-two-files`, `-truncate`, `tail-F-rotate`,
`tail-F-missing-then-appears`, `tail-follow-pid`) use 600-900 ms steps and never assert
anything within 200 ms of a change, which is our wait step and GNU's `sleep_interval`.

The unit tests in `run.rs` are only for the parts that are *not* timing: the option and
`Settings` decisions (`following_a_pipe_stdin_is_ignored`,
`follow_by_name_needs_a_name`, `following_a_name_that_is_not_there_gives_up`,
`a_directory_is_not_a_followable_type`, `follow_ends_when_the_pid_is_gone`), and one
growing-file case driven from inside the process (`follow_reads_appends_then_a_truncation`)
with the waits bounded by a child process. That test needed a real lesson in
`--pid`: a child that has exited but has not been waited for is a **zombie**, and
`kill(pid, 0)` — what `pid_alive` uses — says a zombie is alive. The test reaps the child
on its own thread.

The structured cases (`tail-follow-sql`, `tail-F-jsonl-records`, `tail-F-msgpack-rotate`,
`tail-follow-order-by-refused`) end with `signal:` because of the core limitation written
up as `CONTRACT_REQUEST.md` §4 (a rows/records consumer sees nothing until the producing
stage ends); their expected text is the real output of those runs and does not change when
§4 is taken — only the moment the rows appear.

## Following: differences from GNU that remain

* A FIFO *operand* whose last writer closed is not re-opened by `-F`; the reference keeps
  reading its descriptor and only `recheck` (946) re-opens a name it has lost. Ours notices the
  end of the stream and waits for a watch event. In practice: the same bytes, one round
  later.
* `-f` on a character device or a terminal as the stage input is not followed. GNU follows
  a terminal (`tail -f /dev/tty`); `ignore_fifo_and_pipe` only excludes FIFOs and pipes,
  but our stage input is opened through the core's `Input`, which does not offer a
  seekable terminal read.
* A truncation *and* refill inside one wait round is detected by size (`st_size < offset`
  → `f: file truncated`, then read from 0) — GNU's own comment says the check "is only a
  heuristic" for exactly this case (tail.c:1222, 1398). If the file is refilled to *more*
  bytes than before within one round, both implementations print the new content without
  the truncation notice.
* A rows/records consumer after a following stage waits for the run to end
  (`CONTRACT_REQUEST.md` §4).

## Questions for the follow review (M5)

1. **Truncation detection.** I use `tail.c`'s own test (`st_size < pos` → `f: file
   truncated`), which it calls "only a heuristic" (1222, 1398): a truncate-and-refill
   inside one round of ours is not noticed by either implementation, but if the reference's
   round happens to land in the empty window it *is* noticed there and not here — so a
   side-by-side script can differ in whether the notice appears. A stronger test (compare
   `mtime`/`ctime`, or take the inotify `IN_MODIFY` sequence as a hint) would remove that
   nondeterminism, but it would not be the reference's. Keep as is?
2. **`no files remaining` and the exit status.** Where the reference uses a kernel watch,
   the message is `error (EXIT_FAILURE, 0, …)` (1596-1599) → exit 1; where it polls, it is
   `error (0, 0, …)` (1264) and the 1 comes from the earlier failed open. I reproduce both,
   which means the exit status of "everything went away" depends on whether a watch was
   available. That is GNU's behaviour, but it is a strange one to have inherited, and it is
   the sort of thing worth an explicit ruling rather than a diff line.
3. **A terminal or character device as the stage input.** Not followed (see
   "Differences from GNU that remain"): GNU follows `/dev/tty`. Following it would mean
   reading the stage input repeatedly, which the core's `Input` does not support for a
   descriptor that has already reported EOF and cannot be rewound. Ask the core for a
   re-read of a non-seekable stage input, or accept the difference?
4. **A bounded in-process run.** `testing::run` builds its own `RunCtx` with a fresh
   cancellation flag (`crates/gvnix-applet-api/src/testing.rs:70-77`), so no test or fuzz
   target can stop a stage that does not end by itself; `fuzz_args` has to skip following
   vectors for that reason. A harness variant that takes a deadline, or exposes the flag,
   would let the follow loop be fuzzed for real. I did not write this up as a contract
   request because the golden suite covers the behaviour; if the reviewer wants it fuzzed,
   that is the ask.

5. **G10's `tail-1` row at this tip is the machine's and the core's, not the applet's —
   measured seven times, the same reason each time.** The rule is `max_ratio_wall: 1.5`
   (`benches/bench.yaml`, 05 §G10); what the runs answer:

   | run | what it was | `tail-1` wall (us / GNU) | result |
   |---|---|---|---|
   | hub CI `applet/tail @ b7af33de…`, 06:58→07:07 (530 s) | the round's first push | 0.79 ms / 0.50 ms | **FAIL ×1.56** (G11/G12 NOT RUN) |
   | hub CI `applet/tail @ 0f297ff7…`, 08:01→08:10 (528 s) | the docs commit of the same code | 0.78 ms / **0.88 ms** | **PASS ×0.89** |
   | hub CI `applet/tail @ 0b50287e…`, 08:18→08:27 (529 s) | the PR-table commit | 0.80 ms / 0.52 ms | **FAIL ×1.55** |
   | hub CI `applet/tail @ 0b50287e…` again, a CI retry, 08:36→08:44 (593 s) | a re-measure of that tip | 0.79 ms / 0.50 ms | **FAIL ×1.56** |
   | hub CI `applet/tail @ a9526e38…`, 09:41→09:49 (524 s) | the item's own commit, pushed | 0.88 ms / 0.51 ms | **FAIL ×1.75** |
   | hub CI `applet/tail @ ec4a54d1…`, 10:19→10:27 (526 s) | the commit adding this row | 0.95 ms / 0.58 ms | **FAIL ×1.63** |
   | `cargo xtask gate tail --only G10` in this worktree, 08:33→08:36, pinned to gate slot #2 (CPUs 21-25) | one local gate, the only G an agent may run alone | 0.91 ms / 0.59 ms | **FAIL ×1.53** |

   Our side moves between 0.78 and 0.95 ms across those seven runs of one binary; GNU's moves
   between 0.50 and 0.88 ms — the ratio is decided by the second number. RSS is 6656 KiB in
   every one of them, where the 0.1.1 and 0.2.0 records in this file say 5120 KiB, and the
   hub's runs of other applets at the same minute read the same floor: `applet/mv @ cd0fee5d`
   (green, 06:54) `mv-skip-1: wall 0.79 ms`, RSS 6400 KiB, and `applet/fold @ 1a0f51d6`, RSS
   6656 KiB. So 0.78-0.91 ms and 6.4-6.6 MiB are the *current* release build's start-up
   footprint, shared by every applet, not something this round moves: `parse()` gains one
   boolean test per run (`scan(…, c.options_cut)`, the `!c.options_cut &&` guard), `run()`
   nothing, and no benchmark path prints an error.
   Where the applet's own work is: with the release binary pinned to the same CPUs, 200 runs
   of `gvnix tail -n 10 f` (a 6.9 MB, 1e6-line corpus) and of `gvnix tail --version` measure
   the same — 1.695 ms vs 1.844 ms, both inside one `taskset` fork's cost — as do `gvnix cat
   --version` (1.531 ms) and GNU's two (`/usr/bin/tail --version` 1.302 ms, `tail -n 10 f`
   1.348 ms); reading 1e6 lines from the end is under the noise of starting a process
   (`target/scratch/g10-where.sh`, removed after this record; the outputs are identical).
   Ask: is the fix the core's start-up and footprint (the same shape the 0.1.1 section of
   PR.md records for RSS 5120 → 6656 KiB), or the ×1.5 ratio on a 0.5 ms baseline in
   05 §G10? Neither is applet code, and this round changed no threshold, test or limit;
   the branch is red at G10 until a run measures this row under the limit.
