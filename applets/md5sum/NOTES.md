# `md5sum` notes

Nothing here is a difference from GNU. The lines below record where the behaviour comes
from, the traps that were checked against the reference image rather than assumed, and the
questions for review. Every measurement was taken with `cargo xtask gnu-run md5sum -- ARGS`
next to the same arguments given to `gvnix md5sum`.

## Known differences from GNU

None that are differences of behaviour: `cargo xtask gnu-diff md5sum` reports
`1320 cases, 1320 identical, 0 different`, and the golden suites' `text` and `errors`
expectations are recorded from the reference image itself. The two decisions that could look
like one are `--status`/`--quiet` and the rows (once, in **Check-mode fields** below, as an
answered review rather than a guess) and the absence of any warning about MD5 being broken,
which follows the reference's silence. `## The reference build is not GNU's source` says
what the comparison is actually against.

## Deliberate deviations (approved by Claude)

None of this applet's own. It inherits the two the family's review round settled, both
recorded in `applets/sha256sum/NOTES.md` and implemented in the shared module: `--status`
and `--quiet` change what is printed and not what a run knows (so `--emit jsonl` still gets
its rows), and an empty file name is `ENOENT` from the policy filesystem rather than a
special case in the applet (CONTRACT_REQUEST api-0.63).

## Where the behaviour lives

`md5sum` is the core's `checksum` module with one algorithm filled into a `Program`
(`src/args.rs`): `Family::Fixed(Algo::Md5)`, `name: "md5sum"`, three version constants. The
applet holds no hashing, no line parser, no `-c` engine and no text formatter of its own —
those are `crates/gvnix-applet-api/src/checksum/` (api-0.110), where `sha256sum` moved in the
same round. `grep -n "md5" applets/md5sum/src` finds the algorithm name, the type string
`MD5`, the schema id and the test fixtures; `Algo::Md5` supplies the 32-character hex digest,
the `md5` field value and the `MD5` tag, and `Algorithm::write_digest_lines` decides the
plain/BSD line form. So `md5sum` and `sha256sum` cannot drift apart, which is what the
family is for.

The MD5 implementation is the core's, not the applet's: `gvnix-applet-api/Cargo.toml`'s
`md-5.workspace = true`, the same crate upstream's `md5sum` uses
(`vendor/uutils-coreutils/src/uu/md5sum/Cargo.toml`), pinned in the workspace (G1). The
applet's own dependencies are `gvnix-applet-api` and `cfg-if`, nothing else. `Algo::Md5` is
what makes it MD5: `bits()` 128, `hex_len()` 32, `type_string()` `MD5` (the BSD tag),
`name()` `md5` (the `algo` field), and `Hasher::Md5` wrapping `md_5::Md5`; a wrong-digest
test vector for `abc` is in the module's own tests, so a mis-wired variant would fail there
rather than here.

## Traps checked against GNU

**`-b`/`-t` and `--tag` are one slot, last wins; `-w` is not `--warn`'s only form.**
`-b -t` gives `-t` and `-t -b` gives `*` (both in the gnu-diff matrix), and a cluster
carries the last of its markers too — `-bt` writes `*`, `-tb` writes `  `
(`md5sum-cluster-bt`, `md5sum-cluster-tb`). `--strict -b` is a GNU usage error, so `-b`
cannot be used to dodge the `-c`-only check.

**A check-mode name is printed as the list wrote it.** For a file named ` b` or `*c`, GNU's
line is ` b: OK` / `*c: OK`, not the shell-quoted `' b': OK` upstream's own tests assert; and
for a name with a newline in it GNU echoes the escaped name it read (`\a\nb: OK`). The
ported upstream tests keep GNU's text, marked `// gvnix:` at each line.

**A `*` after one space is the binary marker, after two it is part of the name.**
`<digest> *empty` checks the file `empty` and `<digest>  *empty` checks the file named
`*empty` — GNU prints the diagnostic for the second one as `md5sum: '*empty': No such file
or directory` and the verdict line as `*empty: FAILED open or read`. Covered by
`test_check_one_two_space_star` here and by `md5sum-c-binary-marker`, `md5sum-c-one-space`
and `md5sum-c-three-spaces` in the golden text suite.

**The digest field is exactly 32 hex characters, in either form.** A 8-character field and
a 64-character one are both "no properly formatted checksum lines found", not a short or
over-long digest to compare (`md5sum-c-short-digest`, `md5sum-c-long-digest`), and a base64
field is `cksum`'s, not this program's (`md5sum-c-base64`). The BSD tag is read, not
ignored: `MD5 (…) = <hex>` parses, `SHA1 (…) = <hex>` in an `md5sum -c` list leaves the file
unverified with the reference's message rather than a `WARNING: improperly formatted`
(`md5sum-c-other-algo`, `test_sha1_with_md5sum_should_fail`). A digest written with spaces
inside it is refused the same way: `md5sum --strict -c spaced.txt` over a list holding only
`ab cd ef  abc` gives `md5sum: spaced.txt: no properly formatted checksum lines found` and
exit 1 from both the reference (`cargo xtask gnu-run md5sum -- --strict -c spaced.txt`) and
here, not a check of `abc` against a six-field digest; the same line inside a parseable list
is what `test_check_md5sum` and `test_check_md5sum_reverse_bsd` carry.

**`--ignore-missing` covers a missing entry only, in either line form.** With a `--tag`
list the absent file is skipped, the run passes, and nothing is said about it
(`test_check_md5_ignore_missing`, `md5sum-c-err-missing-entry-ignore`). A file that exists
but cannot be read is still `FAILED open or read` plus `WARNING: 1 listed file could not be
read`, and still exits 1 (`md5sum-c-err-entry-permission-ignore`). When every entry is
missing the reference's error is GNU's `md5sum: <list>: no file was verified`.

**`--strict`, `--warn` and `--quiet` are meaningless without `-c`, and say so.** Each gives
`md5sum: the --<name> option is meaningful only when verifying checksums` and exit 1, with
the `Try 'md5sum --help'` line under it. All five in `-c` at once is not a conflict, so the
`no file was verified` path still runs.

**The directory error is the reference's.** `-c` on a list that names a directory prints
`md5sum: <dir>: Is a directory` (stderr) plus the `FAILED open or read` line and exits 1, and
the run continues past it: `md5sum d dne no_read_perms file` reports all three problems and
still writes the digest of the file that read (`test_continue_after_directory_error`).

**`--status` changes what is *printed*, not what is known.** GNU's `--status` silences the
per-file lines and the WARNINGs; `--emit jsonl` still gets `{"file":…,"status":"OK"}` rows
and a `--sql` mask is still the check mask. Same for `--tag`, `-b`/`-t` and `-z`. The
decision is recorded as an answered design review on `sha256sum` and inherited here; it is a
deviation only from a literal reading of GNU's flags, and only in output the user asked for
explicitly. It is the one thing in this directory that looks like a known difference, so it
is put once, in **Check-mode fields** below.

**MD5 is a broken hash and GNU still calls it a checksum.** Nothing here decides to be
lenient about that: the card's §11 note about SHA-1 ("not for security") is not implemented
as a warning, because the reference prints none, and a warning GNU does not print would cost
the byte-identical §9 comparison.

## Check-mode memory

The 64 MiB single line (`{corpus:long-line-64mib}`) is in G10 as a **digest** case, hashed as
an operand: a line is not a read boundary for `EmitMode::Text`, so this must cost the fixed
`READ_BUF` (`crates/gvnix-applet-api/src/checksum/run.rs`), not the line. Measured here:
`gvnix md5sum big-line` over a 64 MiB line peaked at 22,952 KB.

The same shape through `-c` cannot be a G10 row, and not for a reason this applet controls:
`xtask bench` runs hyperfine without `--ignore-failure` (`xtask/src/tools.rs:332`), and a
64 MiB line is not a checksum line, so both commands exit 1 and hyperfine stops
(`Error: Failed to execute command … (exit status: 1)`, measured with `cargo xtask bench
md5sum --bench-file`). It is therefore a `pipeline` golden case —
`md5sum-check-long-line-64mib`, with `max_peak_rss_kb` — and `--force-rows 1` exists so the
case can say that a streamed run costs a buffer where `--limit 1` cannot (G4's
`--limit` is a row limit, and in check mode a row is only made after the file is hashed).
Measured here at 64 MiB: `gvnix md5sum --status -c <file with one 64 MiB line>` peaked at
88,788 KB, which is the line, not the file, and `GATES.md` records the case green.

## Check-mode fields

**Digest rows carry `file`/`hash`/`algo`; check rows carry `file`/`status`.** That is
`Algorithm::schema()` and its mask (`present()`), not a local choice, and
`gvnix describe md5sum [-c]` reports it. A `--select hash` on a check run is therefore a
plan-time error, not an empty column. `--status` keeps the check mask and prints nothing,
which is the one place GNU's flag semantics and the row model disagree deliberately (see
above; the same decision is recorded on `sha256sum`).

## GNU's exact strings

Copied from the reference image, not retyped from memory — each verified against both
`cargo xtask gnu-run md5sum -- …` and the applet's own output:

- `Print or check MD5 (128-bit) checksums.` — the card gives `128-bit` ✓
- `invalid mode: '{}'` (the `--tag` + `--check` conflict)
- `the --<name> option is meaningful only when verifying checksums` for `--strict`,
  `--quiet` and `--ignore-missing`; `--status` is the exception, and passes alone
- `<file>: no properly formatted checksum lines found`
- `<list>: <n>: improperly formatted MD5 checksum line` (uppercase algorithm name; `-w`)
- `WARNING: <n> line(s) is/are improperly formatted`
- `WARNING: <n> computed checksum(s) did NOT match`
- `WARNING: <n> listed file(s) could not be read`
- `<list>: no file was verified`
- `<name>: FAILED open or read` (stdout) with `md5sum: <name>: <strerror>` (stderr)
- `Usage: md5sum [OPTION] [FILE]…` / `Try 'md5sum --help' for more information.`, exit 1.

Two option spellings worth stating, because the spec card prints only their long forms:
`-w` is `--warn`, and `--quiet` has **no short option** (`-q` is an unknown option). Both
measured with `cargo xtask gnu-run md5sum -- --help`. The `--help` text is the core's
`checksum::cli` page, which the reference's own `--help` matched line for line (the golden
suite does not compare `--help`, because GNU 9.4's page names options `sha256sum` does not
have, and G5 does not require it).

## The reference build is not GNU's source

`vendor/reference/GNU.md` records that `md5sum` is the installed `/usr/bin/md5sum` of
`registry:11-gcc`, `md5sum (GNU coreutils) 9.4`. Its `src/digest.c` was not available, so
line numbers cited from that file in `sha256sum`'s notes (`:1090-1094`, `:2269`,
`:2293-2304`, `:2706-2724`) are **not** cited here; every claim in this file is a measured
comparison instead. Nothing else is claimed about the reference build.

## Open questions for review

1. **Two upstream tests stay `#[cfg(windows)]`.** `test_windows_path_separator_round_trip`
   and `test_check_invalid_utf8_reports_read_error` are gated that way upstream and are
   ported with the gate; the CI image is Linux, so they are accounted for by name but never
   executed here. Is a Linux-side equivalent wanted for the second one (`--check -` over
   bytes that are not valid UTF-8)? GNU's Linux behaviour was not measured for this card.
2. **The `-w` line number is the *file*'s line, including comments and blanks**, which is
   what the reference does (`malformed.txt: 2: improperly formatted MD5 checksum line` above)
   and is easy to get wrong by counting only parsed lines. Recorded here rather than in
   Known differences because both implementations agree.
