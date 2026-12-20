# `cksum` notes

Everything measured below was measured, both sides: `cargo xtask gnu-run cksum -- …` in the
pinned coreutils 9.4 image and `cargo xtask gvnix-run cksum -- …` with our binary. The source
readings are GNU coreutils 9.4 `src/cksum.c`, `src/digest.c`, `src/system.h`
(`digest_bsd_sum`, `digest_sysv_sum`) and `src/crc.c`, plus the pinned uutils 0.12.0
`src/uu/cksum/src/cksum.rs`.

## Known differences from GNU

The bulk of the surface matches: 53 `text`, 31 `errors` and 16 `edge` golden cases hold GNU's
own bytes (recorded with `cargo xtask golden cksum --record-from-gnu <id>`, one invocation per
case), `tests/gnu-diff.yaml`'s 100 argument vectors are run over 10 corpus items as stage
input and as operand (2000 comparisons) with identical stdout, normalized stderr and exit
code, and the `pipeline` suite compares whole pipelines with `sh` + GNU live. The two cases
that are not GNU's output are named under "Deliberate deviations".

Job 173 worked through the 57 upstream tests that `cargo xtask uutils-tests cksum` still
listed as unaccounted, and comparing the reference with our binary over their fixtures turned
up five points where they part. None is covered by the 100 argument vectors (they are all
multi-`--length`, `--length=0` or `--check`-parser shapes) and none is ours to fix here: the
rules live in the shared family module, so each is asked for in `CONTRACT_REQUEST.md`. Until
the core answers, no test asserts either side's answer at these points.

1. **`--length=0` is refused for every algorithm but BLAKE2b.** GNU ignores a zero length:
   `cksum --length=0 -a md5 lorem_ipsum.txt` exits 0 with the ordinary MD5 line, and so does
   `-a crc`, `-a sha1` … `-a sm3` (measured; `md5sum --length=0` too, since `cksum` and
   `md5sum` share `digest.c`). Our parser rejects it with
   `--length is only supported with --algorithm=blake2b` before looking at the value.
2. **`--length` is only validated once.** GNU checks each occurrence as it is read, in order,
   so `--length=10 --length=123456 --length=0 --algorithm=blake2b` stops at the first with
   `invalid length: ‘10’` + `length is not a multiple of 8` (exit 1). We keep the last value
   (0, meaning "no length") and exit 0 printing the default BLAKE2b.
3. **A length that does not fit has no errno sentence.** GNU:
   `cksum --length 18446744073709551616 f` →
   `invalid length: ‘18446744073709551616’: Value too large for defined data type`;
   we print the first half. (Values that fit but are not a multiple of 8 already match,
   including the `strtoumax` saturation of `10011111117721172727`.)
4. **`BLAKE2b-16` and `BLAKE2b-32` tags in a checksum file are read.** GNU refuses both —
   even its own `cksum -a blake2b -l 16 f` output does not read back through `--check`:
   `no properly formatted checksum lines found`. We accept them and verify. Every other
   multiple of 8 from 8 to 512 round-trips the same way on both sides (checked length by
   length, `CONTRACT_REQUEST.md` §3).
5. **An unreadable tagged line is blamed on the command's algorithm.** With
   `BLAKE2b (missing-file) = <63 chars>` in a file checked under `-a sm3`, GNU warns
   `CHECKSUMS: 9: improperly formatted BLAKE2b checksum line` (the line's own tag) and we
   warn `… improperly formatted SM3 checksum line`. Upstream's `test_warn` only pins the
   *other* two lines, which is why our port stops short of the algorithm word (see
   `CONTRACT_REQUEST.md` §2).

## Deliberate deviations

1. **`--version` names gvnix.** GNU prints `cksum (GNU coreutils) 9.4`, its copyright and its
   authors; we print `cksum (gvnix 0.1.0)` with the GPL licence line and
   "Written to match GNU coreutils 9.4, from uutils/coreutils." (`src/args.rs::version_text`).
   `date`, `uname`, `sleep`, `echo` and `sha256sum` deviate the same way, and for the same
   reason: we are not that package and must not claim to be. `tests/gnu-diff.yaml` leaves
   `--version` out on purpose; the golden case `cksum-version` (`edge`, `skip_gnu: true`) pins
   our text. Measured both sides: `cargo xtask gnu-run cksum -- --version` and
   `cargo xtask gvnix-run cksum -- --version`.

2. **`--debug` is listed in `--help` and refused at run time.** Spec card §3 puts it out of
   scope for the pilot. GNU prints which CRC implementation it picked and then runs normally —
   in the reference image, `cksum --debug f` says `cksum: using pclmul hardware support` on
   stderr (`src/cksum.c:154`'s three-way choice of `use_pclmul`, `use_bm`, `use_generic`) and
   prints the line as ever. We print
   `cksum: option '--debug' is not supported by gvnix yet` plus the `Try 'cksum --help'` line and
   exit 1: the core's refusal of an unsupported flag (`crates/gvnix-cli/src/dispatch.rs`), the
   shape `cat --debug` gets. The flag stays in `command()` so that G11's "every in-scope option
   must be listed" holds and the option appears in the help text. Golden: `cksum-debug`
   (`edge`, `skip_gnu: true`).

## What is hard here, and where it is

**Nothing in this crate computes a checksum.** `cksum` is the third member of the core's
checksum family (`sha256sum` and `b2sum` are the other two,
`crates/gvnix-applet-api/src/checksum/`), and the difference between the three applets is one
`Program` value:

```rust
pub static PROGRAM: Program = Program {
    name: "cksum",
    family: Family::Cksum,
    command: command,
    usage_error: |msg| usage_error(PROGRAM.name, msg),
    version_text,
};
```

`src/run.rs` is one call to `checksum::run`; `src/lib.rs` delegates `run`, `plan`, `actions`
and `text_formatter` to the module. The seven modules here are arguments, schema, actions,
plan, platform byte handling, and the tests that hold what the arguments mean for this
command. Two things about the module are worth repeating here because `cksum` is where they
matter most: its check mode is `check.c`'s general algorithm-detecting `check.sum` (the
narrower check mode `b2sum` needs is a different `Program`, not a different algorithm), and
`cksum`'s *default* is not a digest at all, so the module's three "old" algorithms
(`Algo::Crc`, `Algo::SysV`, `Algo::Bsd`) exist only for this applet.

The uutils reading agrees with the card: 251 of its 273 `cksum` lines are `hash.rs`, which
0.12.0 has already merged out of `cksum.rs`. The 22 lines unique to it are the algorithm
argmatch and the `--length`-needs-BLAKE2b check, both already in
`checksum/{args,cli}.rs`. So there was nothing to fold, and `UPSTREAM.md` says so per item.

**The one applet-local difference is the schema.** `file, hash, algo, status` are the family's;
`size` is ours (spec card §4 "Extra fields: `size` (U64)"), declared in `src/schema.rs` and
gated by `checksum::present`, which adds it only when the algorithm is one of the three
checksums whose text line is `<SUM> <SIZE> <NAME>`:

| `-a` | the line GNU prints | `size` holds |
|---|---|---|
| `crc` | `1219131554 3 a.txt` | the bytes (3) |
| `sysv` | `294 1 a.txt` | 512-byte blocks |
| `bsd` | `16556     1 a.txt` | 1024-byte blocks |
| any digest | `MD5 (a.txt) = …` | not in the mask at all |

`algo` names the units (`crc`, `sysv`, `bsd`), so a row is self-describing without a sixth
field. This is why the other two applets' schemas and `--help` stay as they are, and why
`gvnix help cksum --schema` lists `size` as present while
`gvnix help cksum --schema --algorithm md5` marks it absent.

**The two old checksums as `Hasher`s** (`crates/gvnix-applet-api/src/checksum/digest.rs`):
`crc` wraps `crc::Crc::<u32>::new(&crc::CRC_32_ISO_HDLC)` — the `crc` crate's slice-by-8, the
same shape as GNU's `src/crc.c` (`crc32_slice8`, with the `word_buf`/`little_to_native` of
`system.h`'s inlined `digest_crc` folded into it) — and `sysv_sum`/`bsd_sum` are translations
of `system.h`'s two inline loops: byte at a time, `b1`/`b2` as `u16` with GNU's wrapping adds,
and `bsd_sum`'s `(c >> 1) + ((c & 1) << 15)` rotation carried across every chunk boundary by a
pending halfword, so an 8 KiB `READ_BUF` boundary cannot change the answer. Their `finish()` is
a 4-byte big-endian array (`(n >> 8) as u8, n as u8` for the 16-bit ones), which is what makes
`--raw` right for them as well: 4 bytes for the CRC, 2 for each of the others. Measured:
`cksum --raw a.txt` is `48aa78a2` (= 1219131554), `cksum -a sysv --raw a.txt` is
`0x01 0x26` (= 294) and `cksum -a bsd --raw a.txt` is `0x40 0xac` (= 16556) — goldens
`cksum-raw-crc`, `cksum-raw-sysv`, `cksum-raw-bsd`. `Hex::text` for these three is the decimal
number, which is why one `Display` serves both the raw bytes and the text line.

**The line shapes.** GNU's `emit_untagged`/`emit_bsd_tagged` (`digest.c:310`, `:264`) are the
module's `standalone`/`bsd_tag` arms. For the three checksums `--tag` changes nothing
(`cksum.c` never reaches `emit_bsd_tagged` for them): golden `cksum-tag-crc` records
`1219131554 3 a.txt` for `cksum -a crc --tag a.txt`, and `cksum --tag -b a.txt` is accepted and
prints the same line (golden `cksum-binary-tag`). For the digests `--untagged` gives the
standalone form, whose mode marker `-b` moves from two spaces to `* ` (goldens
`cksum-untagged`, `cksum-untagged-binary`). The tags are GNU's display names uppercased, and
BLAKE2b's carries the bit length when it is not the whole 512: `cksum-blake2b-length` prints
`BLAKE2b-256 (a.txt) = bddd813c…`, `cksum-blake2b-default` prints `BLAKE2b (a.txt) = ba80a53f…`
of 128 hex digits.

**Check mode** is `checksum::check::run`, GNU's `check.sum`, including: the tag names the
algorithm so `cksum -c` needs no `-a` (`cksum-check`, `cksum-check-sha256-tag`,
`cksum-check-b2-tag`); an untagged list needs `-a` and otherwise answers
`plain.md5: no properly formatted checksum lines found` with status 1
(`cksum-check-untagged-no-a`) — which is also the answer for a list of `cksum`'s own CRC lines
(`cksum-check-crc-list`) and for a tag no digest name of this program knows, `SHA0 (…) =`
(`cksum-check-unknown-algorithm-tag`); the third verdict `FAILED open or read`
(`cksum-check-open`); the `WARNING:` counts, one line each, in GNU's order
(`cksum-check-mixed`); `-w` naming the bad line as `sums.md5: 2: improperly formatted MD5
checksum line` (`cksum-check-warn`) and `--strict` making it end the run with 1 while printing
the same two lines (`cksum-check-strict`); `--status` silent on both streams with exit 1
(`cksum-check-status`); `--quiet` keeping the failures and dropping the `OK` lines
(`cksum-check-quiet`); and `--ignore-missing` printing nothing for a missing file, but
`cksum: sums.md5: no file was verified` and status 1 when *nothing* was verified
(`cksum-check-ignore-missing`) and exiting 0 when something was
(`cksum-check-ignore-missing-mixed`).

One asymmetry is worth remembering because it is easy to "fix" wrongly: `-c -a crc` is refused
*without* the `Try 'cksum --help'` line — `cksum.c`'s `digest_type_argmatch` answers
`--check is not supported with --algorithm={bsd,sysv,crc}` from plain `error_at_line` — while
the option-loop and post-loop problems print that line. Goldens `cksum-check-crc-algorithm`
and `cksum-check-sysv-algorithm` pin the first; `cksum-bad-algorithm`, `cksum-bad-option`,
`cksum-base64-and-raw`, `cksum-zero-check` and `cksum-tag-text` pin the second. All of them
exit 1, which is why `USAGE_EXIT` stays at its default (`src/lib.rs`), and the unit test
`check_with_a_checksum_algorithm_is_refused_in_gnus_words` holds the no-`Try`-line shape
in-process.

Two refusals are *not* refusals, which surprised me enough to pin both: `--base64 -c` and
`--raw -c` are accepted, and the run checks each list line against the digest rendered in that
encoding (`cksum-base64-check`, `cksum-raw-check` — both recorded, both `FAILED open or read`
for a list naming a file that is not there).

**Name escaping.** `checksum::text::needs_escape` is true for `crc` among the checksums and, in
this family, for every algorithm unless `-z`. So a `\` or a newline in a name gets the
`\`-prefixed escaped line for the digests *including* the tagged form — `cksum-escape-backslash`
records `\MD5 (we\\ird) = 900150983cd24fb0d6963f7d28e17f72` and `cksum-escape-newline`
`\MD5 (new\nline) = …` with a literal backslash-n — and never for `sysv`/`bsd`, whose line
prints the name as it is, newline included (`cksum-checksum-name-not-escaped`,
`cksum-checksum-newline-name`). A list line that is escaped names the real file and its verdict
is printed escaped too: `cksum-check-escaped-name` records `\we\\ird: OK`.

## Two shapes of input, and where each is guarded

`-c` reads lines while it reads files. A checksum line is opened, hashed and compared; a huge
line is *not* a checksum line (`split_3` answers "improperly formatted" before the name, the
open or the message are reached), so it cannot cost more than the line. What can cost an
unbounded amount is the *reading* of an operand or of the stage input, and that is fixed:
`digest.rs::READ_BUF`, 8 KiB, one buffer per operand. The `pipeline` suite's
`cksum-bounded-mem`, `cksum-bounded-mem-operand` and `cksum-bounded-mem-check` put 1 GiB
through each of the three paths with a 64 MiB `max_rss_growth` budget, and all three pass.
The 64 MiB single-line `-c` shape that `sha256sum`'s `pipeline` suite pins
(`sha256sum-check-long-line-64mib`) is the same core code and is not repeated here.

## Measured facts that are easy to get wrong

* An empty input is `4294967295 0` — the CRC register's initial value, not `0`
  (`cksum-empty-stdin`). As `bsd` it is `00000     0` and as `sysv` `0 0`, in the two widths
  (`cksum-empty-bsd`, `cksum-empty-sysv`).
* With no operand and the stage input redirected, the line has **no name**: `1219131554 3`
  (`cksum-crc-redirected`). With `-` as an operand it does: `1219131554 3 -`
  (`cksum-crc-dash`). Card pitfall 8.
* `sysv` prints `%lu %lu` (512-byte blocks) and `bsd` `%05u %5u` (1024-byte blocks). For the
  corpus's 1 MiB + 1 byte file: `43696 2049 big.bin` and `22151  1025 big.bin`
  (`cksum-sysv-blocks`, `cksum-bsd-blocks`) — card pitfall 2.
* `-l` with an algorithm that is not BLAKE2b is `--length is only supported with
  --algorithm=blake2b`, no `Try` line, exit 1 (`cksum-length-without-blake2b`, and
  `cksum -a md5 -l 128` answers the same). With BLAKE2b, `-l`'s own three checks come first:
  `invalid length: ‘x’` for a non-number (`cksum-length-not-a-number`), then
  `invalid length: ‘255’` + `length is not a multiple of 8` (`cksum-length-not-multiple-of-8`)
  or `invalid length: ‘1024’` + `maximum digest length for ‘BLAKE2b’ is 512 bits`
  (`cksum-length-too-long`) — two lines each, the value quoted on the first, status 1.
* `--base64` with `--raw` is `--base64 and --raw are mutually exclusive` + the `Try` line
  (`cksum-base64-and-raw`); `--raw` with two operands is
  `the --raw option is not supported with multiple files`, no `Try` line, exit 1
  (`cksum-raw-multiple-files`).
* `-z` with `-c` is `the --zero option is not supported when verifying checksums` + `Try`
  (`cksum-zero-check`); `--tag` with `-t` is `--text mode is only supported with --untagged` +
  `Try` (`cksum-tag-text`).
* `-a` names are matched by GNU's argmatch, which accepts a unique abbreviation and an
  attached value: `-amd5` and `--algorithm=md5` both work (`cksum-md5`'s siblings in
  `tests/gnu-diff.yaml`), `--alg=md5` is `ambiguous`-free and answers as `--algorithm=md5`, and
  `MD5`/`sha0`/`bogus` are `invalid argument ‘…’ for ‘--algorithm’` followed by the 11 names in
  GNU's own order — `bsd`, `sysv`, `crc`, `md5`, `sha1`, `sha224`, `sha256`, `sha384`,
  `sha512`, `blake2b`, `sm3` (`cksum-bad-algorithm`; card pitfall 5).
* A directory is opened and fails on the read: `cksum: dir: Is a directory`, exit 1, and the run
  carries on (`cksum-isdir`). `-c` on a directory as the *list* is `dir: read error`
  (`cksum-list-is-a-directory`), and a list entry naming a directory is
  `d: FAILED open or read` + `d: Is a directory` (`cksum-check-directory-entry`).
* `--` ends the options and a file may be named `-a.txt` (`cksum-name-looks-like-option`).

## Open questions for review

1. **The card's §4 prose contradicts its own "Extra fields" line.** §4's table and the prose
   below it say the schema is `file, hash, algo, status` and that "`size` is *not* in the
   schema … (the b2sum lesson: do not add a field the text line does not carry)", while the same
   section's last line says "Extra fields: `size` (U64) — the byte count, so the
   `1219131554 3` line is fully typed". I implemented `size`, because the line *does* carry it
   and a row that dropped it would make `gvnix cksum --emit jsonl` and
   `gvnix cksum -a md5 --emit jsonl` indistinguishable except by `algo`. If the prose is what was
   meant, say so: dropping it is one field in `src/schema.rs`, the `present` rule in
   `checksum/args.rs`, and the 9 `describe`/schema/`--select`/`--sql` cases that pin it. (I do
   not own §1–§11 of the card, so I could not reconcile it there.)
2. **`size` is absent for a digest run, not null.** `-a md5 --emit jsonl` has no `size` key at
   all (`cksum-jsonl-md5-no-size`), following `checksum::present`; always declaring and always
   filling it would make `describe` claim a field the run does not print.
3. **`--debug` is refused rather than ignored.** Refusing matches what the core does with every
   out-of-scope flag and what G11 implies, but GNU's `--debug` is not an error and a script
   passing it would break. Card §3 puts it out of scope, so this is a question about the
   family-wide policy, not this applet.
4. **The files a `-c` list names appear in no action.** `actions()` names the list operands
   (card §5 row 1); the files a list names are opened during the run by the core, so they are in
   no plan-time action. `sha256sum` and `b2sum` behave the same. Flagging it for the audit
   design, not changing it here.
