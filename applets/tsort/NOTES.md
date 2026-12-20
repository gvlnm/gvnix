# `tsort` notes

Behaviour reference: GNU coreutils **9.4** (`docs/applets/tsort.md`: "Compatible with GNU
coreutils 9.4"; the reference image's `tsort --version` says `tsort (GNU coreutils) 9.4`).
Everything measured below was measured with `cargo xtask gnu-run tsort -- …` and
`cargo xtask gvnix-run tsort -- …` in the pinned container, or with the binaries of this
worktree directly (`target/debug/gvnix-dev`, `target/x86_64-unknown-linux-gnu/release/gvnix-dev`),
on 2026-12-03. C sources quoted from `coreutils-9.4/src/tsort.c`.

## The order the nodes come out in

Three details of `tsort.c`'s Algorithm T decide which *valid* order `tsort` prints, and each of
them is a golden case rather than a comment, because a different-but-correct topological order
is a behavioural difference:

| GNU | where | pinned by |
|---|---|---|
| the initial queue is the node list in `strcmp` order of the names, not first-seen order | `tsort.c`'s `add_node` keeps the list ordered by `strcmp`; T1 | `tsort-name-order` (`a` before `aa`), `tsort-two-chains` (`x z y w`, not `x y z w`) |
| after a node leaves the queue its successors are **prepended** to the queue (`record_relation`) | T2/T3 | `tsort-branch`, `tsort-queue-order`, `tsort-fan` |
| when the queue empties, T4 rescans **every** node for a zero-predecessor one; a broken loop restarts that scan | T4, T8 | `tsort-loop-with-independent`, `tsort-two-loops`, `tsort-cycle-tail`, `tsort-loop-chain` |
| a loop is found by walking the `qlink` chain from the queued node and retracing it, so the members come out in chain order and one report covers the whole walk | `detect_loop`, `print_loop` | `tsort-loop`, `tsort-cycle3`, `tsort-edge-cycles-sharing-a-node`, `tsort-err-loop-names-are-bytes` |

Upstream is different in the first three of these (UPSTREAM.md difference 4), which is why
`upstream/graph.rs` is GNU's walk on upstream's data structures.

## Timing: the slope of a pure cycle

A single cycle through all *N* nodes is quadratic in both implementations — T8 breaks one loop,
then T4 rescans the whole node set and finds the next zero-predecessor node, for each member.
Wall time for `tsort <cycle-N.txt>`, same files, same machine:

| N | GNU 9.4 (container, `-O2`) | gvnix, release (static) | gvnix, debug (what `cargo test` runs) |
|---|---|---|---|
| 25 000 | 2.4 s | 0.69 s | — |
| 50 000 | 11.2 s | 2.64 s | 129.3 s |
| 100 000 | 85.2 s | 14.4 s | not finished at 300 s (killed) |

GNU's timings include the container's start and `xtask`'s overhead (about 1.5 s of the 2.4 s);
the peak RSS of the release build at 100 000 was 15 MiB. Two things this settles:

- our constant is not the problem — the released build is ~6× faster than the reference on the
  same quadratic shape;
- `test_long_loop_no_stack_overflow` is ported at 3 000 nodes rather than upstream's 100 000
  because the ported suite runs a debug build, where 100 000 would take over five minutes, and
  the reference itself needs 85 s at that size. The shape the test guards (a loop containing
  every node, reported iteratively) is unchanged at 3 000.

## Memory: what is held

`bounded_memory` is false (spec card §1, §11) and cannot be otherwise: no node is printable
before the last token is read. What a run holds is every distinct name (one copy, in a byte
arena whose lookup table is dropped as soon as the input ends) and, per node, a predecessor
count and a successor list. G10's row (`benches/bench.yaml`, 1 000 000 tokens = 500 000
relations, 1 000 000 nodes) measures it: **75 684 KiB for gvnix against GNU's 111 104 KiB**, and
0.74× GNU's wall time. Nothing in `src/` buffers output: nodes are written as T2/T3 produces
them, so a stage that stops downstream is noticed mid-print (`tsort-early-close`).

## Known differences from GNU

### 1. `--help` and `--version` print gvnix's text

`gvnix tsort --help` prints the GNU-shaped usage line and option list (`Usage: tsort [OPTION]
[FILE]`, `--help`, `--version`) with gvnix's wording around it; `--version` prints
`tsort (gvnix 0.1.0)` and gvnix's warranty notice and "Written to match GNU coreutils 9.4, from
uutils/coreutils". 08 §2: the texts are gvnix's, always. Everything about *when* they are
printed is GNU's: glibc's option-loop order, so the first `--help`/`--version` seen there wins
over an invalid option or an extra operand, `--` ends the options, and an option after an
operand still acts (`tsort-err-help-ends-options`, `tsort-err-version-ends-options`,
`tsort-err-help-after-two-operands`, `tsort-err-dashdash-help-is-a-file`).

### 2. What happens when the downstream stops, and on a signal

A `tsort` stage inside a pipeline is a gvnix stage, not a `fork`/`exec`'d process: when the
consumer goes away the stage stops writing and the core decides the exit status
(`tsort-early-close`, `tsort-cancel`, `tsort-panic-isolation` — all `skip_gnu`, since GNU's
answer is `SIGPIPE` death of one process and there is no panic isolation to compare). Run on
its own, with a plain stdout, the behaviour is GNU's.

### 3. Nothing else

`tests/golden/` holds 102 cases in the four comparable suites (`text` 35, `errors` 31, `edge`
21, `pipeline` 15); 89 of them were recorded from the reference
(`cargo xtask golden tsort --record-from-gnu`), and the 13 that were not are the gvnix-feature
and volume cases marked `skip_gnu`: the four `tsort-actions-*` and `tsort-auth-denied`, six
pipeline cases (`tsort-early-close`, `tsort-cancel`, `tsort-pipefail`, `tsort-pipefail-loop`,
`tsort-panic-isolation`, `tsort-volume-million-tokens`) and `tsort-edge-million-tokens`. The 14 `structured` cases are gvnix-only by
nature (`--emit`, `--sql`, `--select`, routing have no GNU counterpart). Beyond them,
`cargo xtask gnu-diff tsort` compares the two implementations over 10 corpus items × 31
argument vectors, each with the item on stdin and as the `input` operand.

## Deliberate deviations (approved by Claude)

None approved yet. The candidates are the four adapted upstream test expectations and the size
clamp (UPSTREAM.md, "Excluded upstream tests"); they are asked about below rather than asserted
here.

## Open questions for review

1. **Adapting an upstream test to the reference.** Four of the 25 ported tests assert the
   reference's answer instead of upstream's (`-h`/`-V` are refused; `extra operand ‘g’` has
   `quote()`'s quotes), and one is run at 3 000 nodes instead of 100 000. `cargo xtask
   uutils-tests tsort` counts all 25 as ported. Is that the right reading of 08 §4 step 9.2 for
   a test whose premise (an option GNU does not have) cannot hold here?
2. **`--in` and a FILE operand.** `--in jsonl` decodes the *stage input*; a FILE operand is
   read raw, so its JSON lines are tokenized as text. That is the core's rule (as in `rev`'s
   page), but `tsort` is the first applet whose operand is *data*, so the asymmetry is more
   visible here. USAGE.md §5 documents what happens; should it instead be raised as a contract
   question?
3. **`lineno` never present.** Spec card §4.1 says so and `tsort-describe`, `tsort-jsonl*`
   pin it, but it makes `tsort` the first applet in the tree whose schema has `lineno` in the
   schema and permanently absent from the present mask. Correct as designed, or should the
   schema drop `lineno` (which the shared `gvnix.text@1` does not allow)?
4. **The bench input.** `benches/bench.yaml` measures `numbers-1e6` (a matching of 500 000
   edges) because no corpus item is a DAG; the ask for one is `CONTRACT_REQUEST.md` §1. The
   row passes with room (x0.74 wall, 75 MiB against 111 MiB), so nothing is blocked — is the
   substitution acceptable until the item exists?
5. **The two million-token cases.** `tsort-edge-million-tokens` and
   `tsort-volume-million-tokens` are `skip_gnu: true` and pin the exit code only (a million
   lines of expectation is not worth a golden). Is a "the shape is right" check (node count,
   first and last line) wanted there instead?
