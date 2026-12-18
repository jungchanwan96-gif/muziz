#!/usr/bin/env bash
# Build the Arch package inside archlinux:latest, with the checkout mounted at /src:
# Muziz in /usr/lib/muziz, a `muziz` command, and a menu entry with its icon. Beside
# the app goes pacman.txt, which has it tell you when a new version is out instead of
# updating itself (pacman owns the files). A new package installs over the old one.
#
#   bash linux/arch.sh <release-version>
set -euo pipefail

version="${1:?usage: bash linux/arch.sh <version>}"
pkg_version="${version/-nightly./nightly.}"
file_version="${version//-/.}"

if [[ ! "$pkg_version" =~ ^[0-9][0-9A-Za-z.+_]*$ ]]; then
  echo "Invalid Arch package version: $pkg_version" >&2
  exit 1
fi

pacman -Syu --noconfirm --needed \
  base-devel git rust pkgconf clang cmake nasm \
  perl alsa-lib gtk3 webkit2gtk-4.1 \
  libayatana-appindicator dbus zstd

repo_uid="$(stat -c %u /src)"
useradd -m -u "$repo_uid" builder

runuser -u builder -- cargo build --release --locked

mkdir -p _archpkg out
cat > _archpkg/PKGBUILD <<'PKGBUILD'
pkgname=muziz
pkgver=0.0.0
pkgrel=1
pkgdesc='Fast, native multi-source music player'
arch=('x86_64')
url='https://github.com/jungchanwan96-gif/muziz'
license=('GPL-3.0-only' 'Apache-2.0')
depends=('alsa-lib' 'gtk3' 'webkit2gtk-4.1' 'gst-plugins-good' 'libayatana-appindicator' 'libxkbcommon-x11' 'dbus' 'desktop-file-utils')
optdepends=('libpulse: Recognize song, through its parec')
options=('!debug')

package() {
  install -Dm755 /src/target/release/ytm-rs \
    "$pkgdir/usr/lib/muziz/muziz"
  echo "Installed from the Arch package. This file has Muziz tell you about new versions instead of updating itself." \
    > "$pkgdir/usr/lib/muziz/pacman.txt"
  chmod 644 "$pkgdir/usr/lib/muziz/pacman.txt"
  install -d "$pkgdir/usr/bin"
  ln -s ../lib/muziz/muziz "$pkgdir/usr/bin/muziz"

  install -Dm644 /src/linux/muziz.desktop \
    "$pkgdir/usr/share/applications/muziz.desktop"
  install -Dm644 /src/assets/icon/icon.png \
    "$pkgdir/usr/share/icons/hicolor/256x256/apps/muziz.png"
  install -Dm644 /src/LICENSE \
    "$pkgdir/usr/share/licenses/muziz/LICENSE"
  install -Dm644 /src/linux/LICENSE-openssl.txt \
    "$pkgdir/usr/share/licenses/muziz/LICENSE-openssl.txt"
}
PKGBUILD

sed -i "s/^pkgver=.*/pkgver=$pkg_version/" _archpkg/PKGBUILD
chown -R builder:builder _archpkg
runuser -u builder -- bash -c \
  'cd /src/_archpkg && makepkg --force --noconfirm --nodeps'

pkg="muziz-$file_version-1-x86_64.pkg.tar.zst"
built="muziz-$pkg_version-1-x86_64.pkg.tar.zst"
cp "_archpkg/$built" "out/$pkg"
ls -lh "out/$pkg"
