#!/bin/sh
# Builds the lens for the KWin on this machine: build.sh <output.so>
set -eu
cd "$(dirname "$0")"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
{ printf 'R"GLSL('; cat ../src/optics.glsl; printf ')GLSL"\n'; } > "$tmp/optics.inc"
moc=$(command -v moc6 || ls /usr/lib/qt6/moc /usr/lib/qt6/libexec/moc /usr/lib64/qt6/libexec/moc /usr/libexec/qt6/moc 2>/dev/null | head -n1)
kwin=$(ls -d /usr/include/kwin /usr/include/KWin 2>/dev/null | head -n1)
flags="$(pkg-config --cflags Qt6Gui Qt6DBus Qt6Quick epoxy wayland-server libdrm) -I$kwin -I/usr/include/KF6/KCoreAddons -I/usr/include/KF6/KConfig -I/usr/include/KF6/KConfigCore -I/usr/include/KF6/KConfigGui -I/usr/include/KF6/KWindowSystem -I/usr/include/KF6"
"$moc" $(printf '%s\n' $flags | grep '^-[ID]') -I. lens.cpp -o "$tmp/lens.moc"
${CXX:-c++} -std=c++23 -O2 -fPIC -shared -fvisibility=hidden -DQT_NO_KEYWORDS -I"$tmp" -I. $flags lens.cpp -o "$tmp/lens.so" -lkwin -lKF6CoreAddons $(pkg-config --libs Qt6Gui Qt6DBus epoxy)
mkdir -p "$(dirname "$1")"; mv "$tmp/lens.so" "$1"
