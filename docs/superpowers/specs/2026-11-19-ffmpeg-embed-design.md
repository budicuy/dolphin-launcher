# Desain Embed Binary FFmpeg Minimal (Opsi A)

**Tanggal:** 2026-11-19
**Status:** Menunggu Persetujuan

## Tujuan
Menghilangkan ketergantungan pada `ffmpeg` sistem host (`$PATH`) dengan meng-compile binary `ffmpeg` minimal khusus kebutuhan *background video decoder*, mengompresi dan menyematkannya (*embed*) ke dalam binary `dolphin-launcher`, lalu mengekstraknya secara atomik saat runtime.

## Arsitektur & Komponen

1. **Script Build Reproducible (`scripts/build-minimal-ffmpeg.sh`)**
   - Mengunduh source FFmpeg (mis. 7.1.1) ke direktori sementara/cache, melakukan `configure` dengan fitur seminimal mungkin (`--disable-everything`, `--disable-x86asm`, `--disable-network`, `--disable-autodetect`, `--disable-doc`, `--disable-ffplay`, `--disable-ffprobe`, `--enable-small`, `--disable-debug`) dan hanya mengaktifkan komponen yang dipakai `FfmpegSidecarDecoder`:
     - Protocol: `file`, `pipe`
     - Demuxer: `mov` (`.mp4`), `matroska` (`.webm`)
     - Parser & Decoder: `h264`, `hevc`, `vp8`, `vp9`, `av1`
     - Filter: `scale`, `crop`, `fps`, `format`
     - Muxer & Encoder: `rawvideo`
   - Melakukan `strip -s` dan mengompresi binary hasil compile ke `assets/bin/ffmpeg-linux-x86_64.zst`.

2. **Embed & Ekstraksi Atomik di `frontend/ui_shell`**
   - Menyematkan `assets/bin/ffmpeg-linux-x86_64.zst` lewat `include_bytes!` di `frontend/ui_shell/src/views/video_decoder.rs`.
   - Menambahkan `ensure_embedded_ffmpeg(tools_dir: &Path) -> Result<PathBuf, String>`:
     - Menyimpan binary hasil dekompresi dengan nama berversi hash (`ffmpeg-<hash8>`) di `<XDG_DATA_HOME>/dolphin-launcher/tools/`.
     - Jika file sudah ada dan merupakan regular file executable, langsung dikembalikan tanpa menulis ulang ke disk.
     - Jika belum ada, didekompresi menggunakan `zstd` ke file sementara di direktori yang sama, diberi permission `0o755`, lalu di-rename secara atomik.
   - Menghapus fallback `$PATH` sistem host dari `resolve_ffmpeg_binary` / `find_ffmpeg_binary()` sehingga `dolphin-launcher` 100% independen dari `ffmpeg` host.

3. **Dokumentasi & Pengujian**
   - Menghapus prasyarat `ffmpeg terpasang di PATH` dari `README.md` dan memperbarui keterangan `Media & Video`.
   - Menambahkan/memperbarui unit test di `frontend/ui_shell/tests/background_stage.rs` untuk memverifikasi ekstraksi atomik, reuse binary berversi hash, eksekusi `ffmpeg -version` pada binary minimal yang tertanam, serta memastikan `$PATH` tidak lagi dipakai.
