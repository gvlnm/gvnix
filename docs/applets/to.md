# `to` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M6 |
| Kind | Sink |
| Input | Rows |
| Output | Bytes / files |
| Compatible with (`gnu_ref`) | n/a (gvnix-native) |
| Upstream (`upstream`) | fresh |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `err` (data goes to the FILE/URI sink) |
| Initial version | 0.1.0 |

## 1. Purpose

Owner, 2026-12-02: M6-lite for release 0.1 (Qwen; the core part is api-0.112, Claude).


Serialize rows into a format or file: `… | to csv out.csv`, `… | to jsonl --compress=zstd
out.jsonl.zst`. The formats are the `--emit` encoders, so `to csv f.csv` writes exactly what
`… --emit csv > f.csv` writes; `to` adds the file, compression and the safety around them.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** none (gvnix-native). Fresh implementation over the core: `gvnix_applet_api::formats`
  (api-0.112: `encoder(name, schema)`, `ENCODERS`, `Compress`, `compress_writer`, whose
  `finish()` must be called), `io.input().schema()` and `.rows()` for the rows, `ctx.fs()` for
  the file. Never encode by hand and never use `serde_json`/`csv` directly: the core encoders
  are the contract. `UPSTREAM.md` says "fresh: gvnix-native".
- **Tests:** none.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FORMAT` | one of `formats::ENCODERS` except `text`: jsonl, ljsonl, csv, tsv, msgpack, cbor, bson. Required; an unknown name is a usage error naming the list |
| `[FILE]` | default stdout (`-` too). A FILE is written to a temporary file in its directory and renamed into place at the end; on an error or a cancel the temporary file is removed and FILE is untouched (pitfall 2) |
| `--compress=zstd\|gzip\|none` | default `none`; never inferred from FILE's name |
| `--header` / `--no-header` | csv/tsv: the header line (default on); a usage error with other formats |
| `--force` | overwrite an existing FILE (without it: `to: FILE: File exists`, exit 1) |

## 3. Flags — out of scope (pilot)

After release 0.1 (owner, 2026-12-02): `arrow`, `parquet` (and their `--batch=N`), URI sinks
(`s3://`, ports), `--union` (a CSV over rows whose schema changes). Refuse each with
`UsageError::unsupported` naming it.

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | consumes rows; no row output |

### 4.2 Plan lowering

Sink.

### 4.3 Pushdown support

Projection: none (writes what it receives).

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `to.write` | Write | Path(FILE) or the port URI's actions |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. Schema changes mid-stream: jsonl/ljsonl/msgpack/cbor/bson just continue (each row is
   self-describing); csv/tsv stop with `to: the input's fields changed at row N (csv has one
   header)`, exit 1, and FILE is not written (pitfall 2).
2. Flush and `finish()` the compressor on end of input, then rename; a partial file never
   appears under FILE's name (cancel, closed input, an encoder error, a full disk).
3. Text input (a plain byte stream) is rows of `gvnix.text@1` (`line`, `lineno`): `seq 3 | to
   jsonl` writes `{"line":"1","lineno":1}` … as `--emit jsonl` does.
4. Output to stdout is a byte stream: a closed downstream ends `to` quietly (`Flow::Stop`).

When in doubt: `cargo xtask gnu-run to -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `to-jsonl` | rows → jsonl | structured (skip_gnu) |
| `to-csv` | rows → csv | structured (skip_gnu) |
| `to-roundtrip` | `… \| to jsonl f; from jsonl f` gives the same rows (also ljsonl, msgpack, csv) | structured (skip_gnu) |
| `to-file-atomic` | a cancelled `to f` leaves no `f` and no temporary file | pipeline |
| `to-exists` | FILE exists without `--force`: exit 1 | errors |
| `to-compress` | `--compress=zstd` | structured (skip_gnu) |
| `to-schema-change-csv` | error case | structured (skip_gnu) |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `to-err-missing-file`, `to-err-permission`, `to-err-usage`, `to-auth-denied`, plus one `to-actions-<n>` case per row of §5
- structured (G6): `to-jsonl`, `to-describe`, `to-sql-1`, `to-sql-2`, `to-select`, `to-route`, `to-unknown-field`, `to-structured-input`
- pipeline (G7): `to-middle-stage`, `to-early-close`, `to-bounded-mem`, `to-pipefail`, `to-cancel`, `to-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

n/a (gvnix-native). G5 is replaced by round-trip tests (e.g. `to` → `from`) and the structured suite.

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB (gvnix-native: no GNU baseline; record absolute numbers and keep them from regressing by more than 10%).

- `from jsonl {corpus:jsonl-1e6} | to csv out.csv` and the same with `--compress=zstd`
  (absolute numbers recorded, `wall_recorded_only` until a baseline exists).

## 11. Allowed extra dependencies

None: the encoders and compressors come from `gvnix_applet_api::formats` (api-0.112).

## 12. Gate checklist

Copy this into the PR. Every box must be checked (or marked n/a/waived exactly as stated here).

| Gate | Applies | Status |
|---|---|---|
| G0 Spec ready | required | [ ] |
| G1 Build (Linux + check Win/macOS) | required | [ ] |
| G2 Lint & conventions | required | [ ] |
| G3 Unit tests + ≥85% coverage | required | [ ] |
| G4 Golden text | structured golden instead | [ ] |
| G5 GNU & uutils compatibility (all upstream tests ported or excluded) | n/a (gvnix-native): round-trip and spec tests instead | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | self-review + owner spot check | [ ] |
