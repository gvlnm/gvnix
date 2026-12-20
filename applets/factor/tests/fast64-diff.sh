#!/bin/bash
# fast64-diff.sh — job 302, reviewer's cross-check of the u64 factorizer
# (src/upstream/fast64.rs) against GNU's /usr/bin/factor, byte for byte.
#
# Families (each a few hundred numbers at most):
#   edges      0, 1, 2, 3, 4, 2^32±1, 2^63-1, 2^63, 2^63+1, 2^64-59 (prime),
#              2^64-1 (the task's 18446744073709551557 is the decimal spelling
#              of 2^64-59; it is in the list once), every power of two 2^1..2^63
#   shapes     squares and cubes of primes near 2^32 and near 2^21 (p², p³; the
#              2^32 cube is over 2^64 and takes the big path), and p·q with p, q
#              random primes in [2^31, 2^32) (seeded), including p = q
#   pseudo     strong pseudoprimes and Carmichael numbers, over 2^64 included
#              (the big path), plus p·(2p−1) with both prime near 2^31
#   big        3·k, 5·k and 7·k for the 50 largest k keeping the product below
#              2^64, and 200 seeded random odd n in [2^63, 2^64)
#
# The numbers are built by python3 (bash arithmetic is signed 64-bit and would
# wrap at 2^63); every factor run is under `timeout 10`, the file cap bounds
# the outputs. The same numbers go to both binaries through stdin; stdout,
# stderr and the exit code must be identical. Exits 0 when every family
# matches, 1 otherwise, 2 on a setup error.
#
#   usage: tests/fast64-diff.sh
#          GVNIX=<bin> tests/fast64-diff.sh   (default <root>/target/debug/gvnix-dev)
#          GNU=<bin>   tests/fast64-diff.sh   (default /usr/bin/factor)
set -u
ulimit -f 10240   # 512-byte blocks: 5 MB, far above any output here

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
GNU=${GNU:-/usr/bin/factor}
GVNIX=${GVNIX:-$root/target/debug/gvnix-dev}

for b in "$GNU" "$GVNIX"; do
    if [ ! -x "$b" ]; then
        echo "fast64-diff: no such binary: $b" >&2
        echo "build it first: cargo build --manifest-path target/xtask/gvnix-dev/Cargo.toml --target-dir target" >&2
        exit 2
    fi
done

diffs=0

# compare <family> <numbers...>: one stdin run of each binary, bytes and rc.
compare() {
    local name=$1; shift
    local n=$# gnu_out gv_out gnu_rc gv_rc
    gnu_out=$(printf '%s\n' "$@" | timeout 10 "$GNU" 2>&1); gnu_rc=$?
    gv_out=$(printf '%s\n' "$@" | timeout 10 "$GVNIX" factor 2>&1); gv_rc=$?
    if [ "$gnu_rc" -ge 124 ] || [ "$gv_rc" -ge 124 ]; then
        echo "$name: TIMEOUT (gnu rc=$gnu_rc, gvnix rc=$gv_rc)"
        diffs=$((diffs + 1))
    elif [ "$gnu_out" = "$gv_out" ] && [ "$gnu_rc" -eq "$gv_rc" ]; then
        echo "$name: $n numbers, 0 different (rc $gnu_rc)"
    else
        echo "$name: DIFFERENT (gnu rc=$gnu_rc, gvnix rc=$gv_rc)"
        diff <(printf '%s\n' "$gnu_out") <(printf '%s\n' "$gv_out") | head -n 40
        diffs=$((diffs + 1))
    fi
}

# Miller-Rabin for primality tests below (deterministic for n < 3.3·2^24 by the
# bases used; these are all much smaller, and only generate inputs, never compare).
gen() {
python3 - "$@" <<'EOF'
import random, sys
def is_prime(n):
    if n < 2: return False
    for p in (2,3,5,7,11,13,17,19,23,29,31,37):
        if n % p == 0: return n == p
    d, r = n - 1, 0
    while d % 2 == 0: d //= 2; r += 1
    for a in (2,3,5,7,11,13,17,19,23,29,31,37):
        x = pow(a, d, n)
        if x == 1 or x == n - 1: continue
        for _ in range(r - 1):
            x = x * x % n
            if x == n - 1: break
        else: break
        return False
    return True
def prime_at_least(n):
    n |= 1
    while not is_prime(n): n += 2
    return n
def rand_prime(lo, hi):
    return prime_at_least(random.randrange(lo, hi) | 1)
family = sys.argv[1]
if family == "edges":
    # 0..4 and the small edges, then every power of two 2^1..2^63
    nums = [0, 1, 2, 3, 4,
            2**32 - 1, 2**32 + 1,
            2**63 - 1, 2**63, 2**63 + 1,
            2**64 - 59, 2**64 - 1, 18446744073709551557]
    nums += [2**i for i in range(1, 64)]
elif family == "shapes":
    random.seed(20261209)
    p32 = prime_at_least(2**32 - 1000)   # near 2^32
    p21 = prime_at_least(2**21 - 100)    # near 2^21
    nums = [p32*p32, p32**3, p21*p21, p21**3]   # p32**3 is over 2^64: big path
    for i in range(10):
        p = rand_prime(2**31, 2**32)
        q = p if i % 5 == 0 else rand_prime(2**31, 2**32)   # p = q now and then
        nums.append(p * q)
elif family == "pseudo":
    random.seed(20261210)
    nums = [561, 1105, 1729, 2047, 3215031751, 2152302898747,
            3474749660383, 341550071728321, 3825123056546413051,
            318665857834031151167461]              # over 2^64: big path
    made = 0
    while made < 8:                                # p·(2p−1), both prime, p near 2^31
        p = rand_prime(2**31 - 5000, 2**31 + 5000)
        if is_prime(2 * p - 1):
            nums.append(p * (2 * p - 1))
            made += 1
elif family == "big":
    random.seed(20261211)
    nums = []
    for m in (3, 5, 7):
        kmax = (2**64 - 1) // m
        nums += [m * (kmax - i) for i in range(50)]   # 50 largest k, product < 2^64
    nums += [random.randrange(2**63, 2**64) | 1 for _ in range(200)]
print(" ".join(map(str, nums)))
EOF
}

# ---------------------------------------------------------------- edges
edges=$(gen edges) || { echo "fast64-diff: edge generation failed" >&2; exit 2; }
# shellcheck disable=SC2086
compare edges $edges

# --------------------------------------------------------------- shapes
shapes=$(gen shapes) || { echo "fast64-diff: shape generation failed" >&2; exit 2; }
# shellcheck disable=SC2086
compare shapes $shapes

# ---------------------------------------------------------------- pseudo
pseudo=$(gen pseudo) || { echo "fast64-diff: pseudoprime generation failed" >&2; exit 2; }
# shellcheck disable=SC2086
compare pseudo $pseudo

# ------------------------------------------------------------------- big
big=$(gen big) || { echo "fast64-diff: big-number generation failed" >&2; exit 2; }
# shellcheck disable=SC2086
compare big $big

echo "fast64-diff: $diffs different families"
[ "$diffs" -eq 0 ]