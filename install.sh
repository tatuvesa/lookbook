#!/usr/bin/env bash
# Builds Lookbook and installs it for the current user only (no sudo).
#   ./install.sh            build and install
#   ./install.sh uninstall  remove it again
set -euo pipefail
cd "$(dirname "$0")"

BIN="$HOME/.local/bin/lookbook"
DESKTOP="$HOME/.local/share/applications/dev.lookbook.Lookbook.desktop"
ICON="$HOME/.local/share/icons/hicolor/scalable/apps/dev.lookbook.Lookbook.svg"

if [[ "${1:-}" == "uninstall" ]]; then
    rm -f "$BIN" "$DESKTOP" "$ICON"
    echo "Removed Lookbook. Installed themes in ~/.local/share/icons were left alone."
    exit 0
fi

if ! command -v cargo >/dev/null; then
    echo "Rust is needed to build Lookbook. On Arch, install it with: sudo pacman -S rust" >&2
    exit 1
fi
cargo build --release --locked
install -Dm755 target/release/lookbook "$BIN"
install -Dm644 data/dev.lookbook.Lookbook.svg "$ICON"
mkdir -p "$(dirname "$DESKTOP")"
sed "s|^Exec=.*|Exec=$BIN|" data/dev.lookbook.Lookbook.desktop > "$DESKTOP"
update-desktop-database -q "$(dirname "$DESKTOP")" 2>/dev/null || true
echo "Installed. Open Lookbook from your app launcher, or run $BIN"
