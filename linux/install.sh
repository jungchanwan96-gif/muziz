#!/bin/sh
# Install Muziz for this user: the app in ~/.local/lib/muziz, a `muziz` command in
# ~/.local/bin, and a menu entry with its icon. Installed this way, the app updates
# itself. Libraries it needs that are missing get installed with the system's package
# manager (that step asks for your password).
#
# Run it from the extracted download, or straight from the web, which fetches the
# latest release first:
#   curl -fsSL https://raw.githubusercontent.com/jungchanwan96-gif/muziz/main/linux/install.sh | sh
# `install.sh --uninstall` removes it again.
set -e

repo=jungchanwan96-gif/muziz
data=${XDG_DATA_HOME:-$HOME/.local/share}
lib=$HOME/.local/lib/muziz
bin=$HOME/.local/bin
desktop=$data/applications/muziz.desktop
icon=$data/icons/hicolor/256x256/apps/muziz.png

refresh() {
    update-desktop-database -q "$data/applications" 2>/dev/null || true
    gtk-update-icon-cache -q -t "$data/icons/hicolor" 2>/dev/null || true
}

if [ "$1" = "--uninstall" ]; then
    rm -rf "$lib"
    rm -f "$desktop" "$icon"
    # Settings › General › Open when you sign in.
    rm -f "${XDG_CONFIG_HOME:-$HOME/.config}/autostart/muziz.desktop"
    [ -L "$bin/muziz" ] && rm -f "$bin/muziz"
    refresh
    echo "Muziz is uninstalled. Settings are still in $data/ytm-rs, and sign-ins in your keyring."
    exit 0
fi

# The files to install: beside this script, or (run from the web) the latest release.
here=$(cd "$(dirname "$0")" 2>/dev/null && pwd || true)
if [ ! -f "$here/muziz" ]; then
    arch=$(uname -m)
    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    url=$(curl -fsSL "https://api.github.com/repos/$repo/releases/latest" | grep -o "https://[^\"]*/Muziz-[0-9][^\"/]*-linux-$arch\.tar\.gz" | head -n 1)
    [ -n "$url" ] || { echo "No Linux $arch download in the latest release."; exit 1; }
    echo "Downloading $(basename "$url")"
    curl -fL# "$url" | tar -xz -C "$tmp"
    here=$(dirname "$(find "$tmp" -name muziz -type f | head -n 1)")
fi

mkdir -p "$lib" "$bin" "$data/applications" "$(dirname "$icon")"
# Put the new binary next to the old one and rename it over, so a copy that's
# running keeps going.
cp "$here/muziz" "$lib/muziz.new"
chmod 755 "$lib/muziz.new"
mv -f "$lib/muziz.new" "$lib/muziz"
cp "$here/install.sh" "$lib/install.sh"
chmod 755 "$lib/install.sh"
echo "Installed by install.sh. This file lets Muziz update itself." > "$lib/install.txt"
ln -sf "$lib/muziz" "$bin/muziz"
sed "s|^Exec=muziz|Exec=$lib/muziz|" "$here/muziz.desktop" > "$desktop"
cp "$here/muziz.png" "$icon"
refresh

missing=$(ldd "$lib/muziz" 2>/dev/null | awk '/not found/ { print $1 }' | tr '\n' ' ')
command -v update-desktop-database >/dev/null || missing="${missing}desktop-file-utils "
ldconfig=$(command -v ldconfig || echo /sbin/ldconfig)
appindicator=$("$ldconfig" -p 2>/dev/null | grep -c 'libayatana-appindicator3\|libappindicator3' || true)
if [ "$appindicator" = 0 ]; then
    missing="${missing}libayatana-appindicator3.so.1 (the tray icon) "
fi
if ! "$ldconfig" -p 2>/dev/null | grep -q 'libxkbcommon-x11\.so\.0'; then
    missing="${missing}libxkbcommon-x11.so.0 (the window, on X11) "
fi
gst=$(ldd "$lib/muziz" 2>/dev/null | sed -n 's|^[[:space:]]*libgstreamer-1\.0\.so\.0 => \(/[^ ]*\).*|\1|p')
if [ -n "$gst" ] && [ ! -e "$(dirname "$gst")/gstreamer-1.0/libgstautodetect.so" ]; then
    nogst=1
    missing="${missing}GStreamer's good plugins (sign-in) "
fi
if [ -n "$missing" ]; then
    sudo=""
    [ "$(id -u)" = 0 ] || sudo=sudo
    echo "Muziz needs these, which aren't installed: $missing"
    installed=1
    if [ -e /run/ostree-booted ] && command -v rpm-ostree >/dev/null; then
        layer=""
        [ "$appindicator" != 0 ] || layer="$layer libayatana-appindicator-gtk3"
        [ -z "$nogst" ] || layer="$layer gstreamer1-plugins-good.$(uname -m)"
        if [ -n "$layer" ]; then
            echo "On this system they're added with rpm-ostree, then a restart:"
            echo "  rpm-ostree install$layer"
        else
            echo "On this system they're added with rpm-ostree, then a restart."
        fi
        echo "(The others come from webkit2gtk4.1, gtk3, alsa-lib and desktop-file-utils.)"
    elif command -v apt-get >/dev/null; then
        t64() { for p in "$@"; do if LC_ALL=C apt-cache policy "${p}t64" 2>/dev/null | grep -q 'Candidate: [^(]'; then echo "${p}t64"; else echo "$p"; fi; done; }
        $sudo apt-get install -y $(t64 libwebkit2gtk-4.1-0 libgtk-3-0 libayatana-appindicator3-1 libasound2 libxkbcommon-x11-0) gstreamer1.0-plugins-good desktop-file-utils || installed=0
    elif command -v dnf >/dev/null; then
        $sudo dnf install -y webkit2gtk4.1 gtk3 libayatana-appindicator-gtk3 alsa-lib libxkbcommon-x11 "gstreamer1-plugins-good.$(uname -m)" desktop-file-utils || installed=0
    elif command -v pacman >/dev/null; then
        $sudo pacman -S --needed --noconfirm webkit2gtk-4.1 gtk3 libayatana-appindicator alsa-lib libxkbcommon-x11 gst-plugins-good desktop-file-utils || installed=0
    elif command -v zypper >/dev/null; then
        $sudo zypper --non-interactive install libwebkit2gtk-4_1-0 libgtk-3-0 libayatana-appindicator3-1 alsa libxkbcommon-x11-0 gstreamer-plugins-good desktop-file-utils || installed=0
    else
        installed=0
    fi
    if [ "$installed" = 0 ]; then
        echo "Couldn't install them: install them with your package manager, then open Muziz."
    fi
    refresh
fi

echo "Muziz is installed. Open Muziz from your app menu, or run muziz."
echo "To uninstall: $lib/install.sh --uninstall"
