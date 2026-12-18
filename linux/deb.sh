#!/bin/sh
# Build the .deb: Muziz in /usr/lib/muziz, a `muziz` command, and a menu entry with
# its icon. Beside the app goes deb.txt, which has it tell you when a new version is out
# instead of updating itself (apt owns the files). A new .deb installs over the old one.
#
#   linux/deb.sh <binary> <version> <out dir>
#
# Needs dpkg-deb and dpkg-shlibdeps (dpkg-dev), which work out the libraries it depends on.
set -e

bin=$1
version=$2
out=$3
[ -f "$bin" ] && [ -n "$version" ] && [ -n "$out" ] || { echo "usage: $0 <binary> <version> <out dir>"; exit 1; }
root=$(cd "$(dirname "$0")/.." && pwd)

debver=$(echo "$version" | sed 's/-nightly\./~nightly./')
filever=$(echo "$version" | sed 's/-nightly\./+nightly./')
case $(uname -m) in
    x86_64) arch=amd64 ;;
    aarch64) arch=arm64 ;;
    *) arch=$(uname -m) ;;
esac

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
pkg=$work/pkg

install -Dm755 "$bin" "$pkg/usr/lib/muziz/muziz"
echo "Installed from the .deb. This file has Muziz tell you about new versions instead of updating itself." > "$pkg/usr/lib/muziz/deb.txt"
mkdir -p "$pkg/usr/bin"
ln -s ../lib/muziz/muziz "$pkg/usr/bin/muziz"
install -Dm644 "$root/linux/muziz.desktop" "$pkg/usr/share/applications/muziz.desktop"
install -Dm644 "$root/assets/icon/icon.png" "$pkg/usr/share/icons/hicolor/256x256/apps/muziz.png"
install -Dm644 "$root/LICENSE" "$pkg/usr/share/doc/muziz/copyright"
install -Dm644 "$root/linux/LICENSE-openssl.txt" "$pkg/usr/share/doc/muziz/LICENSE-openssl.txt"
chmod 644 "$pkg/usr/lib/muziz/deb.txt"

mkdir -p "$work/debian"
printf 'Source: muziz\n\nPackage: muziz\nArchitecture: any\n' > "$work/debian/control"
shlibs=$(cd "$work" && dpkg-shlibdeps -O "$pkg/usr/lib/muziz/muziz" 2>/dev/null | sed -n 's/^shlibs:Depends=//p')
[ -n "$shlibs" ] || { echo "dpkg-shlibdeps found no libraries"; exit 1; }
depends="$shlibs, libayatana-appindicator3-1 | libappindicator3-1, libxkbcommon-x11-0, gstreamer1.0-plugins-good, desktop-file-utils"

mkdir -p "$pkg/DEBIAN"
cat > "$pkg/DEBIAN/control" <<EOF
Package: muziz
Version: $debver
Architecture: $arch
Maintainer: jungchanwan96-gif <jungchanwan96-gif@users.noreply.github.com>
Installed-Size: $(du -sk "$pkg/usr" | cut -f1)
Depends: $depends
Recommends: pulseaudio-utils
Section: sound
Priority: optional
Homepage: https://github.com/jungchanwan96-gif/muziz
Description: Fast, native multi-source music player
 Muziz is a fast, native desktop music player with Liquid Glass UI,
 AI Sound DSP, Spatial Audio, and synchronized lyrics.
EOF

mkdir -p "$out"
deb="$out/muziz_${filever}_$arch.deb"
dpkg-deb --build --root-owner-group "$pkg" "$deb"
echo "Built $deb"
