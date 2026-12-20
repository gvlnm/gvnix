#!/bin/bash
# Differential for 0.1.6 (api-0.80): option value errors in GNU's order (04 §2).
#
# For every option whose value GNU `sort` checks INSIDE its getopt loop (NOTES.md
# lists both sides with sort.c file:line), given its bad value V and each tail
# T in {-t (a value-taking short option with no value), -Q, --bogus}, the
# arguments are run bare, behind an operand, and in front of an operand
# (for `-o` the value-taking tail is `-t`, for `-t` it is `-o`; the `-o` case
# is `-o a -o b`, its "bad value" the second, different one):
# `/usr/bin/sort` (host GNU 9.4, run as argv[0]=sort) vs the gvnix binary.
# stdout, stderr and the exit code must be identical. The last line is
# `order runs=N differ=0`.
#
# usage: order-check.sh [path-to-gvnix-binary]
# needs: /usr/bin/sort (GNU coreutils 9.4) and the gvnix binary xtask built:
# target/debug/gvnix-dev when an applet is not linked into gvnix-cli; `sort` is
# (merged), so target/debug/gvnix carries the same code — the script prefers
# gvnix-dev and falls back to gvnix.
set -u
ROOT=$(cd "$(dirname "$0")/../../../.." && pwd) # applets/sort/tests/tools -> repo root
UB=${1:-}
if [ -z "$UB" ]; then
  UB=$ROOT/target/debug/gvnix-dev
  [ -x "$UB" ] || UB=$ROOT/target/debug/gvnix
  [ -x "$UB" ] || { echo "no gvnix binary: build it (cargo build -p gvnix-cli) or pass a path"; exit 1; }
fi
S=$ROOT/target/scratch/order-check.$$
rm -rf "$S"; mkdir -p "$S"
trap 'rm -rf "$S"' EXIT
: > "$S/f.txt" # the operand, empty
export LC_ALL=C.UTF-8 # GNU's measured locale

RUNS=0
DIFF=0
run() { # one case: the whole argument vector
  local rc
  bash -c 'exec -a sort /usr/bin/sort "$@"' _ "$@" </dev/null >"$S/g.out" 2>"$S/g.err"
  echo $? >"$S/g.rc"
  "$UB" sort "$@" </dev/null >"$S/u.out" 2>"$S/u.err"
  echo $? >"$S/u.rc"
  RUNS=$((RUNS + 1))
  if cmp -s "$S/g.out" "$S/u.out" && cmp -s "$S/g.err" "$S/u.err" && [ "$(<"$S/g.rc")" = "$(<"$S/u.rc")" ]; then
    return
  fi
  printf 'DIFF %s\n' "$*"
  printf '  gnu rc=%s out=%q err=%q\n' "$(<"$S/g.rc")" "$(cat "$S/g.out")" "$(cat "$S/g.err")"
  printf '  ubx rc=%s out=%q err=%q\n' "$(<"$S/u.rc")" "$(cat "$S/u.out")" "$(cat "$S/u.err")"
  DIFF=$((DIFF + 1))
}

# V: option + bad value; T: a value-taking short with no value, or an unknown
# option. Pairs follow args.rs/NOTES.md: -k (4514), -t (4593), -S (4590→1384),
# --batch-size (4570→1330), --parallel (4623→1445), --sort (4466), --check
# (4488), -o -o (4573), --random-source --random-source (4579), -c -C (4493),
# +POS1 -POS2 (case 1, 4419).
VS=(
  '-k 0'
  '-t ab'
  '-S 1y'
  '--batch-size=1'
  '--parallel=0'
  '--sort=foo'
  '--check=foo'
  '-o a -o b'
  '--random-source=x --random-source=y'
  '-c -C'
  '+1 -2y'
  # 0.1.6 round 2: a KEYDEF that is not a field position (the four measured
  # arguments' shape), and xstroumax's suffix kind -- both must win at their own
  # position, and the tail after them must never be what is printed.
  '-k nope'
  '-k in -k -s'
  '-S 99999999999999999999999x'
  '-S 1Qb'
  '--batch-size=1K'
  '--parallel=1.0'
)
for v in "${VS[@]}"; do
  case "$v" in '-t '*) val=-o;; '-o '*) val=-t;; *) val=-t;; esac
  for t in "$val" -Q --bogus; do
    # split V into words, then the tail
    read -ra head <<<"$v"
    args=("${head[@]}" "$t")
    run "${args[@]}"
    run "${args[@]}" "$S/f.txt"
    run "$S/f.txt" "${args[@]}"
  done
done
echo "order runs=$RUNS differ=$DIFF"
[ "$DIFF" = 0 ]
