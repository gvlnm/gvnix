#!/usr/bin/env bash
# order-diff.sh — the differential for api-0.80's `OPTIONS_IN_ORDER` (04 §2, "Value
# errors before a later getopt error") and api-0.81's `GETOPT_CONTINUES` (04 §2, "Errors
# GNU prints and reads on", "Option loops that go on after getopt errors").
#
# What it enumerates, from `src-ref/gnu94/coreutils-9.4/src/nl.c`:
#   * every option whose value `nl.c` checks *inside* its `getopt_long` loop AND is
#     fatal there, so the reference never reaches the option the core's getopt check
#     failed on: `-w`/`--number-width` (case nl.c:541, `xdectoimax` 542-544), `-v`/`--starting-line-number`
#     (case 522, call 523-525), `-i`/`--line-increment` (527, 528-530), `-l`/`--join-blank-lines`
#     (534, 535-537) — all through lib/xdectoint.c:70 `error (err_exit ? err_exit :
#     EXIT_FAILURE, …)` — and `-b`,`-h`,`-f` with a `pBRE` that does not compile (cases
#     506, 498, 514 → `build_type_arg`'s error at nl.c:268), in the spellings glibc
#     accepts (`-w x`, `-wx`, `--number-width x`, `--number-width=x`);
#   * every option whose value the reference prints and reads on (`error (0, 0, …); ok =
#     false;`): a style name it does not know — `-b` 509-511, `-h` 501-503, `-f` 517-519 —
#     and a number format it does not know, `-n` 553-556 (case 545); the run ends only
#     at `if (!ok) usage (EXIT_FAILURE)` after the loop, nl.c:578-579, which is what
#     prints the `Try` line;
#   * each tail T that makes glibc's own loop fail: `-s` (a value-taking short option
#     with no value), `-Q` (unknown short), `--bogus` (unknown long) — and since nl.c-
#     572-574 is `default: ok = false;`, a SECOND one, and the same value error placed
#     *behind* it: the reference reports both, in order;
#   * a bad character inside a cluster (`-pQb x`: glibc skips `Q` and keeps reading the
#     token, so `-b` gets `x`), and a `--help` after such messages (case_GETOPT_HELP_CHAR,
#     nl.c:570: glibc's loop reaches it, prints it and exits 0);
#   * the placements in front of and behind an operand: the pair before the operand,
#     the option before the operand and the tail after it, and the pair after it
#     (`-s` must stay last: behind an operand it would take the operand as its
#     value, which is not a getopt error).
#
# stdout, stderr and the exit code are compared, so a wrong order shows up even though
# every one of these runs exits 1 — except the `--help` rows, where stdout is this
# applet's own help text by design (../NOTES.md, "Deliberate deviations" 1): there the
# stderr and the exit code are compared, and the help is required to have been printed.
#
# usage:  order-diff.sh [path-to-gvnix-binary] [path-to-gnu-nl]
# needs:  GNU coreutils 9.4 on the host (/usr/bin/nl, `--version` must say 9.4) and
#         gvnix built with nl linked: `cargo build -p gvnix-cli --bin gvnix`
#         (target/debug/gvnix), or target/debug/gvnix-dev on a branch where the applet
#         is not linked into crates/gvnix-cli yet (what `cargo xtask` builds).
#
# Scratch: only $REPO/target/scratch/order-diff.$$, removed on exit (nothing is left
# in TMPDIR, so `cargo xtask` must not name nl in its "tests left N entries" note).
set -u

REPO=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../../.." && pwd)
UB=${1:-}
if [ -z "$UB" ]; then
  UB=$REPO/target/debug/gvnix-dev
  [ -x "$UB" ] || UB=$REPO/target/debug/gvnix
fi
GNU=${2:-/usr/bin/nl}
[ -x "$UB" ] || { echo "no gvnix binary at $UB (build it first)"; exit 2; }
[ -x "$GNU" ] || { echo "no GNU nl at $GNU"; exit 2; }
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

# Runs both sides on the same argv; `exec -a nl` is what makes the reference print
# `nl:` on its messages, as the applet does.
one() { # $@ = argv
  gout=$(/usr/bin/env bash -c 'exec -a nl "$1" "${@:2}"' _ "$GNU" "$@" 2>e.g); grc=$?
  gerr=$(<e.g)
  uout=$("$UB" nl "$@" 2>e.u); urc=$?
  uerr=$(<e.u)
  runs=$((runs + 1))
  if [ "$gout" != "$uout" ] || [ "$gerr" != "$uerr" ] || [ "$grc" -ne "$urc" ]; then
    differ=$((differ + 1))
    printf 'DIFF %s\n' "$*"
    printf '  gnu  rc=%s out=%q err=%q\n' "$grc" "$gout" "$gerr"
    printf '  gvnix rc=%s out=%q err=%q\n' "$urc" "$uout" "$uerr"
  fi
}

# `--help` behind the messages: glibc's loop reaches it (case_GETOPT_HELP_CHAR, nl.c:
# 570), so the reference prints the messages it already printed, then the help, and
# exits 0. stdout is this applet's own help text by design (../NOTES.md, "Deliberate
# deviations" 1): the whole stderr and the status are compared, and both sides must
# have printed a help.
one_help() { # $@ = argv
  gout=$(/usr/bin/env bash -c 'exec -a nl "$1" "${@:2}"' _ "$GNU" "$@" 2>e.g); grc=$?
  gerr=$(<e.g)
  uout=$("$UB" nl "$@" 2>e.u); urc=$?
  uerr=$(<e.u)
  runs=$((runs + 1))
  if [ "$gerr" != "$uerr" ] || [ "$grc" -ne "$urc" ] \
     || [[ "$gout" != Usage:* ]] || [[ "$uout" != *"Usage: nl"* || "$uout" != *"--body-numbering"* ]]; then
    differ=$((differ + 1))
    printf 'DIFF %s\n' "$*"
    printf '  gnu  rc=%s err=%q out[0]=%q\n' "$grc" "$gerr" "${gout:0:20}"
    printf '  gvnix rc=%s err=%q out[0]=%q\n' "$urc" "$uerr" "${uout:0:20}"
  fi
}

F=f.txt
# option, its long name, and the bad values: numeric or an uncompilable pBRE
for entry in "w x 5x 1g - =5 ''" "v x 5x 1g - =5 ''" \
             "i x 5x 1g - =5 ''" "l x 5x 1g - =5 ''" \
             "b 'p[' 'p\(' 'p\)' 'p\1'" "h 'p[' 'p\(' 'p\)' 'p\1'" \
             "f 'p[' 'p\(' 'p\)' 'p\1'"; do
  # long names as nl.c's `longopts` spell them
  case ${entry%% *} in
  w) lon=number-width ;;
  v) lon=starting-line-number ;;
  i) lon=line-increment ;;
  l) lon=join-blank-lines ;;
  b) lon=body-numbering ;;
  h) lon=header-numbering ;;
  f) lon=footer-numbering ;;
  esac
  o=${entry%% *}
  rest=${entry#* }
  # eval splits the entry into the argv pieces the option takes
  eval "set -- $rest"
  for V in "$@"; do
    for T in -s -Q --bogus; do
      # the four spellings glibc accepts (an attached empty value is a missing one,
      # so `-w` alone is not the empty-value case)
      if [ -n "$V" ]; then
        one "-$o" "$V" "$T" "$F"
        one "-$o$V" "$T" "$F"
        one "--$lon" "$V" "$T" "$F"
        one "--$lon=$V" "$T" "$F"
        one "-$o" "$V" "$F" "$T"
        one "--$lon" "$V" "$F" "$T"
        one "--$lon=$V" "$F" "$T"
        one "$F" "-$o" "$V" "$T"
        one "$F" "--$lon" "$V" "$T"
        one "$F" "--$lon=$V" "$T"
      else
        one "-$o" "" "$T" "$F"
        one "--$lon" "" "$T" "$F"
        one "--$lon=" "$T" "$F"
        one "-$o" "" "$F" "$T"
        one "--$lon" "" "$F" "$T"
        one "--$lon=" "$F" "$T"
        one "$F" "-$o" "" "$T"
        one "$F" "--$lon" "" "$T"
        one "$F" "--$lon=" "$T"
      fi
    done
  done
done

# --- api-0.81: the value errors the reference prints and reads on (04 §2, "Errors
# GNU prints and reads on": a style name at nl.c:501-503, 509-511, 517-519, a format
# name at 553-556 — `error (0, 0, …); ok = false;`), and its loop going on after
# glibc's own errors (04 §2, "Option loops that go on after getopt errors": `default:
# ok = false;`, nl.c:572-574). Every row below is a shape this applet answered with
# one line before api-0.81; they are what the two mutations in PR.md break: with
# `GETOPT_CONTINUES: false` the rows with two getopt errors fail, with every
# `UsageError::deferred` turned into `UsageError::new` the rows with a deferred
# value error fail.
for entry in "b x q 1z" "h x q 1z" "f x q 1z" "n x zz ln1"; do
  o=${entry%% *}
  rest=${entry#* }
  eval "set -- $rest"
  for V in "$@"; do
    for T in -Q --bogus; do
      # the applet's error first, then the option glibc's loop fails on
      one "-$o" "$V" "$T" "$F"
      one "-$o$V" "$T" "$F"
      one "$F" "-$o" "$V" "$T"
      # the same, with the value error *behind* the getopt error: the loop reads on
      one "$T" "-$o" "$V" "$F"
      one "$T" "-$o$V" "$F"
      # a deferred error and then two getopt errors, and the reverse
      one "-$o" "$V" "$T" -Q -W "$F"
      one "$T" "-$o" "$V" -Q -W "$F"
      # a bad character inside a cluster: glibc skips `Q` and keeps reading the token,
      # so `-pQb x` is `-p`, an error for `Q`, then `-b` with the value `x`
      one "-pQ$o" "$V" "$F"
      one "-pQ$o$V" "$F"
      one "$F" "-pQ$o" "$V"
      # two of the applet's own value errors, no getopt error at all
      one "-$o" "$V" -n zz "$F"
      one "-$o$V" -n zz "$F"
      # a fatal check behind a deferred one (numeric: case nl.c:541, call 542-544;
      # a `pBRE` at nl.c:268): the second line is the last one, no `Try` line
      one "-$o" "$V" -w 0 "$F"
      one "-$o$V" -w 0 "$F"
      one "-$o" "$V" '-bp[' "$F"
    done
    # a value error, then a value-taking option with no value: the reference's three
    # lines (its message, `option requires an argument`, the `Try` line) — `-s` must
    # stay last, behind an operand it would take the operand as its value
    one "-$o" "$V" "$F" -s
    one "-$o$V" -s
    one "-$o" "$V" -s
  done
done

# `--help` behind the messages: glibc's loop reaches it (case_GETOPT_HELP_CHAR, nl.c:
# 570), so the reference prints the messages it already printed, then the help, and
# exits 0. stdout is this applet's own help text by design (../NOTES.md, "Deliberate
# deviations" 1): stderr and the status are compared whole, and both sides must have
# printed a help.
for entry in "b x" "h q" "f 1z" "n zz"; do
  o=${entry%% *}
  V=${entry#* }
  one_help "-$o" "$V" --help "$F"
  one_help "-$o$V" --help "$F"
  one_help -Q "-$o" "$V" --help "$F"
  one_help "-$o" "$V" -Q --help "$F"
  one "-$o" "$V" -w 0 --help "$F" # a fatal error ends the loop: no help, no Try line
  one_help "-pQ$o" "$V" --help "$F"
done

echo "order runs=$runs differ=$differ"
[ "$differ" -eq 0 ]
