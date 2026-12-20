#!/usr/bin/env bash
# order-diff.sh — the differential for api-0.80's `OPTIONS_IN_ORDER` (04 §2, "Value
# errors before a later getopt error").
#
# What it enumerates, from `src-ref/gnu94/coreutils-9.4/src/join.c` (the `while ((optc
# = getopt_long (…)) != -1)` switch, `:1016-1136`, is the loop):
#   * every option whose value the reference checks *inside* that loop — `-a`
#     (`:1031-1034`), `-v` (`:1024-1026` then the same), `-e` (`:1043-1045`), `-1`
#     (`:1053-1055`), `-2` (`:1057-1059`), `-j` (`:1071-1074`), `-o` (`:1077-1085` →
#     `decode_field_spec` `:868-884`), `-t` (`:1097-1098`) — with a value it refuses,
#     in the two spellings glibc accepts (value separate, value glued);
#   * each tail T that makes glibc's own loop fail: `-j`, a value-taking short option
#     with no value, `-Q` (unknown short), `--bogus` (unknown long);
#   * four placements: the pair in front of the two operands, the tail after the
#     operands, the pair behind the operands, and the tail first (where the core's
#     getopt message must win, 04 §2).
#
# stdout, stderr and the exit code are compared, so a wrong order shows up even though
# every one of these runs exits 1. join's long options take no value, so there is no
# `--long=value` spelling here and no `--long value` one either.
#
# Why a script and not golden cases: the point is the cross-product (option x value
# spelling x tail x placement), 192 argv vectors; the golden suite holds one case per
# shape instead (`join-order-*` in tests/golden/errors.yaml). G5's gnu-diff matrix does
# not cover it either: it keeps the option order the optstring implies and never puts a
# getopt error after a bad value.
#
# usage:  order-diff.sh [path-to-gvnix-binary] [path-to-gnu-join]
# needs:  GNU coreutils 9.4 on the host (/usr/bin/join, `--version` must say 9.4) and
#         gvnix built with join linked: `cargo xtask golden join` (on a branch where
#         every applet is linked the binary is target/debug/gvnix, else
#         target/debug/gvnix-dev — both are looked for).
#
# Scratch: only $REPO/target/scratch/order-diff.$$, removed on exit (nothing is left in
# TMPDIR, so `cargo xtask` must not name join in its "tests left N entries" note).
set -u

REPO=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../../.." && pwd)
UB=${1:-}
if [ -z "$UB" ]; then
  UB=$REPO/target/debug/gvnix-dev
  [ -x "$UB" ] || UB=$REPO/target/debug/gvnix
fi
GNU=${2:-/usr/bin/join}
[ -x "$UB" ] || { echo "no gvnix binary at $UB (build it first)"; exit 2; }
[ -x "$GNU" ] || { echo "no GNU join at $GNU"; exit 2; }
case "$("$GNU" --version)" in
*"coreutils) 9.4"*) ;;
*) echo "$GNU is not GNU coreutils 9.4: $($("$GNU" --version) | head -1)"; exit 2 ;;
esac

SCRATCH=$REPO/target/scratch/order-diff.$$
mkdir -p "$SCRATCH"
trap 'rm -rf "$SCRATCH"' EXIT
cd "$SCRATCH" || exit 2
printf '1 a\n2 b\n3 c\n' >f.txt
printf '1 X\n2 Y\n3 Z\n' >g.txt
export LC_ALL=C.UTF-8 # GNU's ‘x’ quoting; the golden harness sets the same (exec.rs:126)

runs=0
differ=0

# Runs both sides on the same argv. gout/gerr/grc and uout/uerr/urc hold the three
# channels of each side; `exec -a join` is what makes the reference print `join:`.
one() { # $@ = argv
  gout=$(/usr/bin/env bash -c 'exec -a join "$1" "${@:2}"' _ "$GNU" "$@" 2>e.g); grc=$?
  gerr=$(<e.g)
  uout=$("$UB" join "$@" 2>e.u); urc=$?
  uerr=$(<e.u)
  runs=$((runs + 1))
  if [ "$gout" != "$uout" ] || [ "$gerr" != "$uerr" ] || [ "$grc" -ne "$urc" ]; then
    differ=$((differ + 1))
    printf 'DIFF %s\n' "$*"
    printf '  gnu  rc=%s out=%q err=%q\n' "$grc" "$gout" "$gerr"
    printf '  gvnix rc=%s out=%q err=%q\n' "$urc" "$uout" "$uerr"
  fi
}

# One bad value per in-loop option, as two argv arrays: the option and its value
# separate, and glued the way glibc takes them (`-a3`). `-e`'s refusal needs two
# values; `-j1`/`-j2` glued is the reference's deferred form, so the value here is
# always one it refuses (`x`, `ab`, `1`), never a field number.
declare -A SEP GLUE
SEP[a]="-a 3";     GLUE[a]="-a3"
SEP[v]="-v 3";     GLUE[v]="-v3"
SEP[e]="-e Q -e R"; GLUE[e]="-eQ -eR"
SEP[1]="-1 x";     GLUE[1]="-1x"
SEP[2]="-2 x";     GLUE[2]="-2x"
SEP[j]="-j x";     GLUE[j]="-jx"
SEP[o]="-o 1";     GLUE[o]="-o1"
SEP[t]="-t ab";    GLUE[t]="-tab"

for O in a v e 1 2 j o t; do
  for form in sep glue; do
    case $form in
    sep) pair=${SEP[$O]} ;;
    glue) pair=${GLUE[$O]} ;;
    esac
    for T in "-j" "-Q" "--bogus"; do
      # eval splits the pair into the argv words it stands for
      eval "set -- $pair"
      one "$@" "$T" f.txt g.txt          # the pair in front, the tail before the operands
      one "$@" f.txt g.txt "$T"         # the tail after the operands
      one f.txt g.txt "$@" "$T"         # the pair behind the operands
      one "$T" "$@" f.txt g.txt         # the tail first: getopt's message wins
    done
  done
done

echo "order runs=$runs differ=$differ"
[ "$differ" -eq 0 ]
