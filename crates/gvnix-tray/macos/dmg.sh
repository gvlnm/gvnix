#!/bin/sh
# Packs gvnix.app into a disk image: dmg.sh APP FILE.dmg
# With SIGN_IDENTITY (a "Developer ID Application" certificate) the image is signed, and with
# NOTARY_PROFILE too (kept by `xcrun notarytool store-credentials PROFILE`) it is sent to Apple's
# check, so that a Mac opens it without a warning.
set -eu
[ $# = 2 ] || { sed -n '2,5p' "$0" >&2; exit 2; }
[ ! -e "$2" ] || { echo "$2 is there already" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp -R "$1" "$work/gvnix.app"
# "drag it there" is how one installs on a Mac
ln -s /Applications "$work/Applications"
hdiutil create -quiet -volname gvnix -srcfolder "$work" -fs HFS+ -format UDZO "$2"
if [ -n "${SIGN_IDENTITY:-}" ]; then
  codesign --timestamp --sign "$SIGN_IDENTITY" "$2"
  if [ -n "${NOTARY_PROFILE:-}" ]; then
    xcrun notarytool submit "$2" --keychain-profile "$NOTARY_PROFILE" --wait
    xcrun stapler staple "$2"
    spctl --assess --type open --context context:primary-signature --verbose "$2"
  fi
fi
hdiutil verify -quiet "$2"
echo "$2"
