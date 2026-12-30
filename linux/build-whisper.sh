#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
revision=306c88f4d1286aec1bf96e544632897886af5501
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
src="$work/source"
mkdir -p "$src"
if [[ ! -e "$src/.git" ]]; then
  git init -q "$src"
fi
git -C "$src" fetch --depth=1 https://github.com/ggml-org/whisper.cpp.git "$revision"
git -C "$src" checkout -q --detach FETCH_HEAD
test "$(git -C "$src" rev-parse HEAD)" = "$revision"
cmake -S "$src" -B "$work/build" -DCMAKE_BUILD_TYPE=Release \
  -DBUILD_SHARED_LIBS=OFF -DGGML_NATIVE=OFF -DGGML_OPENMP=OFF \
  -DGGML_AVX=OFF -DGGML_AVX2=OFF -DGGML_FMA=OFF -DGGML_F16C=OFF \
  -DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_SERVER=OFF -DWHISPER_BUILD_EXAMPLES=ON
cmake --build "$work/build" --target whisper-cli --parallel 3
install -Dm755 "$work/build"/bin/whisper-cli target/whisper/whisper-cli
install -Dm644 "$src/LICENSE" target/whisper/LICENSE-whisper.cpp
