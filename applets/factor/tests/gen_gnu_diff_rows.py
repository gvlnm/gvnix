#!/usr/bin/env python3
"""Regenerate the three big-random rows of tests/gnu-diff.yaml (spec card §9, corrected).

The rows of gnu-diff.yaml come from ONE fixed-seed stream (seed 20261206, Python's
Mersenne Twister via `random.seed`), consumed in row order:

  1. 1000 x random.getrandbits(32) + 1        (below 2^32;  row kept as-is, 1000)
  2. 1000 x random.getrandbits(64) + 1        (below 2^64;  row kept as-is, 1000)
  3. 1000 x random.getrandbits(127) + 1       (below 2^127; REGENERATED, first 100 fast)
  4. 1000 x random.randrange(2**127, 2**128)  ([2^127, 2^128); REGENERATED, first 100 fast)
  5. 1000 x random.randrange(10**29, 10**40)  (30-40 digits; REGENERATED, first 100 fast)

Rows 3-5 were 1000 numbers too, but GNU itself needs seconds to minutes for most of
them (card §9, corrected 2026-12-08), so a row never finishes and compares nothing.
Card §9 now says: keep the FIRST 100 numbers of the same sequence that GNU factors in
under 0.05 s each. This script applies that filter at generation time only: for each
number, in sequence order, it runs `timeout 0.05 factor N` (the host's GNU factor, one
process per number) and keeps the number when factor finishes within the bound. It
stops each row at 100 kept numbers and prints the number of numbers skipped (tested
and rejected) before that, which the yaml comment records.

Usage (from the repository root):

    python3 applets/factor/tests/gen_gnu_diff_rows.py

It prints the three rows as YAML operand lists plus the skipped counts; paste them
into tests/gnu-diff.yaml (and the `-h` twins). The 2^32 and 2^64 rows are unchanged.
"""

import random
import subprocess
import sys

SEED = 20261206
KEEP = 100          # numbers to keep per row (card §9)
GNU_BOUND_S = 0.05  # `timeout 0.05 factor N`


def stream(seed: int = SEED):
    """The fixed-seed sequence, in row order. Returns generators per row."""
    random.seed(seed)
    row32 = (random.getrandbits(32) + 1 for _ in range(1000))
    row64 = (random.getrandbits(64) + 1 for _ in range(1000))
    row127 = (random.getrandbits(127) + 1 for _ in range(1000))
    row128 = (random.randrange(2**127, 2**128) for _ in range(1000))
    row40 = (random.randrange(10**29, 10**40) for _ in range(1000))
    return row32, row64, row127, row128, row40


def gnu_fast(n: int) -> bool:
    """True when GNU factor factors n in under GNU_BOUND_S seconds."""
    try:
        r = subprocess.run(["timeout", str(GNU_BOUND_S), "factor", str(n)],
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    except OSError as e:
        sys.exit(f"cannot run GNU factor ({e}); run this on the ubox host")
    return r.returncode == 0


def first_fast(gen, label: str):
    """Consume the row's sequence in order; keep the first KEEP GNU-fast numbers.

    Skips numbers that fail the 0.05 s bound; stops at KEEP kept. Returns (kept, skipped).
    """
    kept, skipped, tested = [], 0, 0
    for n in gen:
        tested += 1
        if gnu_fast(n):
            kept.append(n)
            if len(kept) == KEEP:
                break
        else:
            skipped += 1
    else:
        sys.exit(f"{label}: ran out of the sequence with only {len(kept)} kept")
    return kept, skipped, tested


def yaml_row(nums) -> str:
    return "[" + ", ".join(f'"{n}"' for n in nums) + "]"


def main():
    _r32, _r64, r127, r128, r40 = stream()
    out = []
    for label, gen in (("below 2^127", r127), ("[2^127, 2^128)", r128),
                       ("30-40 digits", r40)):
        kept, skipped, tested = first_fast(gen, label)
        print(f"# {label}: kept {len(kept)} (first of the sequence GNU factors in "
              f"<{GNU_BOUND_S} s), skipped {skipped} of {tested} tested before that",
              file=sys.stderr)
        out.append(yaml_row(kept))
        out.append(yaml_row(["-h"] + kept))
    print("\n".join(out))


if __name__ == "__main__":
    main()