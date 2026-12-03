#!/bin/bash
# Builds and tests Lookbook on a fresh Arch Linux, in a rootless container (no sudo, no
# Docker): user namespaces from util-linux's `unshare`, using your /etc/subuid range.
#
#   tests/arch-container-test.sh          build with makepkg, then test every desktop
#   tests/arch-container-test.sh clean    delete the container (about 3 GB)
#
# What it checks:
#   - the PKGBUILD's dependencies are enough on a fresh system (makepkg -s, then check())
#   - applying themes works with the real tools of GNOME, Cinnamon, MATE, Xfce and
#     KDE Plasma, read back with those tools (tests/desktops-test.sh)
set -euo pipefail

PROJECT="$(cd "$(dirname "$0")/.." && pwd)"
WORK="${LOOKBOOK_TEST_DIR:-$HOME/.cache/lookbook-archtest}"
ROOT="$WORK/root.x86_64"
MIRROR="https://geo.mirror.pkgbuild.com"

# Runs a command as root inside the container, with the project at /src.
inside() {
    unshare --map-auto --map-root-user --mount --pid --fork --kill-child -- bash -c '
        set -e
        R="$1"
        mount --bind "$R" "$R"
        mount -t proc proc "$R/proc"
        mount --rbind /dev "$R/dev"
        mount --rbind /sys "$R/sys"
        mount -t tmpfs tmpfs "$R/tmp"
        mount -t tmpfs tmpfs "$R/run"
        cp -L /etc/resolv.conf "$R/etc/resolv.conf"
        mkdir -p "$R/src" && mount --bind "$2" "$R/src"
        exec chroot "$R" /usr/bin/env -i HOME=/root PATH=/usr/local/sbin:/usr/local/bin:/usr/bin \
            LANG=C.UTF-8 bash -lc "$3"
    ' _ "$ROOT" "$PROJECT" "$1"
}

if [[ "${1:-}" == "clean" ]]; then
    # Files in the container belong to mapped users, so delete from inside the namespace.
    [[ -d "$WORK" ]] && unshare --map-auto --map-root-user -- rm -rf "$WORK"
    echo "Removed $WORK"
    exit 0
fi

if [[ ! -d "$ROOT" ]]; then
    echo "==> Downloading and verifying the Arch bootstrap image"
    mkdir -p "$WORK/download"
    cd "$WORK/download"
    curl -sfLO "$MIRROR/iso/latest/archlinux-bootstrap-x86_64.tar.zst"
    curl -sfLO "$MIRROR/iso/latest/archlinux-bootstrap-x86_64.tar.zst.sig"
    gnupg="$(mktemp -d)"
    gpg --homedir "$gnupg" --quiet --import /usr/share/pacman/keyrings/archlinux.gpg 2>/dev/null
    gpg --homedir "$gnupg" --verify archlinux-bootstrap-x86_64.tar.zst.sig \
        archlinux-bootstrap-x86_64.tar.zst
    rm -rf "$gnupg"
    cd "$WORK"
    unshare --map-auto --map-root-user -- tar --numeric-owner -xf \
        download/archlinux-bootstrap-x86_64.tar.zst 2>/dev/null
    rm -rf "$WORK/download"

    echo 'Server = '"$MIRROR"'/$repo/os/$arch' > "$ROOT/etc/pacman.d/mirrorlist"
    # pacman's download sandbox and disk check don't work inside a user namespace.
    sed -i 's/^#\?DisableSandbox.*//; s/^CheckSpace/#CheckSpace/' "$ROOT/etc/pacman.conf"
    sed -i 's/^\[options\]/[options]\nDisableSandbox/' "$ROOT/etc/pacman.conf"

    echo "==> Setting up pacman, build tools and a build user"
    inside 'pacman-key --init >/dev/null 2>&1 && pacman-key --populate archlinux >/dev/null 2>&1
            pacman -Syu --noconfirm --needed base-devel git sudo rust >/dev/null 2>&1 || true
            useradd -m builder && echo "builder ALL=(ALL) NOPASSWD: ALL" > /etc/sudoers.d/builder'
fi

echo "==> Building with makepkg (installs the PKGBUILD dependencies, runs the tests)"
inside 'rm -rf /home/builder/lookbook && mkdir -p /home/builder/lookbook
        tar -C /src --exclude=./target --exclude=./.git --exclude=./arch/src --exclude=./arch/pkg \
            --exclude="./arch/*.pkg.tar.*" -cf - . | tar -C /home/builder/lookbook -xf -
        chown -R builder:builder /home/builder/lookbook
        cd /home/builder/lookbook/arch
        sudo -u builder makepkg -sf --noconfirm 2>&1 | grep -E "test result|Finished making|ERROR|error" || true
        pacman -U --noconfirm lookbook-*.pkg.tar.zst >/dev/null 2>&1 || true
        command -v lookbook >/dev/null || { echo "The package did not build or install."; exit 1; }'

echo "==> Installing the real desktop tools (KDE Plasma, Xfce, Cinnamon, MATE)"
# Post-install hooks that need a booted system fail harmlessly in the container.
inside 'pacman -S --noconfirm --needed xfconf cinnamon-desktop mate-desktop mate-settings-daemon \
            plasma-workspace breeze adwaita-cursors dbus >/dev/null 2>&1 || true
        glib-compile-schemas /usr/share/glib-2.0/schemas/'

echo "==> Applying themes on each desktop"
inside 'mkdir -p /tmp/rt && chown builder /tmp/rt && chmod 700 /tmp/rt
        rm -rf /home/builder/.config /home/builder/.icons
        sudo -u builder env XDG_RUNTIME_DIR=/tmp/rt HOME=/home/builder \
            dbus-run-session -- bash /src/tests/desktops-test.sh 2>&1 | grep -vE "dbus-daemon|xfconfd-WARNING"
        exit ${PIPESTATUS[0]}'
