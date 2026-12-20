#!/usr/bin/env bash
# order-diff.sh — the differential for api-0.80's `OPTIONS_IN_ORDER` (04 §2, "Value
# errors before a later getopt error").
#
# What it enumerates, from `src-ref/gnu94/coreutils-9.4/src/tail.c`:
#   * every option whose value the `getopt_long` loop checks — `-c`/`--bytes` and
#     `-n`/`--lines` (`case 'c': case 'n':`, 2155-2165), `-s`/`--sleep-interval`
#     (2206-2213), `--pid` (2194-2196), `--follow` (`xargmatch`, 2169-2177) and
#     `--max-unchanged-stats` (2183-2188, checked on a cut only: the option itself
#     is out of scope, spec card §3) — in every spelling glibc accepts (short
#     separate, `--long value`, `--long=value`), with a value GNU refuses;
#   * each tail T that makes glibc's own loop fail: `-<a value-taking short
#     option with no value>` (`-c`, `-n`), `-Q` (unknown short), `--bogus`
#     (unknown long);
#   * four placements: option+value and the tail in front of an operand, the pair
#     behind it, the value before the operand and the tail after it, and the tail
#     first (the case where the core's getopt message must win, 04 §2).
#
# stdout, stderr and the exit code are compared, so a wrong order shows up even
# though every one of these runs exits 1.
#
# Why a script and not golden cases: the point is the cross-product (option spelling
# x bad value x tail x placement); the golden suite holds one case per shape
# instead (`tail-order-*` in tests/golden/errors.yaml). G5's gnu-diff matrix does
# not cover it either: it keeps the option order GNU's optstring implies and never
# puts a getopt error after a bad value.
#
# usage:  order-diff.sh [path-to-gvnix-binary] [path-to-gnu-tail]
# needs:  GNU coreutils 9.4 on the host (/usr/bin/tail, `--version` must say 9.4)
#         and gvnix built with tail linked: `cargo xtask` builds target/debug/gvnix
#         when every applet is linked into crates/gvnix-cli (this branch), or
#         target/debug/gvnix-dev on a branch where it is not (ws.rs:255-268).
#
# Scratch: only $REPO/target/scratch/order-diff.$$, removed on exit (nothing is left
# in TMPDIR, so `cargo xtask` must not name tail in its "tests left N entries" note).
set -u

REPO=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../../.." && pwd)
UB=${1:-}
if [ -z "$UB" ]; then
  UB=$REPO/target/debug/gvnix-dev
  [ -x "$UB" ] || UB=$REPO/target/debug/gvnix
fi
GNU=${2:-/usr/bin/tail}
[ -x "$UB" ] || { echo "no gvnix binary at $UB (build it first)"; exit 2; }
[ -x "$GNU" ] || { echo "no GNU tail at $GNU"; exit 2; }
case "$("$GNU" --version)" in
*"coreutils) 9.4"*) ;;
*) echo "$GNU is not GNU coreutils 9.4: $($("$GNU" --version) | head -1)"; exit 2 ;;
esac

SCRATCH=$REPO/target/scratch/order-diff.$$
mkdir -p "$SCRATCH"
trap 'rm -rf "$SCRATCH"' EXIT
cd "$SCRATCH" || exit 2
printf 'A\nB\nC\n' >f.txt
export LC_ALL=C.UTF-8 # GNU's ‘x’ quoting; the golden harness sets the same (exec.rs:126)

runs=0
differ=0

# Runs both sides on the same argv. gout/gerr/grc and uout/uerr/urc hold the three
# channels of each side; `exec -a tail` is what makes the reference print `tail:`.
one() { # $@ = argv
  gout=$(/usr/bin/env bash -c 'exec -a tail "$1" "${@:2}"' _ "$GNU" "$@" 2>e.g); grc=$?
  gerr=$(<e.g)
  uout=$("$UB" tail "$@" 2>e.u); urc=$?
  uerr=$(<e.u)
  runs=$((runs + 1))
  if [ "$gout" != "$uout" ] || [ "$gerr" != "$uerr" ] || [ "$grc" -ne "$urc" ]; then
    differ=$((differ + 1))
    printf 'DIFF %s\n' "$*"
    printf '  gnu  rc=%s out=%q err=%q\n' "$grc" "$gout" "$gerr"
    printf '  gvnix rc=%s out=%q err=%q\n' "$urc" "$uout" "$uerr"
  fi
}

F=f.txt
# O = the argv of the in-loop option with a value GNU refuses, T = the getopt
# tail; the four placements.
place() { # $@ = O tokens, then `--`, then T tokens
  local O=() tok
  while [ $# -gt 0 ] && [ "$1" != "--" ]; do O+=("$1"); shift; done
  shift
  local T=("$@")
  one "${O[@]}" "${T[@]}" "$F"
  one "${O[@]}" "$F" "${T[@]}"
  one "$F" "${O[@]}" "${T[@]}"
  one "${T[@]}" "${O[@]}" "$F"
}

# counts: -n/-c, the same three spellings glibc accepts, bad values x 5x 1g
for V in x 5x 1g; do
  place -n "$V" -- -c
  place --lines "$V" -- -c
  place --lines="$V" -- -Q
  place -c "$V" -- -n
  place --bytes "$V" -- -n
  place --bytes="$V" -- -Q
  # the unknown-long tail for both, behind an operand too
  place -n "$V" -- --bogus
  place -c "$V" -- --bogus
  place --lines="$V" "$F" -- --bogus
done
# -s / --sleep-interval: `xstrtod … && 0 <= s` (2206-2213): x, 5x, a negative
for V in x 5x -1; do
  place -s "$V" -- -c
  place --sleep-interval "$V" -- -Q
  place --sleep-interval="$V" -- --bogus
done
# --pid: `xdectoumax (optarg, 0, PID_T_MAX, …)` (2194-2196): x, a negative
for V in x -1; do
  place --pid "$V" -- -c
  place --pid="$V" -- -Q
  place --pid="$V" -- --bogus
done
# --follow: `xargmatch` (2169-2177) takes only the attached spelling
for V in bad NAME; do
  place "--follow=$V" -- -c
  place "--follow=$V" -- -Q
  place "--follow=$V" -- --bogus
done
# --max-unchanged-stats: the value is checked on a cut only (2183-2188)
for V in x; do
  place --max-unchanged-stats "$V" -- -Q
  place --max-unchanged-stats="$V" -- -c
  place --max-unchanged-stats="$V" -- --bogus
done

echo "order runs=$runs differ=$differ"
[ "$differ" -eq 0 ]
