# `cksum` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 |
| Kind | Transform |
| Input | Either |
| Output | rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/cksum` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/cksum`). Behaviour reference: GNU coreutils 9.4 |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print or check checksums: by default the POSIX 32-bit CRC with the size (`CRC SIZE FILE`); with `-a` any of GNU's digests, tagged by default. All of the work is the core's `gvnix_applet_api::checksum` (api-0.110, built by Claude before this job starts): the algorithm (`checksum::Algo`), digesting the inputs, the output lines (GNU, `--tag`, escaping of `\` and newline in names, `-z`), and the whole `-c` engine (list parsing in GNU and BSD form, the verdicts, the warnings and their counts, `--ignore-missing`, `--quiet`, `--status`, `--strict`, `-w`). The applet is a thin wrapper: its arguments, its `AppletMeta`, its schema and `checksum::run(…)`. `applets/sha256sum` is the model of the behaviour (it moves onto the same module as 0.1.x).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/cksum/` (vendored 2026-12-01 at the pinned commit). Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_cksum.rs` (and `tests/fixtures/cksum/` when it exists): port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FILE…` | operands; none or `-`: standard input |
| `-a, --algorithm=TYPE` | `bsd`, `sysv`, `crc` (the default), `md5`, `sha1`, `sha224`, `sha256`, `sha384`, `sha512`, `blake2b`, `sm3` |
| `--base64` | the digest in base64, not hex |
| `-c, --check` | verify a list (the algorithm from each line's tag) |
| `-l, --length=BITS` | with `-a blake2b` only |
| `--raw` | the raw binary digest |
| `--tag` | BSD-style output (the default for the digests) |
| `--untagged` | GNU-style `HASH  FILE` |
| `-z, --zero` | NUL after each line, no name escaping |
| `--ignore-missing`, `--quiet`, `--status`, `--strict`, `-w, --warn` | check-mode options |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

`--debug` (which hardware implementation was used): refuse with `UsageError::unsupported`.

## 4. Schema

Schema id: `coreutils.cksum@1`. Define it with `define_schema!` **in this order** (append-only), as `sha256sum`'s.

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `file` | Path | Free | ALL |  |
| 2 | `hash` | Str | Free | ALL | the digest as printed (hex, or base64 with `--base64`) |
| 3 | `algo` | Str | Free | ALL | the algorithm's name (`md5`, `sha1`, …, `blake2b-256`) |
| 4 | `status` | Str | Free | ALL | check mode: OK / FAILED / missing |
| 5 | `size` | U64 | Free | ALL | `crc`: the byte count; `sysv`/`bsd`: the 512- or 1024-byte block count |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| default | file, hash, algo |
| -c | file, status |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `cksum.read` | Read | Path(each operand; in `-c`, each listed file) |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured in the reference image, 2026-12-01)

1. Default (`crc`): `printf abc > f; cksum f` prints `1219131554 3 f`; empty stdin prints `4294967295 0` (no name for stdin).
2. `-a sysv`: `294 1 f`; `-a bsd`: `16556     1 f` (GNU's field widths: measure them exactly).
3. `-a md5`: `MD5 (f) = 900150983cd24fb0d6963f7d28e17f72` (tagged by default); `--untagged`: `900150983cd24fb0d6963f7d28e17f72  f`; `-a sha256 --base64`: `SHA256 (f) = ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=`; `--raw`: the 16 bytes alone.
4. `-a blake2b -l 256`: `BLAKE2b-256 (f) = bddd…2319`; `-l` without `-a blake2b`: `cksum: --length is only supported with --algorithm=blake2b`, exit 1.
5. `-a bogus` (and `crc32b`, which 9.4 does not have): `cksum: invalid argument ‘bogus’ for ‘--algorithm’`, the `Valid arguments are:` list (11 lines in that order), the Try line, exit 1.
6. `-c` reads the algorithm from each tagged line (`MD5 (f) = …`); an untagged list needs `-a` (measure the message without it).

When in doubt: `cargo xtask gnu-run cksum -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `cksum-crc` | the default | text |
| `cksum-empty-stdin` | empty stdin | text |
| `cksum-sysv` | `-a sysv` | text |
| `cksum-bsd` | `-a bsd` | text |
| `cksum-md5` | `-a md5` | text |
| `cksum-untagged` | `-a md5 --untagged` | text |
| `cksum-base64` | `-a sha256 --base64` | text |
| `cksum-raw` | `-a md5 --raw` | text |
| `cksum-blake2b-length` | `-a blake2b -l 256` | text |
| `cksum-sm3` | `-a sm3` | text |
| `cksum-check` | `-c` of a tagged list | text |
| `cksum-length-without-blake2b` | pitfall 4 | errors |
| `cksum-bad-algorithm` | pitfall 5 | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff cksum` runs the golden set against the standard corpus, every `-a`.

Also run the ported upstream tests (`cargo xtask uutils-tests cksum`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `cksum {corpus:random-1mib}x100` (the CRC)
- `cksum -a sha512 {corpus:random-1mib}x100`

## 11. Allowed extra dependencies

None beyond `gvnix-applet-api` and its re-exports: every algorithm is the core's (`checksum`).

## 12. Gate checklist

Copy this into the PR. Every box must be checked (or marked n/a/waived exactly as stated here).

| Gate | Applies | Status |
|---|---|---|
| G0 Spec ready | required | [ ] |
| G1 Build (Linux + check Win/macOS) | required | [ ] |
| G2 Lint & conventions | required | [ ] |
| G3 Unit tests + ≥85% coverage | required | [ ] |
| G4 Golden text | required | [ ] |
| G5 GNU & uutils compatibility (all upstream tests ported or excluded) | required | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |
