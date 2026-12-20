# `b2sum` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/b2sum` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/b2sum`). Behaviour reference: GNU coreutils 9.4

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `uumain` | `src/uu/b2sum/src/b2sum.rs:16` | adapted | upstream is a one-line delegation to `standalone_with_length_main(AlgoKind::Blake2b, …)`; the equivalent here is `checksum::run` over `Algo::Blake2b { bits }`, the shared core the whole `sha*sum` family already uses (`crates/gvnix-applet-api/src/checksum/`) |
| `uu_app` (clap builder) | `src/uu/b2sum/src/b2sum.rs:25` | adapted | `standalone_checksum_app_with_length` is the core's `checksum::args::command` with `-l/--length` declared; `args.rs::command()` calls that with `Family::Blake2b` and `.infer_long_args(true)` stated so `lint-applet` sees the rule |
| `parse_blake_length` (`-l` validation) | `uucore::checksum::parse_blake_length` | in core | the core's `checksum` module owns the `multiple of 8, ≤ 512` rule and its messages; `b2sum` only selects the algorithm |
| the digest | `blake2` (RustCrypto), via `uucore` | in core | `checksum::Algo::Blake2b { bits }` (`algo.rs`), one call, no dependency added here |
| the CLI surface (`-b/-t/--tag/-z/-c` and the five check companions) | `uu_checksum_common` | in core | same shared `checksum` module as `sha256sum`/`sha512sum`; nothing new |

`b2sum`'s own files are `src/args.rs` (the `Program`: name, `Family::Blake2b`, GNU's `--help`
text verbatim, gvnix's `--version`), `src/lib.rs` (`AppletMeta`, actions, schema glue, the test
harness), `src/plan.rs`, `src/schema.rs`, `src/actions.rs`, `src/text.rs`, `src/run.rs` and the
unit tests. There is no upstream source copied verbatim into `src/upstream/`: upstream `b2sum`
is a thin wrapper over `uu_checksum_common`, and the reuse the card asks for is of the core's
`checksum` module, reached with `Algo::Blake2b`.

## Excluded upstream tests

**None.** All tests in `vendor/uutils-coreutils/tests/by-util/test_b2sum.rs` are ported into
`tests/uutils.rs` under their upstream names:

- the eight plain `#[test]`s the lister sees (`test_check_b2sum_length_option_0`,
  `test_check_b2sum_length_duplicate`, `test_check_b2sum_length_option_8`,
  `test_invalid_b2sum_length_option_not_multiple_of_8`,
  `test_invalid_b2sum_length_option_too_large`, `test_check_b2sum_tag_output`,
  `test_check_b2sum_verify`, `test_invalid_arg`), and
- the six the `rstest` + `test_digest_with_len! {b2sum, 512}` macro generates
  (`test_single_file`, `test_stdin`, `test_stdin_with_dash_directory`, `test_check`,
  `test_zero`, `test_missing_file`), ported by hand under their generated names.

That is 14 named tests plus the fixture-writing helpers, 15 passing (the `too_large` test is a
plain `#[test]` the macro-expanding lister counts as part of the `rstest` set).

### Adaptations (each marked `// gvnix:` in `tests/uutils.rs`)

1. **The fixture directory is not vendored.** Upstream reads `b2sum.expected`,
   `b2sum.checkfile` and the `foobar` / `input.txt` fixtures from `tests/fixtures/b2sum/`,
   which `vendor/` does not carry. Each ported test writes its own bytes inline, with every
   expected digest measured from GNU 9.4 (`cargo xtask gnu-run b2sum -- …`), never typed by hand.
2. **`test_invalid_arg` asserts GNU's wording, not uutils'.** Upstream expects uutils' own
   `invalid argument`; GNU (and gvnix) say `unrecognized option '--quiet'` /
   `invalid option -- 'q'`, exit 1. GNU's wording wins.
3. **`test_check_b2sum_length_duplicate` follows the core, which follows upstream.** Upstream
   (and the core's shared `checksum` module) treat a repeated `--length` as last-wins:
   `--length=123 --length=128` uses 128 and exits 0. GNU 9.4 rejects *any* non-multiple-of-8
   value regardless of position (`length is not a multiple of 8`, exit 1). The port keeps
   upstream's last-wins; the divergence is recorded in `NOTES.md`, "Known differences from GNU",
   and the row is deliberately left out of `tests/gnu-diff.yaml`.

## Upstream bugs found

None.