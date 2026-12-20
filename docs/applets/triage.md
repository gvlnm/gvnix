# `triage` — Applet Spec Card

> Renamed from `route` on 2026-12-08 (owner): `route` is the routing-table command of net-tools, the BSDs, macOS and Windows, and gvnix may want a compatible one later. `triage` names what the stage does: it sorts each row into the first port whose condition holds.

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M6 |
| Kind | Transform |
| Input | Either |
| Output | Rows/Bytes to ports |
| Compatible with (`gnu_ref`) | n/a (gvnix-native) |
| Upstream (`upstream`) | fresh |
| Platforms | ALL |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err`, plus every `--out_<P>`/`--err_<P>` port |
| Initial version | 0.1.0 |

## 1. Purpose

A standalone routing stage, the front end of the `Route` plan node: `… | triage --out_Big='size > 1M' --port Big=big.jsonl`.

Owner, 2026-12-02: M6-lite for release 0.1, Qwen. **`triage` itself only passes its input
through, row for row**; the routing is the core's: `--out_<P>=COND`, `--err_<P>=COND`,
`--port P=URI` and `--routes=@file.yaml` are reserved options (04 §8) that every applet
already has, applied by the runner to what the stage emits. So `triage` is `cat` for rows.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** none (gvnix-native). Fresh: `describe` returns the upstream schema
  (`input[0]`, the schemas `describe` receives) as its own, all fields present; `run` reads
  `io.input().rows()` and emits each row's values unchanged (`emit_values`); a byte stream
  arrives as `gvnix.text@1` rows and leaves as them. Do not parse, define or apply the routing
  options: never name them in `command()` (`lint-applet` refuses it). `UPSTREAM.md` says
  "fresh: gvnix-native".
- **Tests:** none.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `--out_<P>=COND, --err_<P>=COND`, `--port`, `--routes=@file.yaml` | the core's reserved options (04 §8), as on every applet: nothing to implement, only goldens to write |
| `--mode=first` | `triage`'s own option, the default and the only value in the pilot |

## 3. Flags — out of scope (pilot)

Keep these visible in `--help`, but `parse()` must return `UsageError::unsupported("<flag>")` for them.

- `--mode=all|goto` (F8)
- `--matcher=radix|aho|regexset|hash` (F8)

## 4. Schema

The upstream schema, unchanged (`input[0]`); for a byte stream, `gvnix.text@1`.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | pass-through of the input schema |

### 4.2 Plan lowering

`Route` node.

### 4.3 Pushdown support

Pass-through; the triage condition fields are pushed upstream.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `triage.read` | Read | None (port actions come from the port URIs) |

## 6. Platform notes

None.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match)

1. Every row goes to exactly one port (the first condition that holds; the rest to `out`).
2. Ports must be bound (plan-time error otherwise): the core's message, copied into the golden.
3. `triage` with no routing options is a pass-through: `ls -l | triage` prints what `ls -l`
   prints (text) and `ls -l | triage --emit jsonl` the rows.
4. No GNU reference: the expected outputs are written by hand from the core's documented
   behaviour (04 §8, 02 §7) and checked by running them (skip_gnu, reviewed by Claude).

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `triage-two-ports` | two conditions + default | structured (skip_gnu) |
| `triage-first-wins` | overlapping conditions | structured (skip_gnu) |
| `triage-err-port` | error records | structured (skip_gnu) |
| `triage-unbound` | plan-time error | structured (skip_gnu) |
| `triage-plus-reserved` | `+=` rejected | structured (skip_gnu) |

The scaffold also generates the standard cases below; fill them in, don't delete them:

- errors (G8): `triage-err-usage`, `triage-auth-denied`, plus one `triage-actions-<n>` case per row of §5
- structured (G6): `triage-jsonl`, `triage-describe`, `triage-sql-1`, `triage-sql-2`, `triage-select`, `triage-route`, `triage-unknown-field`, `triage-structured-input`
- pipeline (G7): `triage-middle-stage`, `triage-early-close`, `triage-bounded-mem`, `triage-pipefail`, `triage-cancel`, `triage-panic-isolation`
- edge (G9): generated by `xtask` (empty, no-trailing-newline, 64 MiB line, invalid UTF-8, NUL, weird file names, FIFO, read-only target)

## 9. GNU differential matrix (G5)

n/a (gvnix-native). G5 is replaced by round-trip tests (e.g. `to` → `from`) and the structured suite.

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU, peak RSS ≤ 2× GNU + 8 MiB (gvnix-native: no GNU baseline; record absolute numbers and keep them from regressing by more than 10%).

- `seq 1 10000000 | triage --out_A='line < 1000' --out_B='line < 100000' --port A=/dev/null --port B=/dev/null > /dev/null` (absolute numbers, `wall_recorded_only`).

## 11. Allowed extra dependencies

None beyond `gvnix-applet-api` and its re-exports.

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
