# Embedded Minimal FFmpeg Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Membangun binary `ffmpeg` minimal dari source, menyematkannya terkompresi `zstd` ke dalam `dolphin-launcher`, mengekstraknya secara atomik ke direktori data launcher, dan menghapus pencarian `ffmpeg` dari `$PATH` sistem host.

**Architecture:** Script `scripts/build-minimal-ffmpeg.sh` menghasilkan `assets/bin/ffmpeg-linux-x86_64.zst`. Modul `frontend/ui_shell/src/views/video_decoder.rs` menyematkan aset tersebut dengan `include_bytes!`, menghitung hash pendek, mengekstrak secara atomik dengan `zstd` + `chmod 0755`, dan memakainya di `FfmpegSidecarDecoder::spawn()` tanpa pernah melihat `$PATH`.

**Tech Stack:** FFmpeg (minimal static/stripped build), `zstd`, `sha2`, Rust (`dolphin-ui-shell`).

**Spec:** `docs/superpowers/specs/2026-11-19-ffmpeg-embed-design.md`

## Global Constraints

- Tidak ada pencarian atau eksekusi `ffmpeg` dari `$PATH` sistem host.
- Binary `ffmpeg` minimal harus mendukung `.mp4` (`mov`) dan `.webm` (`matroska`), codec `h264`/`hevc`/`vp8`/`vp9`/`av1`, filter `scale`/`crop`/`fps`/`format`, serta output `rawvideo` `bgra`.
- Ekstraksi runtime harus atomik (tulis ke file temp + `0o755` + rename) dan idempoten.
- `make clippy`, `make test`, dan `make build` harus lulus setelah seluruh perubahan.

## Review Focus

- `ensure_embedded_ffmpeg` tidak gagal saat dipanggil bersamaan atau saat file target sudah ada (reuse langsung).
- `$PATH` yang berisi binary `ffmpeg` palsu/host diabaikan sepenuhnya oleh `find_ffmpeg_binary()` / `resolve_ffmpeg_binary()`.
- Binary `ffmpeg` hasil compile benar-benar dapat menjalankan pipeline `-vf scale=...,crop=...,fps=... -f rawvideo -pix_fmt bgra` pada input `.mp4`/`.webm` uji.
- Permission file hasil ekstraksi di Linux adalah executable (`0o755`).
- `Cargo.toml` di `frontend/ui_shell` hanya menambahkan dependensi workspace yang sudah ada (`zstd`, `sha2`) tanpa dependensi eksternal baru.

---

### Task 1: Build Binary `ffmpeg` Minimal dan Script Reproducible

**Files:**
- Create: `scripts/build-minimal-ffmpeg.sh`
- Create: `assets/bin/ffmpeg-linux-x86_64.zst`

- [ ] **Step 1: Tulis `scripts/build-minimal-ffmpeg.sh`**
  Konfigurasi build minimal FFmpeg (`--disable-everything`, `--disable-x86asm`, `--enable-small`, `--enable-protocol=file,pipe`, `--enable-demuxer=mov,matroska`, `--enable-parser=h264,hevc,vp8,vp9,av1`, `--enable-decoder=h264,hevc,vp8,vp9,av1`, `--enable-filter=scale,crop,fps,format`, `--enable-muxer=rawvideo`, `--enable-encoder=rawvideo`), strip binary, dan kompres dengan `zstd` ke `assets/bin/ffmpeg-linux-x86_64.zst`.

- [ ] **Step 2: Jalankan script build minimal FFmpeg & verifikasi kemampuan binary**
  Jalankan `bash scripts/build-minimal-ffmpeg.sh`, cek ukuran `assets/bin/ffmpeg-linux-x86_64.zst`, dan uji binary hasil ekstrak dengan `-version`, `-demuxers`, `-decoders`, `-filters`.

---

### Task 2: Embed & Ekstraksi Atomik di `video_decoder.rs` + Hapus `$PATH` Fallback

**Files:**
- Modify: `frontend/ui_shell/Cargo.toml`
- Modify: `frontend/ui_shell/src/views/video_decoder.rs`
- Modify: `frontend/ui_shell/tests/background_stage.rs`

- [ ] **Step 1: Tambahkan `zstd` dan `sha2` (workspace) ke `frontend/ui_shell/Cargo.toml`**
- [ ] **Step 2: Perbarui test di `frontend/ui_shell/tests/background_stage.rs` (RED)**
  Tambahkan test untuk `ensure_embedded_ffmpeg`: memverifikasi file terekstrak, executable (`0o755`), reuse idempoten, dapat dijalankan (`-version`), dan `resolve_ffmpeg_binary` mengabaikan `$PATH`.
- [ ] **Step 3: Implementasikan embed + ekstraksi atomik di `frontend/ui_shell/src/views/video_decoder.rs` (GREEN)**
  Sematkan `assets/bin/ffmpeg-linux-x86_64.zst`, implementasikan `ensure_embedded_ffmpeg`, dan hapus pencarian `$PATH` host.
- [ ] **Step 4: Jalankan `cargo test -p dolphin-ui-shell --test background_stage`**

---

### Task 3: Pembaruan `README.md` dan Verifikasi Penuh

**Files:**
- Modify: `README.md`
- Modify: `assets/ATTRIBUTION.md` (catat lisensi FFmpeg LGPL/minimal build jika perlu)

- [ ] **Step 1: Perbarui `README.md`**
  Hapus `- ffmpeg terpasang di PATH` dari `Prasyarat Sistem` dan perbarui baris `Media & Video` di `Tech Stack`.
- [ ] **Step 2: Jalankan `make clippy && make test && make build` & commit di `feat/ffmpeg-embed`**
