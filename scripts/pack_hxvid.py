#!/usr/bin/env python3
"""Pack an MP4 video into a pure-Rust .hxvid (HXVID001) archive."""

from __future__ import annotations

import argparse
import glob
import os
import shutil
import struct
import subprocess
import tempfile

MAGIC = b"HXVID001"
SAMPLE_RATE = 48000
CHANNELS = 2


def compress_zstd(raw_bytes: bytes) -> bytes:
    try:
        import zstandard as zstd  # type: ignore

        return zstd.ZstdCompressor(level=19).compress(raw_bytes)
    except ImportError:
        proc = subprocess.run(
            ["zstd", "-19", "-q", "-c"],
            input=raw_bytes,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=True,
        )
        return proc.stdout


def probe_video(input_mp4: str) -> tuple[int, int, int, int]:
    out = subprocess.check_output(
        [
            "ffprobe",
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,r_frame_rate",
            "-of",
            "csv=p=0",
            input_mp4,
        ],
        text=True,
    ).strip()
    w_s, h_s, rate_s = out.split(",")
    num_s, den_s = rate_s.split("/")
    return int(w_s), int(h_s), int(num_s), int(den_s)


def pack_hxvid(input_mp4: str, output_hxvid: str, qscale: int) -> None:
    width, height, fps_num, fps_den = probe_video(input_mp4)

    with tempfile.TemporaryDirectory(prefix="hxvid_") as tmpdir:
        frame_pattern = os.path.join(tmpdir, "frame_%06d.jpg")
        pcm_path = os.path.join(tmpdir, "audio.pcm")

        subprocess.run(
            [
                "ffmpeg",
                "-y",
                "-v",
                "error",
                "-i",
                input_mp4,
                "-q:v",
                str(qscale),
                "-pix_fmt",
                "yuvj420p",
                frame_pattern,
            ],
            check=True,
        )

        # Extract 48kHz stereo s16le PCM (if audio stream exists)
        has_audio = (
            subprocess.check_output(
                [
                    "ffprobe",
                    "-v",
                    "error",
                    "-select_streams",
                    "a:0",
                    "-show_entries",
                    "stream=codec_type",
                    "-of",
                    "csv=p=0",
                    input_mp4,
                ],
                text=True,
            ).strip()
            != ""
        )

        if has_audio:
            subprocess.run(
                [
                    "ffmpeg",
                    "-y",
                    "-v",
                    "error",
                    "-i",
                    input_mp4,
                    "-vn",
                    "-f",
                    "s16le",
                    "-acodec",
                    "pcm_s16le",
                    "-ar",
                    str(SAMPLE_RATE),
                    "-ac",
                    str(CHANNELS),
                    pcm_path,
                ],
                check=True,
            )
            with open(pcm_path, "rb") as f:
                raw_pcm = f.read()
            audio_zstd = compress_zstd(raw_pcm)
        else:
            audio_zstd = b""

        frame_paths = sorted(glob.glob(os.path.join(tmpdir, "frame_*.jpg")))
        if not frame_paths:
            raise RuntimeError(f"No JPEG frames extracted from {input_mp4}")

        frames_data = []
        for p in frame_paths:
            with open(p, "rb") as f:
                frames_data.append(f.read())

        frame_count = len(frames_data)
        header_len = 44
        table_len = frame_count * 8
        audio_offset = header_len + table_len
        audio_len = len(audio_zstd)

        os.makedirs(os.path.dirname(os.path.abspath(output_hxvid)), exist_ok=True)
        with open(output_hxvid, "wb") as out:
            out.write(
                struct.pack(
                    "<8sIIIIIIHHII",
                    MAGIC,
                    width,
                    height,
                    fps_num,
                    fps_den,
                    frame_count,
                    SAMPLE_RATE,
                    CHANNELS,
                    0,
                    audio_offset,
                    audio_len,
                )
            )

            cursor = audio_offset + audio_len
            for frame in frames_data:
                out.write(struct.pack("<II", cursor, len(frame)))
                cursor += len(frame)

            out.write(audio_zstd)
            for frame in frames_data:
                out.write(frame)

    size_mb = os.path.getsize(output_hxvid) / (1024 * 1024)
    print(
        f"Packed {output_hxvid}: {width}x{height} @ {fps_num}/{fps_den}fps, "
        f"{frame_count} frames, audio={audio_len}B, total={size_mb:.2f} MiB"
    )


def main() -> None:
    parser = argparse.ArgumentParser(description="Pack MP4 into .hxvid archive")
    parser.add_argument("input_mp4", help="Source MP4 path")
    parser.add_argument("output_hxvid", help="Destination .hxvid path")
    parser.add_argument("--qscale", type=int, default=3, help="FFmpeg JPEG q:v (default: 3)")
    args = parser.parse_args()

    if shutil.which("ffmpeg") is None or shutil.which("ffprobe") is None:
        raise RuntimeError("ffmpeg and ffprobe are required")

    pack_hxvid(args.input_mp4, args.output_hxvid, args.qscale)


if __name__ == "__main__":
    main()
