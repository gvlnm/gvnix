#!/bin/sh
# Compare GNU 9.4 and gvnix with their two streams merged into one file, inside the reference
# container.
#
# Why a script and not golden cases: the golden harness compares stdout and stderr
# separately, so it cannot see the *interleaving*; and `cargo xtask gnu-run`/`gvnix-run`
# funnel the child's two streams through docker's multiplexer, which reorders them. GNU
# line-buffers stdout (`setvbuf (stdout, nullptr, _IOLBF, 0)`, src/digest.c:1365) and
# `error()` writes stderr unbuffered, so the merged order is part of its behaviour — the
# review rule "each diagnostic follows the output written before it; compare 2>&1 too" is
# about exactly this. `-c` reports a file twice (the errno line on stderr, then
# `name: FAILED open or read` on stdout, digest.c:1225-1234), so the order is visible.
#
# usage:  order-check.sh [path-to-gvnix-binary]
# needs:  docker, and the `gvnix-gnu-ref` image (`cargo xtask gnu-ref`)
set -e
UB=${1:-$(cd "$(dirname "$0")/../../../.." && pwd)/target/debug/gvnix-dev}
ROOT=$(mktemp -d /tmp/gvnix-sha256sum-order.XXXXXX)
trap 'rm -rf "$ROOT"' EXIT
H=ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad
X=09834d488008f5f1ef589a2d7cedc52425bee9dd23b2212e4c1d673c5cbb54e4

# One case per shape of "output and diagnostic mixed": a missing file, a directory, a
# malformed line between good ones, an unreadable list, and the end-of-list warnings.
mkdir -p "$ROOT/c1"; printf abc > "$ROOT/c1/a.txt"; printf 'x\ny\n' > "$ROOT/c1/b.txt"
printf '%s  a.txt\n%s  gone.txt\n%s  b.txt\n' "$H" "$X" "$H" > "$ROOT/c1/sums"
mkdir -p "$ROOT/c2"; printf abc > "$ROOT/c2/a.txt"; mkdir "$ROOT/c2/d"
printf '%s  a.txt\nnot a checksum line at all\n%s  gone.txt\n%s  a.txt\n' "$H" "$H" "$X" > "$ROOT/c2/mixed"
mkdir -p "$ROOT/c3"; printf abc > "$ROOT/c3/a.txt"; printf '%s  a.txt\n' "$H" > "$ROOT/c3/locked"; chmod 000 "$ROOT/c3/locked"
printf '%s  a.txt\n' "$H" > "$ROOT/c3/good"
mkdir -p "$ROOT/c4"; printf abc > "$ROOT/c4/a.txt"; printf '%s  gone1\nx\n%s  gone2\n' "$H" "$X" > "$ROOT/c4/l"

cat > "$ROOT/run" <<'EOS'
# Run both sides in the case directory, each with 2>&1 into its own file, and compare.
UB=$1; shift
cd "/work/$(basename "$1")"; c=$1; shift
G=$(sha256sum "$@" 2>&1; echo "rc=$?")
U=$("$UB" sha256sum "$@" 2>&1; echo "rc=$?")
if [ "$G" = "$U" ]; then printf 'ORDER OK   %s: %s\n' "$c" "$*"
else printf 'ORDER DIFF %s: %s\n--- gnu:\n%s\n--- gvnix:\n%s\n' "$c" "$*" "$G" "$U"; fi
EOS
chmod +x "$ROOT/run"

docker run --rm -i --network none --user "$(id -u):$(id -g)" -e HOME=/tmp \
  -v "$ROOT:/work" -v "$UB:/usr/local/bin/gvnix:ro" -w /work \
  "$(docker images -q 'gvnix-gnu-ref:*' | head -1)" sh -c '
    for c in "c1 -c sums" "c1 -c --quiet sums" "c1 -c --status sums" "c1 -c -w sums" \
             "c2 a.txt gone d a.txt" "c2 --tag d gone a.txt" "c2 -c -w mixed" \
             "c2 -c --strict -w mixed" "c2 -c --ignore-missing mixed" \
             "c3 -c locked good" "c3 -c --status locked good" "c3 -c good locked" \
             "c4 -c -w l" "c4 -c l" "c4 -c --ignore-missing l"; do
      /work/run /usr/local/bin/gvnix $c
    done'
