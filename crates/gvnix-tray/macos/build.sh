#!/bin/sh
# Makes gvnix.app on a Mac with Xcode or its command line tools:
#   crates/gvnix-tray/macos/build.sh GVNIX VERSION OUTDIR
# GVNIX is the program built with `--features desktop`. The app is signed for this Mac only
# (ad hoc) unless SIGN_IDENTITY names a "Developer ID Application" certificate.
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
mkdir -p "$app/Contents/Resources"
cp "$here/gvnix sh.command" "$app/Contents/Resources/"
chmod 755 "$app/Contents/Resources/gvnix sh.command"
swiftc -swift-version 5 -o "$work/icon" "$here/icon.swift"
"$work/icon" "$work/gvnix.iconset"
iconutil -c icns -o "$app/Contents/Resources/gvnix.icns" "$work/gvnix.iconset"
# the hardened runtime and a time stamp are what Apple's check (notarization) asks for
sign=${SIGN_IDENTITY:--}
if [ "$sign" = - ]; then more=; else more="--options runtime --timestamp"; fi
for part in "$app/Contents/MacOS/gvnix" "$app"; do
  # shellcheck disable=SC2086 # several words or none
  codesign --force $more --sign "$sign" "$part"
done
codesign --verify --strict "$app"
echo "$app"
