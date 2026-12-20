#!/bin/sh
# G5: does `src/charclass.rs` say what the reference's libc says, for every code point?
#
# `wc -w`, `-m` and `-L` are locale functions in GNU, and the reference pins
# `LC_ALL=C.UTF-8` on Ubuntu 24.04's glibc (tests/gnu-ref/Dockerfile). Neither Rust's
# `char` methods nor upstream's tables answer the same way for unassigned, reserved and
# noncharacter code points, so the tables in `charclass.rs` were generated from that libc
# and this script checks them end to end: it builds one file per 256-code-point block with
# every code point of the block on one line, so a wrong class changes that block's word
# count and its display width; it then compares `wc -Lw` and `wc -m` block by block, and
# the whole corpus with `POSIXLY_CORRECT` set and unset, as a file operand and through a
# pipe (the pipe covers the chunk boundary and the width rule of spec card §7.2), and
# compares the exit status too.
#
# Run it from the repository root:
#   applets/wc/tests/classcheck.sh
# The `b/old*` cases cover the `F5`..`FD` byte space, which no code point reaches.
# Override the image with REF_IMAGE=… and the binary with GVNIX=… (default: the debug
# build). Last run at this tip: no differences, 4344 blocks, 1114112 code points.
set -eu
REF_IMAGE=${REF_IMAGE:-ubuntu:24.04@sha256:fe81560990fae86dc4743202b2cb4d3df98d0bcf949173cecef15ce1127ef852}
# The binary must actually have `wc` in it. On an applet branch the CLI does not link the
# applet (the hub forbids it; 04 §12 links at merge), so `cargo xtask` keeps a development
# CLI with the workspace's applets linked — that is what this uses. Set GVNIX=… to point it
# somewhere else.
GVNIX=${GVNIX:-}
[ -n "$GVNIX" ] || for cand in target/xtask/gvnix-dev/target/debug/gvnix-dev target/debug/gvnix; do
    [ -x "$cand" ] && "$cand" wc -c /dev/null >/dev/null 2>&1 && GVNIX=$cand && break
done
[ -n "$GVNIX" ] || { echo "no binary with wc in it: run \`cargo xtask gvnix-run wc -- --version\` first, or set GVNIX=…"; exit 2; }
GVNIX=$(readlink -f "$GVNIX") # both sides run in the corpus directory
d=$(mktemp -d)
trap 'rm -rf "$d"' EXIT
mkdir -p "$d/b"; : > "$d/corpus.txt"

python3 - "$d" <<'PY'
import sys, os
w = sys.argv[1]
skip = (0x00, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x20)  # `wc.c` handles these in a switch first
def block(base):
    return "".join(
        chr(cp)
        for cp in range(base, min(base + 0x100, 0x110000))
        if not (0xD800 <= cp <= 0xDFFF) and cp not in skip
    )
n = 0
for base in range(0, 0x110000, 0x100):
    line = block(base)
    if line:
        open(os.path.join(w, "b", "%05x.txt" % base), "w", encoding="utf-8").write(line + "\n")
        n += 1
open(os.path.join(w, "corpus.txt"), "w", encoding="utf-8").write(
    "".join(block(base) + "\n" for base in range(0, 0x110000, 0x100) if block(base))
)
print("%d blocks, 1114112 code points" % n)

# The old five- and six-byte forms glibc still reads (`F8`..`FD` leads) encode code points
# above U+10FFFF, so the code-point sweep above cannot reach them. Here the *byte* space is
# swept instead: chosen code points encoded in a chosen length (including lengths that are
# overlong, which glibc rejects), each truncated at every point, each followed by a stray
# continuation byte, and every `F5`..`FF` lead against every first continuation byte. Each
# sequence is followed by an `x`, which turns "is this a character, and does it hold a word
# together" into a word count and a column count, and each case is a separate file so a
# difference points at one sequence.
LEAD = {1: (0x00, 0x7F), 2: (0xC0, 0x1F), 3: (0xE0, 0x0F), 4: (0xF0, 0x07),
        5: (0xF8, 0x07), 6: (0xFC, 0x03)}


def encode(cp, n):
    """`cp` in the `n`-byte form of this family, shortest or not."""
    prefix, mask = LEAD[n]
    out = [prefix | ((cp >> (6 * (n - 1))) & mask)]
    for i in range(n - 2, -1, -1):
        out.append(0x80 | ((cp >> (6 * i)) & 0x3F))
    return bytes(out)


lines = []
for cp, n in ((0x1FFFFF, 5), (0x1FFFFF, 6), (0x200000, 5), (0x3FFFFFF, 5), (0x3FFFFFF, 6),
              (0x4000000, 6), (0x7FFFFFF, 5), (0x7FFFFFF, 6), (0x7FFFFFFF, 6),
              (0x1000000, 5), (0x4000001, 6), (0x110000, 5), (0x110000, 4)):
    e = encode(cp, n)
    for cut in range(1, len(e)):              # truncated at every point
        lines.append(e[:cut] + b"x")
    lines.append(e + b"\x80" + b"x")         # one continuation too many is not part of it
    lines.append(e + b"x")
for lead in (0xF5, 0xF6, 0xF7, 0xF8, 0xF9, 0xFA, 0xFB, 0xFC, 0xFD, 0xFE, 0xFF):
    for first in range(0x80, 0xC0):
        for tail in ([0x80, 0x80, 0x80, 0x80], [0x80, 0x80, 0x80], [0x80, 0x80]):
            seq = bytes([lead, first] + tail)
            lines.append(seq + b"x")
            lines.append(seq[:-1] + b"x")    # the same length one byte short
for i, line in enumerate(lines):
    open(os.path.join(w, "b", "old%04d.txt" % i), "wb").write(line + b"\n")
print("%d old-form byte cases" % len(lines))
PY

run_ref() {
    # POSIXLY_CORRECT is always passed, empty or not: the reference treats an *empty* value
    # as set (`POSIXLY_CORRECT= wc -w` counts 1 word for `a\302\240b`, unset counts 2),
    # which is also what `count.rs` does.
    docker run --rm -v "$d:/work" -w /work -e LC_ALL=C.UTF-8 \
        -ePOSIXLY_CORRECT="$POSIXLY_CORRECT" "$REF_IMAGE" sh -c "$1"
}
run_gvnix() { ( cd "$d" && POSIXLY_CORRECT=${POSIXLY_CORRECT:-} sh -c "$1" ) ; }

fail=0
cmp_run() { # $1 = the reference's command line, $2 = ours
    run_ref "$1" > "$d/g" 2>&1 ||:
    run_gvnix "$2" > "$d/u" 2>&1 ||:
    if ! cmp -s "$d/g" "$d/u"; then
        fail=1
        printf 'DIFFER (POSIXLY_CORRECT=%s): %s\n' "${POSIXLY_CORRECT:-unset}" "$1"
        diff "$d/g" "$d/u" | head -8
    fi
    # the exit status matters as much as the bytes
    [ "$(run_ref "$1" >/dev/null 2>&1; echo $?)" = "$(run_gvnix "$2" >/dev/null 2>&1; echo $?)" ] || {
        fail=1; printf 'EXIT STATUS DIFFERS: %s\n' "$1"; }
}

for posixly in "" "1"; do
    POSIXLY_CORRECT=$posixly
    cmp_run 'wc -Lw b/*'             "'$GVNIX' wc -Lw b/*"
    cmp_run 'wc -Lw b/old*'          "'$GVNIX' wc -Lw b/old*"
    cmp_run 'wc -m b/*'              "'$GVNIX' wc -m b/*"
    cmp_run 'wc -lwmcL corpus.txt'   "'$GVNIX' wc -lwmcL corpus.txt"
    cmp_run 'wc -lwmcL < corpus.txt' "'$GVNIX' wc -lwmcL < corpus.txt"
done
[ $fail -eq 0 ] && echo "classcheck: the tables match the reference's libc for every code point"
exit $fail
