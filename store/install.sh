#!/bin/sh
# Builds Fable Store and installs it for this user only. Run with --remove to take it out again.
set -eu
cd "$(dirname "$0")"
bin="$HOME/.local/bin"; share="${XDG_DATA_HOME:-$HOME/.local/share}"
if [ "${1:-}" = --remove ]; then
    rm -f "$bin/fable-store" "$share/applications/fable-store.desktop" "$share/icons/hicolor/scalable/apps/fable-store.svg"
    echo "Fable Store is removed. Its cache is still in ~/.cache/fable-store."
    exit
fi
for tool in cargo pacman pkexec git curl bwrap; do command -v $tool >/dev/null || { echo "Fable Store needs '$tool'. Install it first." >&2; exit 1; }; done
cargo build --release --locked -j"${JOBS:-2}"
install -Dm755 "${CARGO_TARGET_DIR:-target}/release/fable-store" "$bin/fable-store"
install -Dm644 ui/store.svg "$share/icons/hicolor/scalable/apps/fable-store.svg"
mkdir -p "$share/applications"
sed "s|^Exec=.*|Exec=\"$bin/fable-store\"|" fable-store.desktop > "$share/applications/fable-store.desktop"
# A running panel remembers that this icon was missing.
for g in 0 1 2 3 4 5; do dbus-send --session --type=signal /KIconLoader org.kde.KIconLoader.iconChanged int32:$g 2>/dev/null || true; done
echo "Fable Store is installed. Open it from the app launcher."
