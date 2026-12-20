# `cksum` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/cksum` @
`dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/`).

At the pinned commit `uu/cksum/src/cksum.rs` is **137 lines**, not the 273 the spec card
remembers from 0.0.x: upstream has since merged its `hashsum`/`cksum` duplication into
`uu/checksum_common` (`checksum_main`, `ChecksumCommand`, `options`) and
`uucore/src/lib/features/checksum` (`mod.rs`'s `AlgoKind`/`SizedAlgoKind`,
`compute.rs`'s three writers, `validate.rs`'s parser). Of those 137 lines, 12 are `uu_app()`'s
builder chain, ~30 are `print_cpu_debug_info` (`--debug`, out of scope here per spec card §3)
and ~35 are `maybe_sanitize_length`, the `--length` rules; the rest is the entry point. So the
code that *is* `cksum`'s behaviour lives in the shared module, and that module is the same one
the core's `gvnix_applet_api::checksum` already mirrors for `sha256sum` and `b2sum`.

Two reference sources are in play and the rule "reuse uutils first" covers only one of them.
Where uutils and GNU 9.4's `src/cksum.c`, `src/digest.c`, `src/system.h` and `src/crc.c` agree,
uutils' shape is what the core has. Where they disagree, GNU wins — spec card §7's measurements
and G4/G5 are against the GNU 9.4 binary — and each such point is in the table or in "Upstream
bugs found" below, as a source quote or a measurement.

**Nothing in `applets/cksum/src/` is a port of upstream.** The applet is the family's
`Program` + schema + actions + plan; every line of behaviour is
`crates/gvnix-applet-api/src/checksum/`, which api-0.110 took from `applets/sha256sum/` (its
`UPSTREAM.md` carries the line-by-line provenance of `cli.rs`, `args.rs`, `line.rs`, `run.rs`
and `text.rs`). This file records how *this* command's items relate to upstream, and what
`cksum` needs that the other two applets never asked of the module.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `src/args.rs`: `PROGRAM`, `command`, `parse`, `help_text`, `version_text` | `uu/cksum/src/cksum.rs:124-137` (`uu_app`), `uu/checksum_common/src/cli.rs` (`with_algo`, `with_untagged`, `with_tag`, `with_length`, `with_raw`, `with_check_and_opts`, `with_base64`, `with_text`, `with_binary`, `with_zero`, `with_debug`) | the core's, called with `Family::Cksum` | The core's `checksum::command` builds exactly upstream's option set for the `cksum` family — same ids, shorts, longs and `ArgAction`s — with three changes, all GNU's: the `-a` values are GNU's 11 names in GNU's order rather than upstream's 14 (`uucore/.../checksum/mod.rs:98-123` also accepts `crc32b`, `blake3`, `sha2`, `sha3`, `shake128`, `shake256`, which GNU 9.4 has no word for), the values are matched by GNU's argmatch, so `-amd5`, `--alg=md5` and a unique prefix work (`cksum-bad-algorithm` lists the 11 in GNU's order), and `--debug` is declared but refused (card §3). The help text is GNU 9.4's own, recorded as `cksum-help` |
| `src/args.rs`: `default_algo`, the `-l` and `--raw`/`--base64` rules | `uu/cksum/src/cksum.rs:46-83` (`maybe_sanitize_length`), `:105-115` (`OutputFormat::from_cksum`) | the core's, adapted | Same decisions — the default is the CRC, `-l` is BLAKE2b's alone, `--raw` and `--base64` are alternative encodings — but upstream's answers are its own error types (`ChecksumError::LengthOnlyForBlake2bSha2Sha3`, `InvalidLength`, `TextWithoutUntagged`), while GNU's are `--length is only supported with --algorithm=blake2b`, `invalid length: ‘255’` + `length is not a multiple of 8` and `--text mode is only supported with --untagged`. The core prints GNU's strings in GNU's order, with GNU's split of "with" and "without the `Try` line" (`cksum-length-without-blake2b`, `cksum-length-not-multiple-of-8`, `cksum-length-too-long`, `cksum-length-not-a-number`, `cksum-tag-text`) |
| `src/args.rs`: the `crc`/`sysv`/`bsd` algorithms and their `SUM SIZE NAME` line | `uucore/.../checksum/compute.rs:135-179` (`write_legacy_checksum`), `mod.rs:413-427` (`bitlen` = the block size: 512, 1024, 256) | the core's | The same three-way split and the same units — `size.div_ceil(bitlen)` for `sysv` and `bsd`, raw `size` for `crc`, and BSD's `%05u`/`%5u` widths — reached from `checksum::text` and `checksum::digest`'s `sysv_sum`/`bsd_sum`/`crc` `Hasher`s, which are translations of `system.h`'s two inline loops and `crc.c`. Two upstream choices were *not* taken: see "Upstream bugs found" 1 and 2 |
| `src/schema.rs`, `src/plan.rs`, `src/actions.rs` | — | fresh | The linkage contract (04 §2, §3, §5) has no upstream counterpart. `coreutils.cksum@1` is spec card §4's five fields, and `size`'s presence rule (`checksum::present`, keyed on `Algo::Crc \| SysV \| Bsd`) is this command's, because the size column is this command's |
| `src/lib.rs`: `META`, `USAGE_EXIT`, `text_formatter`, `actions`, `plan` | — | fresh | `AppletKind::Transform`, `InputKind::Either`, `PlatformSet::ALL`, `bounded_memory: true` are card §1; the exit code 1 for every usage error is `cksum.c`'s `usage (EXIT_FAILURE)` and `error (EXIT_FAILURE, …)` (measured: `-x`, `-a bogus`, `-l 256`, `-c -a crc`, `--raw a b` all exit 1) |
| `src/run.rs` | — | the core's, one call | `checksum::run(&PROGRAM, …)`: operands or stage input, digest mode or `-c`, one row at a time, GNU's verdicts, warnings, ordering and exit codes |
| `src/platform/{mod,linux,unix,windows,unsupported}.rs` | — | fresh | 12 §6: `OsStringExt::from_vec` on unix keeps a name's invalid-UTF-8 bytes for the `Path` field and the `-c` unescape, where Windows converts lossily. Upstream's legacy path converts lossily everywhere (`compute.rs:145-149` `to_string_lossy` under `-z`, `escape_filename` otherwise), which cannot round-trip such a name through `-c` |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_cksum` (`--debug` hardware line) | `--debug` is out of scope for the pilot (card §3); our refusal is pinned instead by the golden `cksum-debug` |
| `test_cksum_length_for_sha2`, `…_shake`, `…_blake3`, `…_sha3_*` | the algorithms and lengths those tests pass (`sha2`, `sha3`, `shake128`, `blake3`, `-l 256` on them) are upstream extensions with no GNU 9.4 counterpart; card §2 lists 11 algorithm names, and GNU rejects `-a sha2`/`-a sha2-256` as an invalid argument (measured, and pinned by the ported `test_sha_length_invalid`, `test_sha_missing_length`, `test_check_sha2_tagged_variant`) |
| `test_cksum_crc32b` | upstream's `crc32b` is not a GNU `cksum` algorithm (GNU rejects it; pinned by `test_check_algo`) |
| `test_cksum_base64_raw_conflict`, `test_cksum_error_format*` | kept in substance, re-recorded from GNU rather than ported verbatim: upstream's messages are its own (`ChecksumError`'s `Display`), so a verbatim port would assert text the reference does not print. The shapes are here as `cksum-b64-raw`, `cksum-raw-multi`, `cksum-bad-algorithm`, `cksum-bad-option` |
| `test_openssl_link` | not a behaviour test: it runs `ldd` over the test binary and asserts that whether libcrypto is linked matches `OPENSSL_NO_VENDOR`. That is a statement about uutils' build features; the gvnix binary's digest back end is our own dependency tree and the reference has no say in it |
| `test_debug_flag` | assert uutils' own `RUST_LOG=debug` trace lines (`print_cpu_debug_info`, upstream's `profiling` feature). GNU 9.4 prints nothing for either run, so there is no reference answer to port, and card §3 keeps `--debug` out of scope: our refusal is pinned by the golden `cksum-debug` |
| `test_debug_with_algorithms` | assert uutils' own `RUST_LOG=debug` trace lines (`print_cpu_debug_info`, upstream's `profiling` feature). GNU 9.4 prints nothing for the same run, so there is no reference answer to port, and card §3 keeps `--debug` out of scope: our refusal is pinned by the golden `cksum-debug` |
| `test_check_shake128_no_length` | `--check --algorithm=shake128` over a `SHAKE128 (f) = ()` line — are refused by **both** sides with `invalid argument ‘shake128’ for ‘--algorithm’` and GNU's 11-name list (measured, job 173): `shake128` and `shake256` are not GNU 9.4 algorithms, so upstream's "digest size must be specified" sentence and its multi-megabyte base64 assertion have no reference counterpart. The shapes we can hold are ported: `test_check_unsupported_algorithm` (a tagged algorithm `cksum` refuses to check) and `test_blake2b_length_greater_than_512` (a length over the maximum) |
| `test_check_shake256_no_length` | `--check --algorithm=shake256` over a `SHAKE256 (f) = ()` line — are refused by **both** sides with `invalid argument ‘shake256’ for ‘--algorithm’` and GNU's 11-name list (measured, job 173): `shake128` and `shake256` are not GNU 9.4 algorithms, so upstream's "digest size must be specified" sentence and its multi-megabyte base64 assertion have no reference counterpart. The shapes we can hold are ported: `test_check_unsupported_algorithm` (a tagged algorithm `cksum` refuses to check) and `test_blake2b_length_greater_than_512` (a length over the maximum) |
| `test_shake_extremely_large_length_does_not_abort` | `--algorithm=shake256 --length 18446744073709551615 --base64 --tag f` — are refused by **both** sides with `invalid argument ‘shake256’ for ‘--algorithm’` and GNU's 11-name list (measured, job 173): `shake128` and `shake256` are not GNU 9.4 algorithms, so upstream's "digest size must be specified" sentence and its multi-megabyte base64 assertion have no reference counterpart. The shapes we can hold are ported: `test_check_unsupported_algorithm` (a tagged algorithm `cksum` refuses to check) and `test_blake2b_length_greater_than_512` (a length over the maximum) |
| `test_length_is_zero_with_wrong_algorithm` | **not ported: a live deviation, not a wording choice.** GNU ignores a zero length for every algorithm (`cksum --length=0 -a md5 f` prints the MD5 line, exit 0; `digest.c` treats `length_bits == 0` as "no length"), where we reject it with `--length is only supported with --algorithm=blake2b`. Porting it verbatim would assert a success our binary does not give; porting it inverted would assert our own behaviour against the reference. NOTES.md "Known differences from GNU" 1, asked for in `CONTRACT_REQUEST.md` §3 |
| `test_blake2b_length_repeated` | same family: GNU validates every `--length` occurrence in order, so `--length=10 --length=123456 --length=0 --algorithm=blake2b` stops with `invalid length: ‘10’` + `length is not a multiple of 8` (exit 1, measured), where we keep the last value and exit 0. NOTES.md 2, `CONTRACT_REQUEST.md` §3 |
| `test_several_files_error_mgmt` (the loose one, upstream `:1231`) | superseded by the module's stricter `test_check_several_files_error_mgmt` (`:3222`), which *is* ported. The loose one asserts `stdout_contains "empty: No such file"`: with two missing operands the reference prints the `No such file or directory` sentences on *stderr* only, and with two real empty files it says `no properly formatted checksum lines found` (both measured, both sides) |

Everything else in `vendor/uutils-coreutils/tests/by-util/test_cksum.rs` is ported to
`tests/uutils.rs` under its upstream name, and `cargo xtask uutils-tests cksum` accounts for the
rest (`ported`, `excluded`, `unaccounted`).

## Upstream bugs found

Read at the pinned commit and confirmed against GNU 9.4 with `cargo xtask gnu-run`; the
uutils binary itself was not run, so each item names the lines that show it.

1. **`-` as an operand prints no name.** `uucore/src/lib/features/checksum/compute.rs:173-177`
   writes the filename only `if escaped_filename != "-"`, so
   the operand `-` loses its own name from the line. GNU prints it:
   `cksum - < f` is `1219131554 3 -` (measured; card pitfall 8 says only that the *un-named*
   stage input prints no name, which is the case with no operand at all). The core prints the
   name, and `cksum-crc-dash` pins it next to `cksum-crc-redirected`, which pins the case where
   GNU really does print nothing.

2. **The name-escaping rule is in the wrong dimension.** `compute.rs:145-150` calls
   `escape_filename` for every algorithm and every line shape (except under `-z`, where it
   converts the name lossily instead), while GNU escapes according to *both* the algorithm and
   the line shape: `needs_escape` is true for `crc` and, for `cksum`'s family, for every
   algorithm unless `-z` (`digest.c`'s `print_filename` and its two call sites), so
   `cksum -a sysv 'we\ird'` prints the name raw (`51404     1 we\ird` is GNU's, measured; golden
   `cksum-checksum-name-not-escaped`) and `cksum -a md5 'we\ird'` escapes even inside the
   `MD5 (…)` tag (golden `cksum-escape-backslash`). The lossy conversion under `-z` is the second
   half of the same problem: a name that is not valid UTF-8 comes out with U+FFFD and cannot be
   read back by `-c`. `checksum::text` follows GNU, and `src/platform/linux.rs` keeps the bytes.

3. **`--debug` prints a different thing from GNU's.** `uu/cksum/src/cksum.rs:22-42` prints one
   line per SIMD feature it probed (`using avx512 hardware support`,
   `avx2 support not detected`, `using pclmul hardware support`, …) with no program prefix, where
   GNU 9.4 prints exactly one line naming the CRC implementation it chose
   (`cksum: using pclmul hardware support`, `src/cksum.c:154`-163; measured). Not a bug in the
   strict sense, and out of scope here, but the reason the `--debug` test is excluded rather
   than ported: the two are not comparable.
