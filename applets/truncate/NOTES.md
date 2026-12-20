# `truncate` notes

Every message, exit status and side effect written down here was read off the pinned
reference image (`cargo xtask gnu-run truncate -- …`, GNU coreutils 9.4, measured
2026-12-03). Where `src/truncate.c` is quoted by line it only explains a rule the
measurement already showed; no claim here rests on the C alone.

## Known differences from GNU

One, in behaviour: the length of a `-r` reference that is a **directory**. See "What a `-r`
reference's length is" for the measurements, the reason and the request. Everything else the
reference was asked to do is matched line for line by the golden suites and the unit tests.

Two things a reader could mistake for differences but that are not:

* `--help` and `--version` print gvnix's own text (04 §2), not GNU's usage block. The option
  *set* they describe is GNU's, and `-h`/`-?` are invalid options in both programs —
  measured `truncate -h f` is `invalid option -- 'h'` in the reference, which is what
  `args::command` produces too (GNU's optstring is `"cors:"`).
* A cancelled run answers 130 with `Status::cancelled()` (the gvnix convention) and leaves the
  operands it had not reached alone; GNU has no cancellation flag to consult. Unit test
  `a_cancelled_run_leaves_the_rest_of_the_operands`.

## Exit status

`truncate` has no exit-2 path. Every diagnostic the reference can produce — its own usage
errors, glibc's `invalid option -- 'Q'` and `unrecognized option`, `Invalid number: …`,
`division by zero`, and the per-file `cannot open` / `cannot stat` / `failed to truncate` /
`overflow …` lines — comes from `error (EXIT_FAILURE, 0, …)` or `usage (EXIT_FAILURE)`, so
the status is **1**. Measured for each of the twelve usage errors and each runtime error in
the golden suites.

What separates the usage errors from the rest is the second line: they are followed by
`Try 'truncate --help' for more information.`, and the value and file errors are not. The
port says which with `UsageError::new` (hint true) and `UsageError::fatal` (no hint), and
per-file failures go out as `ErrRecord`s so `errno` and `code` survive into `--jsonl`
(04 §8).

## Sizes wider than a word

`truncate.c` reads the number with `xstrtoimax`, so a magnitude above `INTMAX_MAX` is
refused in the option loop — `Invalid number: ‘9223372036854775808’: Value too large for
defined data type` (measured, and the same for `-9223372036854775809` and `+9223372036854775808`)
— while the *computed* length is a `uintmax_t` compared against what a file length can be:

* `-s 9223372036854775807` on a 5-byte file is passed to `ftruncate`, which answers
  `failed to truncate 'f' at 9223372036854775807 bytes: File too large`, exit 1.
* `-s +9223372036854775807` on the same file never reaches `ftruncate`:
  `overflow extending size of file 'f'`, exit 1, the file still 5 bytes. With two operands
  the line is printed twice and both files are left alone, so it is a per-file answer and the
  run goes on.
* The same `+MAX` on a name this run *creates* is the first case, not the second, because the
  new file's length is 0 and `0 + MAX` is still a length (measured: `nope` left empty, `EFBIG`).
* `-s -9223372036854775808` (the greatest magnitude the parser accepts with a sign) reduces
  any file to 0 and exits 0.

`upstream::truncate::Mode::to_size` does the arithmetic in `u128` and returns
`CalcError::Overflow` exactly where GNU prints `overflow extending size of file`, so the
number in `failed to truncate … at N bytes` is the number GNU would print.

## `-o`, block sizes, and where each error is noticed

`-o` scales the *magnitude* of the `-s` value by `st_blksize` of the operand — the block size
of the file system, not the number of blocks the file occupies (measured: `-o -s 2` on the
reference image's ext4 gives 8192 with `st_blksize` 4096, for a file of any length; the
fallback when the metadata carries no block size is 512, `run::sane_blksize`, unit-tested
with a hand-built `FileMeta`).

Order of events, all measured:

1. The `-s` value is read and validated in the option loop; `division by zero` (`-s %0`,
   `-s /0`) is answered *there*, before any file is stat'ed or opened — even
   `-r nosuchfile -s /0 f` reports `division by zero` and says nothing about the reference.
2. `multiple relative modifiers specified` (`-s <+1`, `-s /-2`) is also an option-loop
   answer, but with the Try line.
3. The reference of `-r` is stat'ed once, before the first operand. A failed stat ends the
   whole run (`cannot stat 'nofile': No such file or directory`, exit 1) — `-c` does not
   silence it, and neither does a `-s` that could have supplied the length on its own.
4. Each operand is opened (created unless `-c`), *then* its `-o` block count is multiplied:
   `truncate -o -s 9223372036854775807 newf` leaves an empty `newf` behind and reports
   `overflow in 9223372036854775807 * 4096 byte blocks for file 'newf'`; with `-c` nothing is
   created and the same line is printed for an existing name. `-o` without `-s` is a usage
   error (`‘--io-blocks’ was specified but ‘--size’ was not`) after the loop, and it comes
   after the `either --size or --reference` check: `truncate -o f` reports the latter.
5. A base length for a relative `-s` is the reference's length when `-r` was given, and the
   operand's own length otherwise (measured with a 9-byte reference and a 5-byte operand:
   `-r ref -o -s +1 f` gives 4105, not 4101).

## What a `-r` reference's length is

`truncate.c` measures the reference two ways, and the second one is a conversation with the
file system. All of this is measured, in the reference image (9.4) and on the host's 8.32,
which agree everywhere it was checked:

| Reference | How the reference gets its length | `truncate -r RFILE f`, `f` 5 bytes |
|---|---|---|
| regular file | `stat`, and the name is **not opened** | sized to the reference's bytes |
| regular file, mode `000` | the same (`stat` needs no permission) | sized, exit 0 |
| `/dev/null`, `/dev/zero`, `/dev/full` | `open` + `lseek(fd, 0, SEEK_END)`, which is `0` | emptied, exit 0 |
| socket | the `open` answers `ENXIO` | `cannot get the size of 'sock': No such device or address`, 1 |
| FIFO | the `open` waits for a writer | the run blocks (killed at the 10 s harness timeout) |
| directory on ext4 | the seek, which the VFS answers with its greatest offset | `failed to truncate 'f' at 9223372036854775807 bytes: File too large`, 1 |
| directory on tmpfs | the seek, which tmpfs refuses (`EINVAL`) | `cannot get the size of 'd': Invalid argument`, 1 |
| directory, mode `000` | the `open` answers `EACCES` | `cannot get the size of 'd': Permission denied`, 1 |

What the port does (`run::reference_len`):

* a regular file's `st_size`, without opening it — the same, including the mode-`000` case;
* a device's `st_size`, which is the `0` GNU's seek finds — the same, by a different route;
* `ENXIO` for a socket and a FIFO, in GNU's own words for the socket (measured, above) and in
  the same frame for the FIFO, where GNU has no answer to compare because it waits forever.
  The core's `open_read` has no `O_NONBLOCK` (04 §4), so the port never reaches a wait; the
  operand side of that gap is handled the same way (`opens_without_blocking`, "FIFOs, sockets,
  and the core's missing `O_NONBLOCK`");
* **a directory's `st_size`, where GNU fails.** That is the divergence. The port has no seek:
  `ReadHandle` is `metadata` and `Read` only, and 04 §4 forbids an applet opening a path with
  `std::fs`. So `truncate -r somedir f` sizes `f` to the directory's own block (4096 on ext4,
  40 on tmpfs) and exits 0, where GNU leaves `f` alone and exits 1. `docs/04-api-request.md`
  asks for the seek; the two golden cases to record with it are named there. Nothing in
  `tests/golden/` pins this either way, because both GNU answers are a fact about the disk the
  case ran on — a recording would be a recording of the CI machine, and a `live` case would be
  a standing red gate. The unit test `a_directory_reference_uses_the_directories_own_block`
  pins the port's answer as this file system's number, so a change here is seen.

## The four post-loop checks, in the order the reference makes them

Measured cell by cell, because the wording differs and only one order fits every case:

| Given | Answer |
|---|---|
| no `-s`, no `-r` (with or without operands, with or without `-o`/`-c`) | `you must specify either ‘--size’ or ‘--reference’` |
| `-r` with an absolute `-s` | `you must specify a relative ‘--size’ with ‘--reference’` (before the missing operand is noticed: `truncate -r ref -s 5` says this, not `missing file operand`) |
| `-o` with no `-s`, `-r` given | `‘--io-blocks’ was specified but ‘--size’ was not` |
| `-s` or `-r` given, no operands | `missing file operand` |

## FIFOs, sockets, and the core's missing `O_NONBLOCK`

GNU opens an operand with `O_NONBLOCK` so that a FIFO with no writer or a socket answers
`ENXIO` at once: `truncate: cannot open 'p' for writing: No such device or address`. The
core's `WriteOpts` (04 §4) has no `O_NONBLOCK` field, and `AuthFs::open_write` would block
the run waiting for a reader — an unbounded wait, which G7 treats as a hang. `run.rs`
therefore stats the name first and refuses `FileKind::Fifo` and `FileKind::Socket` with the
`ENXIO` line itself (`opens_without_blocking`). The two ways into that message are the same
to the user; the difference is visible only if a name becomes a FIFO between the stat and
the open. **For review:** adding `nonblocking` to `WriteOpts` would let the port drop the
pre-stat; it is not in scope for this applet to change 04.

A real FIFO (and a socket) is exercised in `tests/uutils.rs`, where `gvnix_test::AtPath::mkfifo`
can make one; the in-process unit tests only pin the wording.

## Truncation and the special mode bits

`truncate` does not touch modes, but a size change does: measured `4755 → 755`, `2755 → 755`,
`6755 → 755` while `750 → 750` and `644 → 644`. That is the kernel clearing `S_ISUID` and
`S_ISGID` for an unprivileged writer, and the port inherits it from `WriteHandle::set_len` —
unit-tested (`truncation_clears_the_setuid_and_setgid_bits`) so a future core that resized by
some other route is caught.

## What `truncate -s 1G` actually costs (G10, job 170's deep round)

G10's `truncate-1g` row timed `-s 1G` on a fresh copy of the 1 MiB corpus file and read
**x1.97** on CI (3.79 ms gvnix against 1.76 ms GNU, gvnix's measured start-up of 0.340 ms
deducted), while the *same applet on the same run* timed `-s 0` of the same file at **x0.79**
(0.85 ms against 0.68 ms). Two rows, one binary, one file, seconds apart — the only
difference between them is the one `ftruncate` and the length it asks for. So the extra ~2.9
ms was not the applet's: extending a file whose 1 MiB `cp -a` has just written is a request
the kernel answers partly by writing that data out (the tail of the last block has to be
zeroed, which needs the delayed allocation converted), and how much of that work a program
picks up depends on how far behind the machine is, not on the program. Measured here on the
host's ext4, the same three operations, timed around `open`/`fstat`/`ftruncate`/`close` only:
`1 MiB → 1 GiB` 0.097 ms, `0 → 1 GiB` 0.045 ms, `1 MiB → 0` 0.981 ms — and a *loaded* box
multiplies whichever side the kernel happens to be behind on. Two things followed:

* **The row now starts from `empty`** (`{corpus:empty}`), which is the card's own words —
  "`truncate -s 1G` of a **new file** … sparse: no data written". One `ftruncate` of a fresh
  empty inode is a pure metadata update on both sides, which is comparable; the 1 MiB variant
  is kept commented `PENDING` in `benches/bench.yaml` with its numbers, per 06 §9, and goes
  back the day the harness's `--prepare` can leave the copy's data written out.
* **A bare `-s N` no longer `fstat`s the operand** (`needs_open_metadata`). GNU does, and so
  does uutils (through a `stat` of the name), but the call answers two questions only — the
  length a *relative* mode works from, and the block size `-o` counts in — and a bare `-s N`
  asks neither. It is not a behaviour deviation: an `fstat` of a descriptor the open just
  returned cannot fail with anything the open would not have reported as `cannot open …`, and
  the differential (290 rows) and the suites are unchanged by it. It removes one of the four
  remaining syscalls in the timed window of the row.

`run::tests::a_grow_to_one_gibibyte_allocates_no_data` is the regression pin for the card's
"sparse: no data written": a GiB of hole has to stay under 1 MiB of `st_blocks`. An
implementation that grew files by writing NULs would keep every golden and every differential
row green and would take a second and a gigabyte to do it; that test is what notices, so the
benchmark row is not the only thing standing between this applet and a fill-with-zeros "fix".

## Deliberate deviations (approved by Claude)

None. (The missing `fstat` above is an implementation difference with no observable
behaviour, listed under open questions so review can weigh it.)

## Open questions for review

1. `WriteOpts` has no `O_NONBLOCK` (see the FIFO section). The port pre-stats and refuses
   FIFOs and sockets itself; a field on `WriteOpts` would be the cleaner contract.
2. `/dev/null`-style character devices answer `Invalid argument` from `ftruncate` in GNU and
   in the port (`failed to truncate '/dev/null' at 5 bytes: Invalid argument`). If the core
   ever starts refusing device nodes at `open_write`, the message becomes
   `cannot open …` instead of `failed to truncate …`, which is not GNU's; the unit test
   `a_special_file_fails_at_the_truncate` will fail first if that happens.
3. `-c` with a name whose *parent* is missing is silent and exits 0 (measured, and unit
   tested: `c_neither_creates_nor_complains` covers the plain, the missing-parent and the
   `-o` variants). GNU's `-c` skips the open entirely, while the port opens and maps
   `ENOENT` to silence — the same observable answer for every case measured. Worth a second
   look if a permissions case ever separates them.
4. The directory-reference divergence is the port's choice to make once `ReadHandle` can seek;
   until then it is the one behaviour that is not GNU's, and it is *safe* in the sense that no
   file is sized past what a directory reports. Is refusing it outright (an `EINVAL` line,
   GNU's tmpfs answer) better than sizing to `st_size`, GNU's ext4 answer? The port currently
   does the latter because it is the smaller invention.
5. `needs_open_metadata` skips the operand's `fstat` when neither the arithmetic nor `-o`
   needs it, which GNU does not skip. It cannot change an answer for any file the open
   accepted, but it is the one place where the port's *system call sequence* is knowingly
   shorter than the reference's; if review would rather the two matched call for call, the
   `benches/bench.yaml` row is the thing to change instead.
