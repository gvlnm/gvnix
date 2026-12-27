#!/bin/sh
# Makes gvnix.app on a Mac with Xcode or its command line tools:
#   crates/gvnix-tray/macos/build.sh GVNIX VERSION OUTDIR
# GVNIX is the program built with `--features desktop`. The app is signed for this Mac only
# (ad hoc); a release signs it again.
set -eu
[ $# = 3 ] || { sed -n '2,5p' "$0" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
app=$3/gvnix.app
[ ! -e "$app" ] || { echo "$app is there already" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$app/Contents/MacOS"
for arch in arm64 x86_64; do
  swiftc -O -swift-version 5 -target "$arch-apple-macos13.0" -module-name gvnix_tray \
    -o "$work/$arch" "$here/main.swift" "$here/Server.swift" &
done
wait
lipo -create -output "$app/Contents/MacOS/gvnix-tray" "$work/arm64" "$work/x86_64"
cp "$1" "$app/Contents/MacOS/gvnix"
chmod 755 "$app/Contents/MacOS/gvnix"
sed "s/@VERSION@/$2/" "$here/Info.plist" > "$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"
codesign --force --sign - "$app/Contents/MacOS/gvnix"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "$app"
