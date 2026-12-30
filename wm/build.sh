#!/bin/sh
# Builds the Fable OS window manager: a pinned cosmic-comp release plus fable.patch.
#   ./build.sh [folder]    sources and result go there; default ~/.cache/fable-wm
set -eu
here=$(cd "$(dirname "$0")" && pwd)
dir=${1:-$HOME/.cache/fable-wm}
tag=epoch-1.12.0
mkdir -p "$dir"
[ -d "$dir/src" ] || git clone -q --depth 1 --branch "$tag" https://github.com/pop-os/cosmic-comp "$dir/src"
cd "$dir/src"
if git apply --check "$here/fable.patch" 2>/dev/null; then git apply "$here/fable.patch"
elif ! git apply --check --reverse "$here/fable.patch" 2>/dev/null; then echo "$dir/src has other changes; use an empty folder." >&2; exit 1; fi
# One set of optics for both desktops.
cp "$here/../desktop/src/optics.glsl" src/backend/render/shaders/optics.glsl
# The release asks for whole-program optimisation, which needs far more memory than a small laptop has.
export CARGO_TARGET_DIR="$dir/target" CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 CARGO_PROFILE_RELEASE_STRIP=true
cargo build --release --locked -j"${JOBS:-3}" -p cosmic-comp
echo "$dir/target/release/cosmic-comp"
