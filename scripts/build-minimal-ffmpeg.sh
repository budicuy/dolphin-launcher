#!/usr/bin/env bash
set -euo pipefail

FFMPEG_VERSION="${FFMPEG_VERSION:-7.1.1}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
OUT_DIR="${REPO_ROOT}/assets/bin"
OUT_FILE="${OUT_DIR}/ffmpeg-linux-x86_64.zst"
BUILD_ROOT="${FFMPEG_BUILD_DIR:-/tmp/hyperx-ffmpeg-build-${FFMPEG_VERSION}}"

mkdir -p "${OUT_DIR}" "${BUILD_ROOT}"

TARBALL="${BUILD_ROOT}/ffmpeg-${FFMPEG_VERSION}.tar.xz"
SRC_DIR="${BUILD_ROOT}/ffmpeg-${FFMPEG_VERSION}"

if [ ! -f "${TARBALL}" ]; then
    echo "Downloading FFmpeg ${FFMPEG_VERSION}..."
    curl -fL "https://ffmpeg.org/releases/ffmpeg-${FFMPEG_VERSION}.tar.xz" -o "${TARBALL}"
fi

if [ ! -d "${SRC_DIR}" ]; then
    echo "Extracting FFmpeg ${FFMPEG_VERSION}..."
    tar -xf "${TARBALL}" -C "${BUILD_ROOT}"
fi

cd "${SRC_DIR}"

echo "Configuring minimal FFmpeg ${FFMPEG_VERSION}..."
./configure \
    --disable-everything \
    --disable-x86asm \
    --disable-doc \
    --disable-ffplay \
    --disable-ffprobe \
    --disable-network \
    --disable-autodetect \
    --disable-debug \
    --enable-small \
    --enable-ffmpeg \
    --enable-protocol=file,pipe \
    --enable-demuxer=mov,matroska \
    --enable-parser=h264,hevc,vp8,vp9,av1 \
    --enable-decoder=h264,hevc,vp8,vp9,av1 \
    --enable-filter=scale,crop,fps,format \
    --enable-muxer=rawvideo \
    --enable-encoder=rawvideo

echo "Building minimal FFmpeg..."
make -j"$(nproc)" ffmpeg

strip -s ffmpeg
echo "Minimal FFmpeg raw size: $(du -h ffmpeg | cut -f1)"
ldd ffmpeg || true

if command -v zstd >/dev/null 2>&1; then
    zstd -19 -f ffmpeg -o "${OUT_FILE}"
else
    python3 -c '
import sys, zstandard
cctx = zstandard.ZstdCompressor(level=19)
with open(sys.argv[1], "rb") as src, open(sys.argv[2], "wb") as dst:
    dst.write(cctx.compress(src.read()))
' ffmpeg "${OUT_FILE}"
fi

echo "Compressed embedded FFmpeg saved to ${OUT_FILE} ($(du -h "${OUT_FILE}" | cut -f1))"
