# `sha512sum` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 |
| Kind | Transform |
| Input | Either |
| Output | rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/sha512sum` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag `0.12.0`; `vendor/uutils-coreutils/src/uu/sha512sum`). Behaviour reference: GNU coreutils 9.4 |
| Platforms | ALL |
| `bounded_memory` | true (inputs are streamed through the digest) |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Print or check SHA512 digests. All of the work is the core's `gvnix_applet_api::checksum` (api-0.110, built by Claude before this job starts): the algorithm (`checksum::Algo`), digesting the inputs, the output lines (GNU, `--tag`, escaping of `\` and newline in names, `-z`), and the whole `-c` engine (list parsing in GNU and BSD form, the verdicts, the warnings and their counts, `--ignore-missing`, `--quiet`, `--status`, `--strict`, `-w`). The applet is a thin wrapper: its arguments, its `AppletMeta`, its schema and `checksum::run(…)`. `applets/sha256sum` is the model of the behaviour (it moves onto the same module as 0.1.x).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/sha512sum/` (vendored 2026-12-01 at the pinned commit). Reuse is the first choice; where it differs from GNU 9.4 on a `gnu-run` check, GNU wins and `UPSTREAM.md` says what changed.
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_sha512sum.rs` (and `tests/fixtures/sha512sum/` when it exists): port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FILE…` | operands; none or `-`: standard input |
| `-b, --binary` / `-t, --text` | the mode marker (` *` / `  `); no effect on the digest on GNU/Linux |
| `-c, --check` | verify a checksum list (GNU or BSD lines) |
| `--tag` | BSD-style output: `ALGO (FILE) = HASH` |
| `-z, --zero` | NUL after each line, no name escaping |
| `--ignore-missing`, `--quiet`, `--status`, `--strict`, `-w, --warn` | check-mode options |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Schema id: `coreutils.sha512sum@1`. Define it with `define_schema!` **in this order** (append-only), as `sha256sum`'s.

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `file` | Path | Free | ALL |  |
| 2 | `hash` | Str | Free | ALL | the digest as printed (hex, or base64 with `--base64`) |
| 3 | `algo` | Str | Free | ALL | the algorithm's name (`md5`, `sha1`, …, `blake2b-256`) |
| 4 | `status` | Str | Free | ALL | check mode: OK / FAILED / missing |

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
| always | `sha512sum.read` | Read | Path(each operand; in `-c`, each listed file) |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured in the reference image, 2026-12-01)

1. `printf abc > f; sha512sum f` prints `ddaf35a193617abacc417349ae20413112e6fa4e…a54ca49f (128 hex digits)  f` (two spaces; ` *` with `-b`). `--tag`: `SHA512 (f) = ddaf35a193617abacc417349ae20413112e6fa4e…a54ca49f (128 hex digits)`.
2. A name with `\` or a newline: the name is escaped and the line starts with `\` (as `sha256sum`); `-z` turns that off.
3. `-c`: `f: OK` / `f: FAILED` / `f: FAILED open or read`, then the stderr summary (`sha512sum: WARNING: 1 computed checksum did NOT match`); exit 1 on any failure. Lists in GNU or BSD form are both read; `--strict` and `-w` handle malformed lines as `sha256sum` does.
4. These are `sha256sum`'s behaviours with another algorithm: anything not listed here, measure against `sha512sum` and compare with `sha256sum`'s goldens.

When in doubt: `cargo xtask gnu-run sha512sum -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `sha512sum-basic` | one file | text |
| `sha512sum-stdin` | stdin | text |
| `sha512sum-multi` | two files | text |
| `sha512sum-binary` | `-b` | text |
| `sha512sum-tag` | `--tag` | text |
| `sha512sum-c-ok` | `-c` all OK | text |
| `sha512sum-c-fail` | `-c` mismatch | text |
| `sha512sum-c-bsd` | `-c` of a `--tag` list | text |
| `sha512sum-c-missing` | `--ignore-missing` | text |
| `sha512sum-c-status` | `--status` | text |
| `sha512sum-escaped-name` | a name with a newline | text |
| `sha512sum-z` | `-z` | text |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff sha512sum` runs the golden set against the standard corpus.

Also run the ported upstream tests (`cargo xtask uutils-tests sha512sum`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `sha512sum {corpus:random-1mib}x100`

## 11. Allowed extra dependencies

None beyond `gvnix-applet-api` and its re-exports: the hash is the core's (`checksum`, RustCrypto crates owned by the core).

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
