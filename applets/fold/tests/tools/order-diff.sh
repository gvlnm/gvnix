#!/usr/bin/env bash
# order-diff.sh — the differential for api-0.80's `OPTIONS_IN_ORDER` (04 §2, "Value
# errors before a later getopt error").
#
# What it enumerates, from `src-ref/gnu94/coreutils-9.4/src/fold.c`:
#   * every in-loop option whose value GNU checks inside its option loop —
#     `-w`/`--width` (fold.c:280-282 `case 'w': width = xdectoumax (optarg, …)`) and the
#     obsolete digit options (fold.c:269-279, `case '0'…'9'`, whose `optarg` is the rest
#     of the token with the digit put back in front of it) — with a value GNU refuses
#     (`x`, `5x`, `1g`, `-`, `0`, `18446744073709551607`, and the empty value);
#   * each tail T that makes glibc's own loop fail: `-w` (a value-taking short option
#     with no value after it), `-Q` (unknown short), `--bogus` (unknown long);
#   * four placements: the pair in front of an operand, the pair behind one, the value
#     before the operand and the tail after it, and the tail first (the case where the
#     core's getopt message must win, 04 §2).
#
# stdout, stderr and the exit code are compared, so a wrong order shows up even though
# every one of these runs exits 1.
#
# Why a script and not golden cases: the point is the cross-product (option spelling x
# bad value x tail x placement); the golden suite holds one case per shape instead
# (fold-order-* in tests/golden/errors.yaml). G5's gnu-diff matrix does not cover it
# either: it keeps the option order GNU's optstring implies and never puts a getopt
# error after a bad value.
#
# usage:  order-diff.sh [path-to-gvnix-binary] [path-to-gnu-fold]
# needs:  GNU coreutils 9.4 on the host (/usr/bin/fold, `--version` must say 9.4) and
#         gvnix built with fold linked: `cargo build -p gvnix-cli --bin gvnix`
#         (target/debug/gvnix), or target/debug/gvnix-dev on a branch where the applet
#         is not linked into crates/gvnix-cli yet (what `cargo xtask` builds).
#
# Scratch: only $REPO/target/scratch/order-diff.$$, removed on exit (nothing is left in
# TMPDIR, so `cargo xtask` must not name fold in its "tests left N entries" note).
set -u

REPO=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../../.." && pwd)
UB=${1:-}
if [ -z "$UB" ]; then
  UB=$REPO/target/debug/gvnix-dev
  [ -x "$UB" ] || UB=$REPO/target/debug/gvnix
fi
GNU=${2:-/usr/bin/fold}
[ -x "$UB" ] || { echo "no gvnix binary at $UB (build it first)"; exit 2; }
[ -x "$GNU" ] || { echo "no GNU fold at $GNU"; exit 2; }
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
# channels of each side; `exec -a fold` is what makes the reference print `fold:`.
one() { # $@ = argv
  gout=$(/usr/bin/env bash -c 'exec -a fold "$1" "${@:2}"' _ "$GNU" "$@" 2>e.g); grc=$?
  gerr=$(<e.g)
  uout=$("$UB" fold "$@" 2>e.u); urc=$?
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
# -w/--width in glibc's three spellings, a refused value, and each getopt tail.
for V in x 5x 1g - 0 18446744073709551607 ''; do
  for T in -w -Q --bogus; do
    # the pair in front of an operand
    one "-w" "$V" "$T" "$F"
    one "--width" "$V" "$T" "$F"
    one "--width=$V" "$T" "$F"
    # the pair behind an operand (glibc permutes: the value is reached first)
    one "$F" "-w" "$V" "$T"
    one "$F" "--width" "$V" "$T"
    one "$F" "--width=$V" "$T"
    # the value before the operand, the tail after it
    one "-w" "$V" "$F" "$T"
    one "--width" "$V" "$F" "$T"
    one "--width=$V" "$F" "$T"
    # the tail first: GNU reports its own getopt error, never the value
    one "$T" "-w" "$V" "$F"
    one "$T" "--width" "$V" "$F"
    one "$T" "--width=$V" "$F"
  done
done

# the obsolete digit form: the value is the token itself (fold.c:269-279)
for O in -0 -5x -18446744073709551607 -2b; do
  for T in -w -Q --bogus; do
    one "$O" "$T" "$F"
    one "$F" "$O" "$T"
    one "$O" "$F" "$T"
    one "$T" "$O" "$F"
  done
done

echo "order runs=$runs differ=$differ"
[ "$differ" -eq 0 ]
