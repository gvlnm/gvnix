#!/usr/bin/env bash
# order-diff.sh — the differential for api-0.80's `OPTIONS_IN_ORDER` (04 §2, "Value errors
# before a later getopt error").
#
# What it enumerates, from `src-ref/gnu94/coreutils-9.4/src/ls.c` (`decode_switches`):
#   * every option whose value is refused while the option loop reads it —
#     `-w`/`--width` (ls.c:2023-2027, `error (LS_FAILURE, "invalid line width", …)`),
#     `-T`/`--tabsize` (ls.c:2102-2104, `xnumtoumax (…, "invalid tab size", LS_FAILURE)`),
#     `--classify` (ls.c:2055), `--sort` (ls.c:2135), `--time` (ls.c:2143), `--color`
#     (ls.c:2160), `--quoting-style` (ls.c:2193) — every `XARGMATCH` there exits 1 with a
#     `Try` line — in each spelling glibc accepts, with a value GNU refuses;
#   * each tail T that makes glibc's own loop fail: `-<a value-taking short option with
#     no value>` (ls.c:1919's optstring `"…uvw:x…I:LNQRST:UXZ1"` gives `-w`, `-T`, `-I`;
#     `-I` is refused by the pilot as an option, so `-w`/`-T` stand in for it), `-y`
#     (unknown short option), `--bogus` (unknown long option);
#   * four placements: the pair in front of an operand, behind one, with the operand
#     between the option and the tail (glibc permutes, the order of the errors does not
#     change), and the tail first — where the core's getopt message must win, the case
#     `--time-style` (stored at ls.c:2198-2199, decoded only after the loop at ls.c:2393-2448)
#     and the pilot's out-of-scope refusals live in.
#
# stdout, stderr and the exit code are compared, so a wrong order shows up even though
# every one of these runs fails.
#
# Why a script and not golden cases: the point is the cross-product (option spelling x
# bad value x tail x placement); the golden suite keeps one case per shape instead
# (`ls-order-*` in tests/golden/errors.yaml). G5's gnu-diff matrix does not cover it
# either: it stays inside one option group and never puts a getopt error after a bad
# value. Not enumerated: `--format`, `--indicator-style`, `--hyperlink`, `--block-size`,
# whose values ls.c does check in the loop (ls.c:2146, 2186, 2171, 2206) but which the
# pilot refuses as options themselves (spec card §3, NOTES.md "Known differences" 1) —
# their messages differ from GNU's whatever the order is. `-F=x` is not `--classify=x`
# either: `F` takes no value in the optstring, so glibc reads `=` as an option (measured).
#
# usage:  order-diff.sh [path-to-gvnix-binary] [path-to-gnu-ls]
# needs:  GNU coreutils 9.4 on the host (/usr/bin/ls: `--version` must say so) and gvnix
#         with ls linked: `target/debug/gvnix-dev`, what `cargo xtask` builds, or
#         `target/debug/gvnix` on a branch where the applet is in crates/gvnix-cli.
#
# Scratch: only $REPO/target/scratch/order-diff.$$, removed on exit (nothing is left in
# TMPDIR, so `cargo xtask` must not name ls in its "tests left N entries" note).
set -u

REPO=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../../.." && pwd)
UB=${1:-}
if [ -z "$UB" ]; then
  UB=$REPO/target/debug/gvnix-dev
  [ -x "$UB" ] || UB=$REPO/target/debug/gvnix
fi
GNU=${2:-/usr/bin/ls}
[ -x "$UB" ] || { echo "no gvnix binary at $UB (build it first)"; exit 2; }
[ -x "$GNU" ] || { echo "no GNU ls at $GNU"; exit 2; }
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

one() { # $@ = argv; compare the three channels of both sides
  gout=$(/usr/bin/env bash -c 'exec -a ls "$1" "${@:2}"' _ "$GNU" "$@" 2>e.g); grc=$?
  gerr=$(<e.g)
  uout=$("$UB" ls "$@" 2>e.u); urc=$?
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

# place TAIL -- HEAD: the four placements of the pair around an operand. TAIL is what
# glibc fails on; HEAD is the in-loop option and the value GNU refuses.
place() {
  local tail=() head=() after=0 a
  for a in "$@"; do
    if [ "$a" = "--" ]; then after=1; continue; fi
    if [ "$after" -eq 0 ]; then tail+=("$a"); else head+=("$a"); fi
  done
  one "${head[@]}" "${tail[@]}" "$F"
  one "$F" "${head[@]}" "${tail[@]}"
  one "${head[@]}" "$F" "${tail[@]}"
  one "${tail[@]}" "${head[@]}" "$F"
}

# -w / -T: a value `decode_line_length` (ls.c:1867-1884, xstrtoumax base 0, empty
# delimiters) and `xnumtoumax` refuse: not a number, trailing junk, a sign, empty.
# The value-taking tail is one of the *other* two, so `-w x -T` and `-T x -w` are run.
for V in x 1x -1 ''; do
  for T in -T -y --bogus; do
    place "$T" -- -w "$V"
    place "$T" -- --width "$V"
    place "$T" -- "--width=$V"
  done
  for T in -w -y --bogus; do
    place "$T" -- -T "$V"
    place "$T" -- --tabsize "$V"
    place "$T" -- "--tabsize=$V"
  done
done

# The `XARGMATCH` options: one bad word each. `--classify`/`--color` take their value
# only with `=` (an optional value in ls.c's long_options), so `--color x` would put
# `x` on the table as an operand.
for T in -w -T -y --bogus; do
  place "$T" -- --classify=x
  place "$T" -- --color=x
  place "$T" -- --sort x
  place "$T" -- --sort=x
  place "$T" -- --time x
  place "$T" -- --time=x
  place "$T" -- --quoting-style x
  place "$T" -- --quoting-style=x
done

# The post-loop checks, and the pilot's refusals: with a getopt error after them the
# reference prints that error (ls.c:2393-2448 is after the loop; `-x`, `-B`, `--format`
# are accepted by it).
for T in -w -y --bogus; do
  place "$T" -- -l --time-style=x
  place "$T" -- -l "--time-style=+a
b
c"
done
# The pilot's refusals of an out-of-scope option: the tail has to be one that fails
# wherever it stands (`-y`, `--bogus`). With a value-taking tail and an operand there is
# no getopt error at all, and the reference answers by *accepting* the option (ls.c:2030
# `case 'x'`, ls.c:2146 `case FORMAT_OPTION:`, ls.c:2156 `case COLOR_OPTION:`) and
# listing: that is NOTES.md "Known differences" 1, not an ordering question.
for T in -y --bogus; do
  place "$T" -- -x
  place "$T" -- --format=long
  place "$T" -- --color=always
done

echo "order runs=$runs differ=$differ"
[ "$differ" -eq 0 ]
