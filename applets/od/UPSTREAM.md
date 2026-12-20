# `od` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/od` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/od`, vendored 2026-12-07)

Every item below was read from that tree (`cargo xtask upstream od --tests` lists the
files, the `uu_app()` and the 79 test functions). No `uucore`/`uu_*` dependency was added
(04 §1): `applets/od/Cargo.toml` depends on `gvnix-applet-api` and `cfg-if` only, and
`src/upstream/` is deliberately empty — the implementation is a port of the reference,
GNU coreutils 9.4 `src/od.c` plus its `lib/ftoastr.c` float path, not a copy of uutils'
od. The card's rule is "reuse is the first choice; where it differs from GNU coreutils
9.4 on a `gnu-run` check, the reference wins": uutils' od differs from the reference on
every in-scope behaviour this job measured (the divergences are the `Reason` cells and
the `// gvnix:` notes in `tests/uutils.rs`, each proven with `cargo xtask gnu-run od -- …`),
so what the reference decides, `od.c` decides. What uutils' tree did give is the test
suite and the fixtures (the two rows at the bottom), and one behaviour detail: its
`multifile_reader.rs` skip rule for seekable special files, which `run::Concat::skip`
mirrors (the one place uutils' code decided something the reference also decides).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| option walk (`args.rs`: the getopt_long replay, `-t` decode errors, `xstrtol_fatal` exits, the traditional-offset operand grammar) | `src/uu/od/src/parse_inputs.rs`, `parse_formats.rs`, `parse_nrofbytes.rs`, `main.rs` | fresh — replay of GNU 9.4 `od.c`'s `getopt_long` loop | the messages and the exit points are GNU's, not clap's: a `-t` error is printed inside the loop and the loop reads on (`od.c:1685`), a numeric error is `xstrtol_fatal` → one message, exit 1, nothing after it is read. uutils' parsers answer with uutils' own wording and extras the reference never prints — an ERANGE diagnostic for an overflowing traditional offset (`test_traditional_offset_overflow_diagnosed`, excluded below), `feat_diagnostics` caret snippets (excluded below), and `-A ""` phrased as "Radix cannot be empty" where GNU prints the `%c` message with a NUL byte (measured). The grammar itself follows GNU's measurements: `++0` and `+ 0` are offset 0, `+-0`, `-0`, `+1.` and `+1.b` are filenames, `10` is octal, `0x10` hex |
| numeric values (`numbers.rs`: `-j`/`-N`/`-S` base 0 with GNU suffixes, `-w` base 10, the traditional-offset radix) | `src/uu/od/src/parse_nrofbytes.rs` | fresh — gnulib `xstrtol` shape (same one `du/src/numbers.rs` ports) | the card pins GNU's suffix set (`bEGKkMmPQRTYZ0`, `od.c:1571`) and per-option bases; the messages are `xstrtol_fatal`'s (`invalid suffix in -w argument '0x10'`), which upstream's parser does not produce |
| format layer (`odfmt.rs`: `-t` type strings, the per-block line layout, the address lines, float rendering) | — (GNU 9.4 `src/od.c` is the source; upstream's `parse_formats.rs`, `prn_int.rs`, `prn_float.rs`, `output_info.rs` were read, not reused) | fresh — port of `od.c`'s `decode_one_format`/`write_block`/`PRINT_FIELDS`/`format_address_std` | every layout constant and message is the reference's. uutils' printers differ where it matters: `NaN` in capitals where GNU 9.4 prints `nan` (measured, `test_f32`), no half/bfloat types at all where uutils extends `-t f` with `H`/`B`/`2` sizes the reference rejects (`test_fh`/`test_fb`/`test_f16` and the two `*_compact` regressions now assert GNU's rejection, byte for byte), and float widths/precision that follow uutils' own formatting instead of `%.*Lg` round-trip |
| float exactness (`bignum.rs`: exact decimal expansions, exactly-rounded `%g`, round-trip comparisons) | — | fresh | reproducing GNU's `dtoastr`/`ldtoastr` (`lib/ftoastr.c`) bit-for-bit needs the exact decimal expansion of the binary value and exact comparisons against powers of ten and two; there is no C library here and no upstream equivalent to reuse |
| data path (`run.rs`: `Concat`, the lazy operand walk, the skip, `-N` budget, `dump`/`dump_strings`/`write_block`, `*` lines) | `src/uu/od/src/multifile_reader.rs`, `od.rs`, `partial_reader.rs`, `peek_reader.rs` | fresh against the stage API; the walk's decisions are GNU's (`od.c`'s `open_next_file`/`check_and_close`, `dump`) | operands come from `StageIo::open_operands` (authorized, lazy), reads from `Input` (`Flow::Stop` ends the run, cancellation checked between blocks, 04 §4/§9). One upstream decision is mirrored: `multifile_reader.rs` positions a seekable special file (`/dev/null`) by seek instead of reading it, so `Concat::skip` satisfies `-j` from a char/block device instead of reading to EOF — measured: `od -j1 /dev/null` prints `0000001`, exit 0. Reading instead of seeking is the bug that fix repaired (NOTES.md records the one case the emulation cannot see) |
| plan lowering, schema, actions, text (`plan.rs`, `schema.rs`, `actions.rs`, `text.rs`) | — | fresh (spec card §4/§5) | no GNU argument maps to a plan operation; the rows schema `gvnix.od@1` (`offset`, `bytes`) is the gvnix extension, and the text rows are the printed lines themselves (04 §9.1) |
| `src/platform/*.rs` | — | the standard platform shim | no platform-specific behaviour beyond what the shim provides (spec card §6) |
| `tests/uutils.rs` (79 upstream test functions) | `tests/by-util/test_od.rs` | ported (75) | upstream names and bodies kept verbatim; the only changes are the `uutests` → `gvnix_test` imports, dropping the WASM-only `cfg_attr(wasi_runner, …)` lines, and the deviations marked `// gvnix:` — each measured against GNU 9.4 with `cargo xtask gnu-run od -- …` (traditional-offset grammar and label offsets, the unaligned `-a` line, the five float rejections, `nan` vs `NaN`, the `-A ""` radix message). The four not ported are excluded below |
| `tests/fixtures/od/{0,c,-f,x}` | `tests/fixtures/od/` | verbatim | the four fixture files `test_filename_parsing` reads (operands literally named `0`, `c`, `-f` and `x`); copied unchanged, "the fixtures are the reference's" |

## Excluded upstream tests

| Test | Reason |
|---|---|
| `test_traditional_offset_overflow_diagnosed` | expects uutils' ERANGE diagnostic (`od: 777…7: Result too large`) for an overflowing traditional offset. GNU 9.4 has no ERANGE path: the overflowing operand is handed to the file open, so it is reported as `od: 777…7: No such file or directory`, exit 1 (measured with `cargo xtask gnu-run od -- - <255 sevens>`; `od` prints the same two lines byte for byte, including the dump of the preceding `-` operand). The reference wins; od follows GNU, so there is no diagnostic to port |
| `test_snippet_points_at_the_unknown_unit_of_read_bytes` | uutils' `feat_diagnostics` caret snippet (the `╭─[ od:1:8 ]` / `╰── not a known unit` block). The pinned reference prints the plain one-line message `od: invalid suffix in -N argument '3zz'` and nothing else (measured); gvnix's od prints plain messages only. The same module's non-diagnostic test is ported (`test_plain_message_when_stderr_is_a_pipe`), which pins the exact text these snippets would decorate |
| `test_snippet_points_inside_a_width_value` | same `feat_diagnostics` caret output for `--width=4qq`; GNU 9.4 prints the plain `od: invalid suffix in --width argument '4qq'` message and nothing else (measured), no snippet |
| `test_snippet_underlines_a_hexadecimal_offset_that_does_not_parse` | same caret output for `-j 0x1zz`; GNU 9.4 prints the plain `od: invalid suffix in -j argument '0x1zz'` message and nothing else (measured), no snippet |

## Upstream bugs found

None.