#!/usr/bin/env bash
# order-diff.sh — the differential for api-0.80's `OPTIONS_IN_ORDER` (04 §2, "Value errors
# before a later getopt error").
#
# What it enumerates, from `src-ref/gnu94/coreutils-9.4/src/head.c`:
#   * every in-loop option whose value GNU checks inside its option loop —
#     `-c`/`--bytes` (head.c:1034-1039) and `-n`/`--lines` (head.c:1042-1047), in all three
#     spellings glibc accepts (`-n x`, `--lines x`, `--lines=x`) — with a value GNU refuses
#     (`x`, `5x`, `1g`, `-`, `=5`, and the empty value);
#   * each tail T that makes glibc's own loop fail: `-<a value-taking short option with no
#     value>` (`-c`/`-n`, the other one), `-Q` (unknown short), `--bogus` (unknown long);
#   * four placements: the option before the tail and both before an operand, the pair
#     behind an operand, the option before an operand and the tail after it, and the tail
#     first (the case where the core's getopt message must win, 04 §2).
#
# stdout, stderr and the exit code are compared, so a wrong order shows up even though
# every one of these runs exits 1.
#
# Why a script and not golden cases: the point is the cross-product (option spelling x bad
# value x tail x placement), 432 argv vectors; the golden suite holds one case per shape
# instead (head-order-* in tests/golden/errors.yaml). G5's gnu-diff matrix does not cover
# it either: it keeps the option order GNU's optstring implies and never puts a getopt
# error after a bad value.
#
# usage:  order-diff.sh [path-to-gvnix-binary] [path-to-gnu-head]
# needs:  GNU coreutils 9.4 on the host (/usr/bin/head, `--version` must say 9.4) and
#         gvnix built with head linked: `cargo build -p gvnix-cli --bin gvnix`
#         (target/debug/gvnix), or target/debug/gvnix-dev on a branch where the applet
#         is not linked into crates/gvnix-cli yet (what `cargo xtask` builds).
#
# Scratch: only $REPO/target/scratch/order-diff.$$, removed on exit (nothing is left in
# TMPDIR, so `cargo xtask` must not name head in its "tests left N entries" note).
set -u

REPO=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../../.." && pwd)
UB=${1:-}
if [ -z "$UB" ]; then
  UB=$REPO/target/debug/gvnix-dev
  [ -x "$UB" ] || UB=$REPO/target/debug/gvnix
fi
GNU=${2:-/usr/bin/head}
[ -x "$UB" ] || { echo "no gvnix binary at $UB (build it first)"; exit 2; }
[ -x "$GNU" ] || { echo "no GNU head at $GNU"; exit 2; }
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
# channels of each side; `exec -a head` is what makes the reference print `head:`.
one() { # $@ = argv
  gout=$(/usr/bin/env bash -c 'exec -a head "$1" "${@:2}"' _ "$GNU" "$@" 2>e.g); grc=$?
  gerr=$(<e.g)
  uout=$("$UB" head "$@" 2>e.u); urc=$?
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
for V in x 5x 1g - =5 ''; do
  for o in n c; do
    case $o in
    n)
      lon=lines
      other=-c
      ;;
    c)
      lon=bytes
      other=-n
      ;;
    esac
    for T in "$other" -Q --bogus; do
      # the three spellings of the in-loop option, and the four placements
      one "-$o" "$V" "$T" "$F"
      one "--$lon" "$V" "$T" "$F"
      one "--$lon=$V" "$T" "$F"
      one "$F" "-$o" "$V" "$T"
      one "$F" "--$lon" "$V" "$T"
      one "$F" "--$lon=$V" "$T"
      one "-$o" "$V" "$F" "$T"
      one "--$lon" "$V" "$F" "$T"
      one "--$lon=$V" "$F" "$T"
      one "$T" "-$o" "$V" "$F"
      one "$T" "--$lon" "$V" "$F"
      one "$T" "--$lon=$V" "$F"
    done
  done
done

echo "order runs=$runs differ=$differ"
[ "$differ" -eq 0 ]
