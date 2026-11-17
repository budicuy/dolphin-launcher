#!/usr/bin/env bash
set -euo pipefail

# Build a minimal static ffmpeg binary dedicated to decoding background videos
# (vp9, vp8, h264, av1 -> raw BGRA frames via stdout pipe) for HyperX Launcher.
# Usage: ./scripts/build_minimal_ffmpeg.sh [ffmpeg_source_dir] [output_bin_dir]

FFMPEG_SRC="${1:-/tmp/ffmpeg-src}"
OUT_DIR="${2:-$(cd "$(dirname "$0")/.." && pwd)/target/ffmpeg-minimal}"
FFMPEG_VERSION="${FFMPEG_VERSION:-7.1}"

mkdir -p "$OUT_DIR"

if [ ! -d "$FFMPEG_SRC" ]; then
    echo "Cloning ffmpeg $FFMPEG_VERSION into $FFMPEG_SRC..."
    git clone --depth 1 --branch "n${FFMPEG_VERSION}" https://git.ffmpeg.org/ffmpeg.git "$FFMPEG_SRC"
fi

pushd "$FFMPEG_SRC" >/dev/null

./configure \
    --prefix="$OUT_DIR/prefix" \
    --pkg-config-flags="--static" \
    --extra-ldflags="-static" \
    --enable-static \
    --disable-shared \
    --disable-debug \
    --disable-doc \
    --disable-htmlpages \
    --disable-manpages \
    --disable-podpages \
    --disable-txtpages \
    --disable-ffplay \
    --disable-ffprobe \
    --disable-network \
    --disable-autodetect \
    --disable-everything \
    --enable-demuxer=mov,mp4,matroska,webm \
    --enable-decoder=vp9,vp8,h264,av1 \
    --enable-parser=vp9,h264 \
    --enable-filter=scale,crop,fps,format \
    --enable-protocol=file,pipe \
    --enable-muxer=rawvideo \
    --enable-encoder=rawvideo

make -j"$(nproc)"
cp ffmpeg "$OUT_DIR/ffmpeg"
strip "$OUT_DIR/ffmpeg" || true

popd >/dev/null

echo "Minimal static ffmpeg built at: $OUT_DIR/ffmpeg"
