#!/bin/sh
# SPDX-License-Identifier: MIT
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)
revision=1bcc369e89f08243e0a462882fb1f3e42e51de3a
out=${SNES9X_TRIAL_OUT:-"$root/target/snes9x-trial"}
source_dir=${SNES9X_SOURCE:-"$root/vendor/snes9x"}
mkdir -p "$out"
if [ ! -d "$source_dir/.git" ] && [ ! -f "$source_dir/UPSTREAM_REVISION" ]; then
    git init "$source_dir"
    git -C "$source_dir" fetch --depth 1 https://github.com/snes9xgit/snes9x.git "$revision"
    git -C "$source_dir" checkout --detach FETCH_HEAD
fi
if [ -f "$source_dir/UPSTREAM_REVISION" ]; then
actual_revision=$(cat "$source_dir/UPSTREAM_REVISION")
else
actual_revision=$(git -C "$source_dir" rev-parse HEAD)
fi
[ "$actual_revision" = "$revision" ] || {
    echo "Expected Snes9x revision $revision in $source_dir" >&2; exit 1;
}
if [ -d "$source_dir/.git" ] && [ -n "$(git -C "$source_dir" status --porcelain --untracked-files=no)" ]; then
    echo "Snes9x source has tracked modifications; use a clean checkout" >&2; exit 1;
fi
case ${SNES9X_PLATFORM:-$(uname -s)} in
    # A static archive of wasm objects, linked into the Rust wasm module.
    emscripten) platform=emscripten; library=snes9x_libretro_emscripten.bc; cc=emcc; cxx=em++ ;;
    Darwin) platform=osx; library=snes9x_libretro.dylib; cc=cc; cxx=c++ ;;
    Linux) platform=unix; library=snes9x_libretro.so; cc=cc; cxx=c++ ;;
    MINGW*|MSYS*|CYGWIN*) platform=win; library=snes9x_libretro.dll; cc=gcc; cxx=g++ ;;
    *) echo "Snes9x build supports macOS, Linux, Windows (MinGW) and emscripten" >&2; exit 1 ;;
esac
make=${MAKE:-$(command -v make || command -v mingw32-make)}
python=${PYTHON:-$(command -v python3 || command -v python)}
"$python" "$root/tools/snes9x-trial/patch_core.py" "$source_dir" "$out/patched"
build_source="$out/patched"
# MinGW: link winpthread statically too, so the DLL needs only system DLLs.
set --
[ "$platform" = win ] && set -- LD="${CXX:-$cxx} -static"
# Plain wasm objects (no LTO bitcode), archived with an index rust-lld reads.
[ "$platform" = emscripten ] && set -- AR=emar LTO= fpic=
# fpic avoids upstream's obsolete macOS deployment-target autodetection.
"$make" -C "$build_source/libretro" -j "${JOBS:-4}" platform="$platform" \
    CC="${CC:-$cc}" CXX="${CXX:-$cxx}" fpic=-fPIC "$@" > "$out/build.log" 2>&1 || {
    tail -60 "$out/build.log" >&2; exit 1;
}
cp "$build_source/libretro/$library" "$out/$library"
cp "$source_dir/LICENSE" "$out/SNES9X-LICENSE"
printf '%s\n' "$revision" > "$out/revision.txt"
cp "$build_source/.mmx-patch-sha256" "$out/patch-sha256.txt"
# The trial harness is a macOS/Linux debugging aid; the game only needs the library.
[ "$platform" = osx ] || [ "$platform" = unix ] || { echo "$out/$library"; exit 0; }
"${CXX:-$cxx}" -std=c++17 -O3 -Wall -Wextra -I"$source_dir/libretro" -I"$root/tools/snes9x-trial" \
    "$root/tools/snes9x-trial/harness.cpp" "$out/$library" -Wl,-rpath,"$out" -o "$out/snes9x-trial"
if [ "$platform" = osx ]; then
    install_name_tool -change "$library" "@executable_path/$library" "$out/snes9x-trial"
fi
echo "$out/snes9x-trial"
