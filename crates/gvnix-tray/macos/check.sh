#!/bin/sh
# Tests Server.swift without a screen: check.sh GVNIX. Exit 0 when all is well.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
gvnix=$1
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/t"
cat > "$work/t/main.swift" <<'S'
import Foundation
setvbuf(stdout, nil, _IOLBF, 0)
let gvnix = URL(fileURLWithPath: CommandLine.arguments[1])
var s: Server?
s = try Server(gvnix: gvnix, open: false, arguments: Array(CommandLine.arguments.dropFirst(3))) { n in
    switch n {
    case .ready:
        print("ready \(s!.pid)")
        if CommandLine.arguments[2] == "stop" { s!.stop(); print("stopped"); exit(0) }
    case let .ended(why): print("ended \(why ?? "-")"); exit(0)
    }
}
dispatchMain()
S
swiftc -swift-version 5 -o "$work/check" "$work/t/main.swift" "$here/Server.swift"
export GVNIX_HOME="$work/home"
gone() { i=0; while kill -0 "$1" 2>/dev/null; do i=$((i + 1)); [ $i -lt 100 ] || return 1; sleep 0.05; done; }
fail() { echo "FAILED: $*" >&2; exit 1; }
out=$("$work/check" "$gvnix" stop --address 127.0.0.1:0)
case $out in ready*stopped) ;; *) fail "stop: $out" ;; esac
gone "$(echo "$out" | sed -n 's/^ready //p')" || fail "the server outlives stop"
out=$("$work/check" "$gvnix" run --no-such-option)
case $out in "ended "?*) ;; *) fail "the reason is not told: $out" ;; esac
"$work/check" "$gvnix" run --address 127.0.0.1:0 > "$work/out" &
icon=$!
i=0; until grep -q ready "$work/out"; do i=$((i + 1)); [ $i -lt 100 ] || fail "not ready"; sleep 0.05; done
kill -9 $icon
gone "$(sed -n 's/^ready //p' "$work/out")" || fail "the server outlives a killed icon"
echo "check.sh: all is well"
