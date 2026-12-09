#!/usr/bin/env bash
# M0 mobile spike (Task 0.2): build llama-server and llama-bench for Android arm64-v8a.
# Usage: research/mobile-spike/build-llama-android.sh [cpu|opencl]
# Needs: NDK r28+ (ANDROID_NDK_HOME or ~/Android/Sdk/ndk/<version>), cmake, ninja (the SDK's cmake package ships both).
# Output: research/mobile-spike/out/<variant>/{llama-server,llama-bench}
set -euo pipefail

VARIANT="${1:-cpu}"
LLAMA_TAG="b11280" # same build as the desktop app (apps/desktop/scripts/fetch-llama.mjs)
# A shallow clone has no git history, so the build number would be 1 (llama-server --version);
# it is passed explicitly. The web UI is not embedded: PLA runs the server with --no-webui, and
# fetching the UI from Hugging Face at build time fails offline or picks mismatched "latest" assets.
API_LEVEL=30       # spec MOB-PLT-002: minSdk 30
HERE="$(cd "$(dirname "$0")" && pwd)"
CACHE="$HERE/.cache"
SDK="${ANDROID_HOME:-$HOME/Android/Sdk}"
NDK="${ANDROID_NDK_HOME:-$(ls -d "$SDK"/ndk/* 2>/dev/null | sort -V | tail -1)}"
CMAKE_DIR="$(ls -d "$SDK"/cmake/* 2>/dev/null | sort -V | tail -1)"

[ -d "$NDK" ] || { echo "NDK not found; install it with sdkmanager (see README.md)" >&2; exit 1; }
NDK_MAJOR="$(sed -n 's/^Pkg.Revision *= *\([0-9]*\).*/\1/p' "$NDK/source.properties")"
[ "$NDK_MAJOR" -ge 28 ] || { echo "NDK r28+ needed for 16 KB pages, found r$NDK_MAJOR" >&2; exit 1; }
[ -n "$CMAKE_DIR" ] && export PATH="$CMAKE_DIR/bin:$PATH"
command -v cmake >/dev/null && command -v ninja >/dev/null || { echo "cmake and ninja needed" >&2; exit 1; }

SRC="$CACHE/llama.cpp-$LLAMA_TAG"
if [ ! -d "$SRC" ]; then
  mkdir -p "$CACHE"
  git clone --quiet --depth 1 --branch "$LLAMA_TAG" https://github.com/ggml-org/llama.cpp "$SRC"
fi

EXTRA=()
case "$VARIANT" in
  cpu) ;;
  opencl)
    # Adreno GPUs (Snapdragon). Q3_K is not an OpenCL type; this matters only for Q4_0/Q4_K/Q8_0 models.
    OCL="$CACHE/opencl"
    if [ ! -f "$OCL/lib/libOpenCL.so" ]; then
      git clone --quiet --depth 1 https://github.com/KhronosGroup/OpenCL-Headers "$OCL/OpenCL-Headers"
      git clone --quiet --depth 1 https://github.com/KhronosGroup/OpenCL-ICD-Loader "$OCL/OpenCL-ICD-Loader"
      cmake -S "$OCL/OpenCL-ICD-Loader" -B "$OCL/icd-build" -G Ninja \
        -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake" \
        -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM="android-$API_LEVEL" \
        -DOPENCL_ICD_LOADER_HEADERS_DIR="$OCL/OpenCL-Headers" -DCMAKE_BUILD_TYPE=Release
      cmake --build "$OCL/icd-build"
      mkdir -p "$OCL/lib" && cp "$OCL/icd-build/libOpenCL.so" "$OCL/lib/"
    fi
    EXTRA=(-DGGML_OPENCL=ON -DOpenCL_INCLUDE_DIR="$OCL/OpenCL-Headers" -DOpenCL_LIBRARY="$OCL/lib/libOpenCL.so")
    ;;
  *) echo "variant must be cpu or opencl" >&2; exit 1 ;;
esac

BUILD="$CACHE/build-$VARIANT"
cmake -S "$SRC" -B "$BUILD" -G Ninja \
  -DCMAKE_TOOLCHAIN_FILE="$NDK/build/cmake/android.toolchain.cmake" \
  -DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM="android-$API_LEVEL" \
  -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF \
  -DGGML_NATIVE=OFF -DGGML_CPU_KLEIDIAI=ON -DGGML_OPENMP=OFF -DGGML_LLAMAFILE=OFF \
  -DLLAMA_OPENSSL=OFF -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_EXAMPLES=OFF \
  -DLLAMA_BUILD_NUMBER="${LLAMA_TAG#b}" -DLLAMA_USE_PREBUILT_UI=OFF -DLLAMA_BUILD_UI=OFF \
  "${EXTRA[@]}"
cmake --build "$BUILD" --target llama-server llama-bench

OUT="$HERE/out/$VARIANT"
mkdir -p "$OUT"
cp "$BUILD/bin/llama-server" "$BUILD/bin/llama-bench" "$OUT/"
"$NDK"/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-strip "$OUT"/llama-*

# 16 KB pages (spec PLAY-2): every LOAD segment must be aligned to 0x4000 or more.
READELF="$NDK/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-readelf"
for bin in "$OUT"/llama-*; do
  while read -r align; do
    (( align >= 16384 )) || { echo "$bin: LOAD alignment $align is below 16 KB" >&2; exit 1; }
  done < <("$READELF" -lW "$bin" | awk '$1=="LOAD" {print $NF}')
done
ls -lh "$OUT"
echo "ok: $VARIANT build in $OUT (16 KB aligned)"
