#!/bin/sh
# Compiles what Windows shows of our programs: resources.sh VERSION OUTDIR makes gvnix.res and
# gvnix-tray.res there, to be given to the linker. Needs llvm-rc.
set -eu
[ $# = 2 ] || { sed -n '2,3p' "$0" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$2"
out=$(cd "$2" && pwd)
"${CARGO:-cargo}" run -q -p gvnix-tray --example ico "$out/gvnix.ico"
cp "$here/tray.manifest" "$out/"
# a version as 1.2.3-rc1 has only its numbers in the fixed part
commas=$(echo "${1%%-*}" | tr . ,),0
cd "$out"
rc() { # NAME VERSION WHAT MANIFEST-LINE
  sed -e "s/@NAME@/$1/; s/@VERSION@/$2/; s/@WHAT@/$3/; s/@MANIFEST@/$4/; s/@COMMAS@/$commas/" \
    "$here/gvnix.rc" > "$1.rc"
  "${LLVM_RC:-llvm-rc}" -no-preprocess /FO "$1.res" "$1.rc"
}
rc gvnix "$1" "gvnix: Unix commands" ""
rc gvnix-tray "$1" "gvnix" '1 24 "tray.manifest"'
