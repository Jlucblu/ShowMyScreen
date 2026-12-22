#!/bin/sh
# The packaged app: both processors, and iOS 9.3 as the oldest system in each of them and in Info.plist.
set -eu
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
unzip -q "$1" -d "$tmp"
app="$tmp/Payload/IPadDisplay.app"
fail() { echo "check_ipa: $1" >&2; exit 1; }
[ "$(plutil -extract MinimumOSVersion raw "$app/Info.plist")" = 9.3 ] || fail "MinimumOSVersion is not 9.3"
for arch in armv7 armv7s; do # iPad 2 and 3; iPad 4
    xcrun lipo "$app/IPadDisplay" -verify_arch $arch || fail "no $arch"
    min=$(xcrun otool -arch $arch -l "$app/IPadDisplay" | awk '/LC_VERSION_MIN_IPHONEOS/ {f = 1} f && $1 == "version" {print $2; exit}')
    [ "$min" = 9.3 ] || fail "$arch is built for iOS '$min'"
done
echo "ipa: armv7 and armv7s, iOS 9.3 and later"
