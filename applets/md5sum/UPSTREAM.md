# `md5sum` upstream reuse record (08 §1.1)

Upstream: uutils/coreutils `src/uu/md5sum` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69`
(tag `0.12.0`; `vendor/uutils-coreutils/src/uu/md5sum`). Behaviour reference: GNU coreutils
9.4, `md5sum (GNU coreutils) 9.4` from `registry:11-gcc` (`vendor/reference/GNU.md`).

Upstream's `md5sum` is two files and 122 lines in total
(`vendor/uutils-coreutils/src/uu/md5sum/src/{main,md5sum}.rs`, both listed by
`cargo xtask upstream md5sum`): a `main.rs` that only calls `uucore::uumain` with the
`md5sum` applet, and a `md5sum.rs` that instantiates uutils' shared checksum engine
(`uucore/src/lib/features/checksum`) with the `Md5` algorithm, the same engine
`sha512sum`'s card points at — "Upstream (spec card §11): the same `digest.c` as everything
else in its family". There is no `uu_app()` in the vendored tree for `md5sum`, so the
playbook's starting point is that shared engine rather than a per-util module.

Two reference sources are in play, and "reuse uutils first" only covers one of them. Where
uutils and GNU 9.4 agree, uutils' shape is what the code follows. Where they disagree, GNU
wins — G4/G5 compare against the GNU binary — and the disagreement is recorded below. For
`md5sum` the whole engine already sits in the core, because `sha256sum`'s branch moved it
there at api-0.110 (`crates/gvnix-applet-api/src/checksum/`, whose module note names `md5sum`
as one of the programs meant to wrap it), and it was written against GNU line by line. So
this applet contributes no hashing, no parser, no `-c` engine and no text: it declares the
`Program` and delegates.

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `src/args.rs`: `PROGRAM`, `command`, `parse` | `uu/md5sum/src/md5sum.rs` (the algorithm instantiation), `uu/checksum_common/src/cli.rs:10-201` | the core's, parameterized | `PROGRAM` is what upstream's one-line instantiation corresponds to: `name: "md5sum"`, `family: Family::Fixed(Algo::Md5)`, and GNU 9.4's `--help`/`--version` text. `command()`/`parse()` are `checksum::command`/`checksum::parse`: same option ids, shorts and `ArgAction`s as upstream's CLI, with the six `cksum`-only arguments dropped (GNU's `long_options` has no `--algorithm`/`--length`/`--raw`/`--base64`/`--untagged`/`--debug` for this program) and the after-loop checks replayed in GNU's order and wording — see `sha256sum`'s record, whose "nine checks after the option loop" row describes the same code now in `checksum/args.rs` |
| `src/run.rs`: `run`, `text_formatter`, the row writes, the plan-only unit tests | `uu/checksum_common/src/lib.rs:143-205`, `uucore/.../checksum/{compute,validate}.rs` | the core's | `run` is `gvnix_applet_api::checksum::run(&PROGRAM, …)`, and `text_formatter()` is `ChecksumText::new`. Upstream's compute/validate path is what that module was written against; where it and GNU differ, the module already follows GNU and the differences are listed in `applets/sha256sum/UPSTREAM.md` ("Upstream bugs found" 1 and 2), which is the right place for them now that both programs share the code. `run.rs`'s `#[cfg(test)]` module holds this applet's plan-shape tests, ported from `sha256sum`'s with the md5 digests the reference gives |
| `src/lib.rs`: `Md5sum`, `META`, `describe`, `select`, `actions`, `run`, the `usage()`/`USAGE_EXIT` contract tests | `uu/md5sum/src/main.rs` (nothing reusable) | fresh | The linkage contract has no upstream counterpart: `META.input` is `InputKind::Either` (spec card §5), `bounded_memory: true`, and `USAGE_EXIT = 1` is measured, not upstream's: GNU answers a bad option with exit 1, where clap's own `2` is what the raw scaffold would have returned. The `usage()` tests pin it against the reference's text |
| `src/schema.rs` (`coreutils.md5sum@1`, `file`/`hash`/`algo`/`status`), `src/actions.rs` (`Read`/`Transform` per operand or `Read`/`Check`), `src/plan.rs` | — | fresh | The linkage contract has no upstream counterpart. `checksum::fields` fixes the field positions the module's mask (`present`, `shown`) reads, so the declaration order is the module's requirement, and `schema::schema(mode, fields)` is this applet's own projection of the card's §4 |
| `src/text.rs` (`text_fields`, `build_rows`, `md5_line`, `check_line`) | `uucore/.../checksum/compute.rs:write_legacy_checksum`/`write_tagged_checksum` | the core's shapes, this applet's row assembly | `text_fields` names the four fields `checksum::ChecksumText` and `checksum::fields` index; `build_rows` is the `Row`/`RowFacts` carrier for those values, and `md5_line`/`check_line` are this applet's own tests of the two line forms, written with digests taken from `cargo xtask gnu-run md5sum -- <file>` rather than from upstream's source |
| `src/platform/*.rs` | — | fresh (stubs) | The card's §9 "Platform: ALL"; the module is platform-neutral and GNU's text-mode argument is ignored on every platform, so the shim holds only the "platform behaviour lives here when there is any" placeholder, as `sha256sum`'s does |
| MD5 itself (the `md-5` crate) | `uucore`'s `Md5` impl of its `Digest` trait, which wraps the same crate | the core's dependency | The card's §11 names `md5sum`'s implementation; `gvnix-applet-api/Cargo.toml`'s `md-5.workspace = true` is that crate, already pinned in the workspace, so the applet adds no dependency of its own (G1: an applet depends on nothing directly but the core and what the workspace pins — and here not even that) |

## Excluded upstream tests

| Test | Reason |
|---|---|
| (none) | All 33 test functions of `vendor/uutils-coreutils/tests/by-util/test_md5sum.rs` are ported into `tests/uutils.rs` under their upstream names; `cargo xtask uutils-tests md5sum` reports `33 upstream tests, 33 ported, 0 excluded, 0 unaccounted` and 37 tests run green on Linux |

The count is what the tool sees: `test_md5sum.rs` holds 33 top-level `fn test_*`, and the
port adds the six that upstream generates by expanding `test_digest! {md5}` — the macro body
is not visible to a name scan, so `test_single_file`, `test_stdin`,
`test_stdin_with_dash_directory`, `test_check`, `test_zero` and `test_missing_file` are
ported as the same names in a `mod md5`, marked with their source. 39 named tests in total,
37 of them run on Linux: `test_windows_path_separator_round_trip` and
`test_check_invalid_utf8_reports_read_error` are `#[cfg(windows)]` upstream and are ported
with that gate, and `test_continue_after_directory_error` is `#[cfg(not(windows))]`.

The three adaptations are marked `// gvnix:` at each line in the ported file and in
`NOTES.md`: the fixture directory is not vendored (`vendor/UPSTREAM.md` "Contents kept"), so
each test writes its own bytes and states the digest it expects, every one of them the
reference's from `cargo xtask gnu-run md5sum -- <file>`; where upstream asserts a quoting of
its own (`' b': OK` for a name that begins with a blank, `'a'$'\n''b': OK` for an escaped
name) GNU prints the name as the list wrote it (` b: OK`, `\a\nb: OK`) and the port keeps
GNU; and upstream expects `md5sum --check` to warn "1 line is improperly formatted" for
`<digest> *c`, where GNU reads the `*` as the binary-mode marker and says nothing
(`test_check_space_star_or_not`'s second arrangement).

## Upstream bugs found

None new here. The two the family shares — `ChecksumVerbose::can_display` printing the
`FAILED open or read` line under `--status`, and the after-loop checks running in a
different order than GNU's — are recorded with measurements and golden cases in
`applets/sha256sum/UPSTREAM.md`, where the code that had them now lives.
