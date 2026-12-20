#!/bin/sh
# The sizes in docs/COMPARISON.md §5: each set's executables plus every shared library `ldd`
# resolves, each file once (closure.sh). Prints LABEL|EXE FILES|EXE BYTES|LIBS|LIB BYTES|TOTAL.
#
#   tools/compare/sizes.sh alpine IMAGE   in a rootless container, no network: IMAGE is Alpine
#                                         with the GNU packages and curl installed
#   tools/compare/sizes.sh ubuntu         on an Ubuntu host with the same packages
# Static binaries (uutils, gvnix) have no libraries: their size is `stat -c %s`.
set -eu
D=$(cd "$(dirname "$0")" && pwd)
case "${1:-}" in
alpine)
  podman run --rm --network=none -v "$D:/s:ro,Z" "$2" sh -c '
    bins() { for p in "$@"; do apk info -qL "$p"; done | grep -E "^(usr/)?s?bin/" | sed "s#^#/#"; }
    G="coreutils findutils grep sed procps-ng iproute2 net-tools iputils plocate bash"
    SHOWLIBS=1 sh /s/closure.sh "alpine busybox" /bin/busybox
    SHOWLIBS=1 sh /s/closure.sh "alpine curl" $(bins curl)
    sh /s/closure.sh "alpine gnu" $(bins $G)
    sh /s/closure.sh "alpine gnu+curl" $(bins $G curl)' ;;
ubuntu)
  bins() { dpkg -L "$@" | grep -E '^/(usr/)?s?bin/' | sort -u; }
  G="coreutils findutils grep sed procps iproute2 net-tools iputils-ping plocate bash"
  SHOWLIBS=1 sh "$D/closure.sh" "ubuntu coreutils" $(bins coreutils)
  SHOWLIBS=1 sh "$D/closure.sh" "ubuntu curl" $(bins curl)
  sh "$D/closure.sh" "ubuntu gnu" $(bins $G)
  sh "$D/closure.sh" "ubuntu gnu+curl" $(bins $G curl) ;;
*) sed -n '2,10p' "$0"; exit 2 ;;
esac
