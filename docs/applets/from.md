# `from` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Claude |
| Milestone | M4 (minimal: FORMAT and FILE operands; the rest of this card in M6) |
| Kind | Source/Transform |
| Input | Bytes |
| Output | Rows |
| Compatible with (`gnu_ref`) | n/a (gvnix-native) |
| Upstream (`upstream`) | fresh |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Parse structured formats into rows: `from jsonl data.jsonl | …`, `cat x.csv | from csv`.

**M4 (minimal, owner 2026-11-14).** `from FORMAT [FILE…]` with FORMAT one of jsonl, ljsonl, csv, tsv, msgpack; FILEs (or stdin) are read in order and their bytes copied; the applet declares `output_format(args) = FORMAT` (04 §8) and the core decodes, infers the fields from the first 100 records, runs `--sql`/`--select`/`--out_*`, and writes `--emit`'s format (default: FORMAT). Bad input stops with the decoder's message (exit 1), per the owner's decision; `--on-error=skip|port` (M6) is the opt-in alternative. A key a record lacks is NULL (02 §2.1), so §7 pitfall 1 reads "NULL" in M4. The other flags of §2 are listed in `--help` and refused with "not supported yet" until M6 (`text`, arrow and parquet too).

## 1.1 Upstream reuse (08 §1.1)

- **Source:** none (gvnix-native). Fresh implementation; reuse shared helpers from the prelude. `UPSTREAM.md` just says "fresh" with the reason.
- **Tests:** none.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FORMAT` | jsonl, ljsonl, csv, tsv, msgpack, cbor, bson, text; arrow, parquet (feature `arrow`) |
| `FILE…` | operands |
| `--infer=N` | infer types from the first N rows (default 1000) |
| `--delimiter=C, --header/--no-header` | csv/tsv |
| `--flatten[=SEP]` | flatten nested objects into dotted fields |
| `--on-error=fail\|skip\|port` | bad records |

An explicit schema is the **core's** `--schema @NAME` (api-0.36, 02 §13.2), not one of `from`'s own flags.

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")` for them.

- xml, yaml streams (later)

## 4. Schema

Schema id: `gvnix.from@1`. Define it with `define_schema!` **in this order** (append-only).

| # | Field | Type | Cost | Platforms | Doc |
|---|---|---|---|---|---|
| 1 | `(dynamic)` | — | — | ALL | inferred or given; SchemaId = `gvnix.from@1#<hash>`; new fields appearing later → a new batch with a widened schema |

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | all fields of the inferred/given schema; projection pushdown skips unneeded parsing where the format allows |

### 4.2 Plan lowering

Scan with projection.

### 4.3 Pushdown support

Projection: yes (parquet column pruning, JSON lazy field parse).

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `from.read` | Read | Path(each operand) |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. Absent vs Null: a missing JSON key → Absent; `null` → Null.
2. Integers beyond i64 → F64 with a warning, or Str with `--strict`.
3. Bad records → `:err` with lineno.

When in doubt: `cargo xtask gnu-run from -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `from-jsonl` | jsonl basic | structured (skip_gnu) |
| `from-csv-header` | csv with header | structured (skip_gnu) |
| `from-tsv` | tsv | structured (skip_gnu) |
| `from-msgpack` | msgpack round-trip | structured (skip_gnu) |
| `from-ljsonl` | length-prefixed | structured (skip_gnu) |
| `from-bad-record` | malformed record: the records before it, then the decoder's message, exit 1 (M4; `--on-error` in M6) | structured (skip_gnu) |

M6 adds, with the rest of the card: `from-jsonl-nested` (nested → dotted, `--flatten`), `from-schema-widen` (a new field mid-stream, `--schema`/widening), `from-parquet` (feature arrow).

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `from-err-missing-file`, `from-err-permission`, `from-err-usage`, `from-auth-denied`, plus one `from-actions-<n>` case per row of §5
- structured (G6): `from-jsonl`, `from-describe`, `from-sql-1`, `from-sql-2`, `from-select`, `from-route`, `from-unknown-field`
- pipeline (G7): `from-middle-stage`, `from-early-close`, `from-bounded-mem`, `from-pipefail`, `from-cancel`, `from-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

n/a (gvnix-native). G5 is replaced by round-trip tests (e.g. `to` → `from`) and the structured suite.

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB (gvnix-native: no GNU baseline; record absolute numbers and keep them from regressing by more than 10%).

- `from jsonl {corpus:jsonl-1gb} --emit null`

## 11. Allowed extra dependencies

- `serde_json`
- `csv`
- `rmp-serde`
- arrow/parquet (feature)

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
