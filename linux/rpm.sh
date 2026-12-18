#!/bin/sh
# Build the .rpm (Fedora, openSUSE and their derivatives): Muziz in /usr/lib/muziz, a
# `muziz` command, and a menu entry with its icon. Beside the app goes rpm.txt, which has
# it tell you when a new version is out instead of updating itself (dnf or zypper owns
# the files). A new .rpm installs over the old one.
#
#   linux/rpm.sh <binary> <version> <out dir>
#
# Needs rpmbuild (rpm-build), which works out the libraries it depends on. The release
# runs it in fedora:latest.
set -e

bin=$1
version=$2
out=$3
[ -f "$bin" ] && [ -n "$version" ] && [ -n "$out" ] || { echo "usage: $0 <binary> <version> <out dir>"; exit 1; }
root=$(cd "$(dirname "$0")/.." && pwd)
bin=$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")
mkdir -p "$out"
out=$(cd "$out" && pwd)

rpmver=$(echo "$version" | sed 's/-nightly\./~nightly./')
filever=$(echo "$version" | tr - .)
arch=$(uname -m)

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
pkg=$work/pkg

install -Dm755 "$bin" "$pkg/usr/lib/muziz/muziz"
echo "Installed from the .rpm. This file has Muziz tell you about new versions instead of updating itself." > "$pkg/usr/lib/muziz/rpm.txt"
chmod 644 "$pkg/usr/lib/muziz/rpm.txt"
mkdir -p "$pkg/usr/bin"
ln -s ../lib/muziz/muziz "$pkg/usr/bin/muziz"
install -Dm644 "$root/linux/muziz.desktop" "$pkg/usr/share/applications/muziz.desktop"
install -Dm644 "$root/assets/icon/icon.png" "$pkg/usr/share/icons/hicolor/256x256/apps/muziz.png"
install -Dm644 "$root/LICENSE" "$pkg/usr/share/licenses/muziz/LICENSE"
install -Dm644 "$root/linux/LICENSE-openssl.txt" "$pkg/usr/share/licenses/muziz/LICENSE-openssl.txt"

cat > "$work/muziz.spec" <<EOF
%global debug_package %{nil}
%global __os_install_post %{nil}
%global _build_id_links none
%global source_date_epoch_from_changelog 0

Name: muziz
Version: $rpmver
Release: 1
Summary: Fast, native multi-source music player
License: GPL-3.0-only
URL: https://github.com/jungchanwan96-gif/muziz
Requires: (libayatana-appindicator3.so.1()(64bit) or libappindicator3.so.1()(64bit))
Suggests: libayatana-appindicator3.so.1()(64bit)
Requires: libxkbcommon.so.0()(64bit) libxkbcommon-x11.so.0()(64bit) libwayland-client.so.0()(64bit) libwayland-egl.so.1()(64bit) libEGL.so.1()(64bit)
Requires: (gstreamer1-plugins-good%{_isa} or gstreamer-plugins-good%{_isa})
Requires: desktop-file-utils
Recommends: /usr/bin/parec

%description
Muziz is a fast, native desktop music player with Liquid Glass UI,
AI Sound DSP, Spatial Audio, and synchronized lyrics.

%install
cp -a "$pkg/." %{buildroot}/

%files
/usr/lib/muziz
/usr/bin/muziz
/usr/share/applications/muziz.desktop
/usr/share/icons/hicolor/256x256/apps/muziz.png
%license /usr/share/licenses/muziz
EOF

rpmbuild -bb --quiet --define "_topdir $work/rpmbuild" "$work/muziz.spec"
rpm="$out/muziz-$filever-1.$arch.rpm"
cp "$work"/rpmbuild/RPMS/"$arch"/*.rpm "$rpm"
echo "Built $rpm"
