#!/usr/bin/env bash
# order-diff.sh — the differential for api-0.80's `OPTIONS_IN_ORDER` (04 §2, "Value
# errors before a later getopt error"): every option for which `du.c` checks a value
# INSIDE its option loop (the `while (true) { getopt_long … }` at du.c:754-924), with a
# value GNU refuses, followed by a tail T that makes glibc's own loop fail, in four
# placements: the pair alone, the pair before an operand, the operand between the option
# and the tail, and the pair behind an operand. stdout, stderr and the exit code of
# both sides are compared, so a wrong ORDER shows up even though every one of these
# runs exits 1.
#
# The options, from src-ref/gnu94/coreutils-9.4/src/du.c:
#   * `-t x`, `--threshold x`, `--threshold=x`, `-B x`, `--block-size x`,
#     `--block-size=x` — case 't' at du.c:838-851 and case 'B' at du.c:857-864:
#     xstrtol_fatal (du.c:843-844, 861-862 → xstrtol-error.c:75) ENDS the run inside
#     the loop, before getopt reaches T, so the value line is the only line;
#   * `--time=bogus` — case TIME_OPTION at du.c:904-911: XARGMATCH (907-908) ends
#     through `usage (EXIT_FAILURE)` in the loop (message, list, `Try`, exit 1);
#   * `-d x`, `--max-depth x`, `--max-depth=x` — case 'd' at du.c:807-823: the
#     reference prints its line and sets `ok = false` (818-820), then KEEPS READING
#     (the loop's `default: ok = false` at 921-922 never stops it either) and prints
#     one `usage (EXIT_FAILURE)` after the loop (926-927). api-0.81 carries that shape
#     exactly: `args::parse` returns the whole chain of what the loop printed
#     (`UsageError::deferred`/`chain`) and `GETOPT_CONTINUES` makes the core print
#     glibc's error between its own lines, so these rows are ENFORCED;
#   * `-X nope` — case 'X' at du.c:883-890, the same `ok = false` shape, but the
#     check opens a file and `parse()` stays pure (04 §3): its rows are `known` too
#     (NOTES.md known difference 7). That is the only `known` shape left.
#
# The second section (api-0.81) runs the combinations the option loop answers with
# MORE THAN ONE message — two getopt errors, a value error before and after one,
# two value errors, a value error followed by a fatal one, a bad character inside a
# cluster, and `--help`/`--version` behind an error — where the help text itself is
# known to differ (NOTES.md known difference 2): those rows compare stderr and the
# exit code and require a non-empty stdout on both sides (`stderr_only`).
#
# A tail `-B` directly before an operand is NOT a getopt error at all (required_argument
# takes the next word), so those rows are real single-error cases for every option,
# including `-d` and `-X`, and are enforced.
#
# Every row of the first section except `-X`'s is compared in full: stdout, stderr and
# the exit code.
#
# usage:  order-diff.sh [path-to-gvnix-binary] [path-to-gnu-du]
# needs:  GNU coreutils 9.4 on the host (/usr/bin/du) and gvnix built with the applet:
#         target/debug/gvnix-dev (what `cargo xtask` builds while `du` is not linked
#         into crates/gvnix-cli), else target/debug/gvnix.
#
# Scratch: only $REPO/target/scratch/order-diff.$$, removed on exit — nothing is left
# in TMPDIR, so `cargo xtask` must not name du in its "tests left N entries" note.
set -u

REPO=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../../.." && pwd)
UB=${1:-}
if [ -z "$UB" ]; then
  UB=$REPO/target/debug/gvnix-dev
  [ -x "$UB" ] || UB=$REPO/target/debug/gvnix
fi
GNU=${2:-/usr/bin/du}
[ -x "$UB" ] || { echo "no gvnix binary at $UB (build it first)"; exit 2; }
[ -x "$GNU" ] || { echo "no GNU du at $GNU"; exit 2; }
case "$("$GNU" --version)" in
*"coreutils) 9.4"*) ;;
*) echo "$GNU is not GNU coreutils 9.4: $($("$GNU" --version) | head -1)"; exit 2 ;;
esac

SCRATCH=$REPO/target/scratch/order-diff.$$
mkdir -p "$SCRATCH"
trap 'rm -rf "$SCRATCH"' EXIT
cd "$SCRATCH" || exit 2
mkdir -p d && printf 'aaa\n' >d/a
export LC_ALL=C.UTF-8 # GNU's ‘x’ quoting; the golden harness sets the same (exec.rs)

runs=0
differ=0
known=0

# one <argv…>: runs both sides on the same argv and compares the three channels.
one() { # $@ = argv
  gout=$(/usr/bin/env bash -c 'exec -a du "$1" "${@:2}"' _ "$GNU" "$@" 2>e.g)
  grc=$?
  gerr=$(<e.g)
  uout=$("$UB" du "$@" 2>e.u)
  urc=$?
  uerr=$(<e.u)
  runs=$((runs + 1))
  if [ "$gout" != "$uout" ] || [ "$gerr" != "$uerr" ] || [ "$grc" -ne "$urc" ]; then
    differ=$((differ + 1))
    printf 'DIFF %s\n' "$*"
    printf '  gnu  rc=%s out=%q err=%q\n' "$grc" "$gout" "$gerr"
    printf '  gvnix rc=%s out=%q err=%q\n' "$urc" "$uout" "$uerr"
  fi
}

# known <argv…>: a row the applet cannot answer — `-X`'s file error is printed by
# `run()` and the cut never reaches it (NOTES.md known difference 7): shown with both
# outputs, not counted in runs/differ.
known() { # $@ = argv
  known=$((known + 1))
  gout=$(/usr/bin/env bash -c 'exec -a du "$1" "${@:2}"' _ "$GNU" "$@" 2>e.g)
  grc=$?
  gerr=$(<e.g)
  uout=$("$UB" du "$@" 2>e.u)
  urc=$?
  uerr=$(<e.u)
  if [ "$gout" != "$uout" ] || [ "$gerr" != "$uerr" ] || [ "$grc" -ne "$urc" ]; then
    printf 'KNOWN %s  # du.c:887-888: error (0, errno, …); ok = false — in the loop, but the read is run-time\n'
    printf '      (parse is pure, 04 §3), so under a cut only the core line prints; NOTES.md known difference 7\n'
    printf '  gnu  rc=%s out=%q err=%q\n' "$grc" "$gout" "$gerr"
    printf '  gvnix rc=%s out=%q err=%q\n' "$urc" "$uout" "$uerr"
  fi
}

# stderr_only <argv…>: the help/version text of the two sides differs by design
# (NOTES.md known difference 2), so stderr, the exit code and "stdout is not empty
# on both sides" are what is compared.
stderr_only() { # $@ = argv
  gout=$(/usr/bin/env bash -c 'exec -a du "$1" "${@:2}"' _ "$GNU" "$@" 2>e.g)
  grc=$?
  gerr=$(<e.g)
  uout=$("$UB" du "$@" 2>e.u)
  urc=$?
  uerr=$(<e.u)
  runs=$((runs + 1))
  if [ "$gerr" != "$uerr" ] || [ "$grc" -ne "$urc" ] || [ -z "$gout" ] || [ -z "$uout" ]; then
    differ=$((differ + 1))
    printf 'DIFF %s\n' "$*"
    printf '  gnu  rc=%s outlen=%s err=%q\n' "$grc" "${#gout}" "$gerr"
    printf '  gvnix rc=%s outlen=%s err=%q\n' "$urc" "${#uout}" "$uerr"
  fi
}

for o in "-d x" "--max-depth x" "--max-depth=x" \
  "-t x" "--threshold x" "--threshold=x" \
  "-B x" "--block-size x" "--block-size=x" \
  "--time=bogus" "-X nope"; do
  case $o in
  *=*) opt=${o%%=*}
    val=${o#*=}
    ;;
  *) opt=${o%% *}
    val=${o#* }
    ;;
  esac
  # `-d`/`--max-depth` are deferred and answered by the applet (api-0.81); `-X` is
  # deferred but needs the file system, so only its rows stay `known`.
  case $opt in
  -X) deferred=true ;;
  *) deferred=false ;;
  esac
  for T in -B -Q --bogus; do
    # placements: the pair alone; the pair before an operand (an operand after `-B`
    # becomes its value: not a getopt error); the operand between the value and the
    # tail; the pair behind an operand.
    for P in alone head_after_tail between before_head; do
      real=true
      case "$P" in
      alone) set -- "$opt" "$val" "$T" ;;
      head_after_tail)
        set -- "$opt" "$val" "$T" "d"
        [ "$T" = -B ] && real=false
        ;;
      between) set -- "$opt" "$val" "d" "$T" ;;
      before_head) set -- "d" "$opt" "$val" "$T" ;;
      esac
      if [ "$deferred" = true ] && [ "$real" = true ]; then
        known "$@"
      else
        one "$@"
      fi
    done
  done
done

echo "known-deferred rows=$known (du.c:887-888: error (0, errno, …) + ok = false — the check
is in the option loop but opens a file, and parse() stays pure (04 §3), so a cut
leaves it out; see NOTES.md known difference 7 and the goldens du-order-x-file-*)"
echo "---"
# api-0.81: more than one message in one option loop. Every one of these argvs makes
# `du.c` print TWO lines (`error (0, 0, …)` at 818-820 and the core's getopt line, or
# two of its own) and, except where a check ends the loop inside it, ONE `Try` line
# from 926-927.
# A third group: the option a value error NAMES. `xstrtol-error.c:66-77` uses the
# occurrence glibc's loop REACHED (its `oi`/`c`), so a token that is an earlier
# option's value is not an occurrence (`-d -t --threshold=x` must say `--threshold`),
# a cluster ends at its first value-taking character (`-dBx` is `-d` with `Bx`), and
# an abbreviation resolves to the whole long name (`--thresh=x`).
for argv in "-Q -W" "-Q -W d" "--max-depth=x -Q" "-d x --max-depth=y" "-Q -d x" \
  "-aQd x" "-aQd x d" "-d x -t y" "-d x -t y -Q" "-d x --time=bogus -Q" \
  "-Q --time=bogus" "-t x -Q" "-Q -t x" "-d x -B" "-d x -B d" "--max-depth=x --bogus" \
  "-d -t -a -S --threshold=x" "-d -t -a -S -Q --threshold=x" "-d -B --block-size=x" \
  "-dBx" "-tBx" "--thresh=x" "--block=s=2" "-Bx -d y";
  do
  set -- $argv
  one "$@"
done
# `--help`/`--version` behind an error: the reference reaches it with its loop and prints
# it, exit 0; the text of the two helps is not the same (NOTES.md difference 2).
for argv in "-d x --help" "-Q --help" "-d x --version" "-Q --version" "-Q -W --help"; do
  set -- $argv
  stderr_only "$@"
done

echo "order runs=$runs differ=$differ"
[ "$differ" -eq 0 ]
