#!/bin/sh
# Compiles the widget glass. The KWin lens includes src/optics.glsl by itself.
cd "$(dirname "$0")" && tmp=$(mktemp -d) && sed -e '/^\/\/OPTICS/{r optics.glsl' -e 'd}' lens.frag > "$tmp/lens.frag" &&
"$(command -v qsb || echo /usr/lib/qt6/bin/qsb)" --glsl "100 es,120,150" --hlsl 50 --msl 12 -o ../common/lens.frag.qsb "$tmp/lens.frag"; rm -rf "$tmp"
