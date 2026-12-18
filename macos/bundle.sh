#!/bin/sh
# Make ytm-rs.app from a built binary:
#   macos/bundle.sh target/release/ytm-rs 0.2.24 out [portable]
# With `portable`, the app keeps its data in a folder beside itself (see portable.txt).
# The app is signed ad hoc (there's no Developer ID), so macOS asks before its first
# launch: right-click it and pick Open, or run `xattr -dr com.apple.quarantine ytm-rs.app`.
set -e

bin=$1
version=$2
out=$3
kind=$4
[ -n "$bin" ] && [ -n "$version" ] && [ -n "$out" ] || { echo "usage: $0 <binary> <version> <out dir>"; exit 1; }
here=$(cd "$(dirname "$0")" && pwd)
icon="$here/../assets/icon/icon-macos.png"
icns="$here/../assets/icon/icon-macos.icns"
app="$out/Muziz.app"

rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/Muziz"
chmod 755 "$app/Contents/MacOS/Muziz"
# macOS wants numbers only: a nightly (0.2.34-nightly.20261110) shows as its base version.
build_ver=${YTM_BUILD_NUMBER:-$(date +%Y%m%d.%H%M)}
sed -e "s/@VERSION@/${version%%-*}/g" -e "s/@BUILD_VERSION@/$build_ver/g" "$here/Info.plist" > "$app/Contents/Info.plist"

if [ -f "$icns" ]; then
    cp "$icns" "$app/Contents/Resources/Muziz.icns"
else
    # The Dock and Finder icon, at each size iconutil takes up to the 256 px source. icon-macos.png is
    # the classic icon shrunk to sit among the Dock's other icons, like the one src/appicon.rs draws.
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    set=$tmp/Muziz.iconset
    mkdir "$set"
    for spec in 16:16x16 32:16x16@2x 32:32x32 64:32x32@2x 128:128x128 256:128x128@2x 256:256x256; do
        sips -z "${spec%%:*}" "${spec%%:*}" "$icon" --out "$set/icon_${spec#*:}.png" >/dev/null
    done
    iconutil -c icns "$set" -o "$app/Contents/Resources/Muziz.icns"
fi

# Before signing: the signature seals everything in Resources.
[ "$kind" = portable ] && cp "$here/portable.txt" "$app/Contents/Resources/portable.txt"

# Prefer a real local code signing identity so macOS Keychain & TCC permissions survive rebuilds.
sign_id=${YTM_SIGN_IDENTITY:-}
if [ -z "$sign_id" ] && command -v security >/dev/null 2>&1; then
    sign_id=$(security find-identity -v -p codesigning 2>/dev/null | sed -n 's/.*"\(.*\)".*/\1/p' | head -n 1)
fi
: "${sign_id:=-}"

codesign --force --deep --sign "$sign_id" "$app"
echo "Made $app (signed with: $sign_id)"
