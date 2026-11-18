# Perombakan Arsitektur Minimal HyperX Launcher (Single-Crate)

* **Author:** budicuy
* **Date:** 2026-11-18

## Overview

HyperX Launcher akan dirombak di dalam git worktree terpisah menjadi satu crate Rust tunggal (`src/backend/`, `src/ui/`, `src/main.rs`) menggantikan 7 crate yang ada saat ini. Tujuannya adalah menghilangkan kompleksitas orkestrasi yang memicu bug pada antrean download, notifikasi, manifest, dan opsi UI yang belum diimplementasikan, sekaligus mengganti Dynamic Island dengan navigasi layar yang responsif dan siap untuk kontroler/gamepad tanpa mouse atau keyboard.

## Analysis

### 1. Risiko Migrasi `config.json` Pengguna Lama
Saat ini `ConfigFileSchema` memakai `schema_version: 1` dan menyimpan field yang akan dihapus (`repositories`, `max_concurrent_downloads`, `download_workers`, `max_download_speed_kbps`, serta opsi `xxmi`, `fps_unlock`, `mangohud`, `gamemode`, `gamescope`). Jika skema baru menolak field lama, daftar game yang sudah terpasang milik pengguna akan gagal dimuat. Solusinya adalah menaikkan `schema_version` menjadi `2`, membaca skema v1 secara permisif tanpa `deny_unknown_fields`, lalu melakukan migrasi otomatis ke v2 secara atomik dengan cadangan `config.json.bak`.

### 2. Penggabungan Manifest Lokal `.json` untuk Dua Protokol Berbeda
`genshin`, `hsr`, dan `zzz` memakai API dinamis HoYoverse (`getGameBranches` + `getBuild` + `getAllGameBasicInfo`), sedangkan `wuwa` memakai daftar URL statis per versi (`version`, `endpoint`, `packs`). Menyatukan seluruh game ke satu file lokal `games.json` tanpa sync GitHub lebih aman menggunakan *tagged enum* (`#[serde(tag = "provider")]` untuk `"sophon"` dan `"kuro"`) agar validasi field per protokol tetap ketat dan tidak tercampur. Untuk `kuro`, pembaruan versi game ke depan bergantung pada pembaruan file manifest lokal `.json` tersebut.

### 3. Penggabungan Modul Download & Penghapusan `FairWorkerPool` / Rate Limiter
Memisahkan **Protocol Planner** (`sophon.rs` dan `kuro.rs` yang menghasilkan `DownloadPlan` terpadu) dari **Unified Download Runner** (1 executor berurutan dengan tepat 4 worker via `tokio::sync::Semaphore::new(4)` dan `CancellationToken` tunggal) mencegah logika *protobuf chunk* tercampur dengan *file-level HTTP range*. Hanya 1 job yang berstatus `Active` pada satu waktu, sedangkan job lain menunggu di status `Queued` (FIFO). Saat startup, jika ada lebih dari 1 `PersistedDownloadState` tertunda, semuanya masuk sebagai `Paused` tanpa dijalankan paralel.

### 4. Penghapusan Dynamic Island → Navigasi Responsif & Siap Controller
Dynamic Island dihapus total karena animasi morphing pill atas menyulitkan navigasi fokus D-pad/controller dan rawan bentrok ruang dengan panel unduhan. Sebagai gantinya, UI menggunakan tata letak responsif berbasis halaman/panel jelas:
- **Sidebar / Nav Bar Utama** dengan akses langsung ke **Library (Home)**, **Downloads (1 halaman unduhan terpadu)**, **Runners (Proton)**, dan **Settings**.
- **Fokus D-pad / Keyboard Terstruktur:** Seluruh elemen interaktif memakai `FocusHandle` dengan urutan navigasi grid/list yang konsisten (`Up`/`Down`/`Left`/`Right`/`Enter`/`Escape`), sehingga penambahan input gamepad (`gilrs` atau event controller) di tahap berikutnya tinggal memetakan tombol controller ke aksi fokus yang sudah ada.
- **Notifikasi Terisolasi (Warning & Error Saja):** `SessionFileLogger` tetap mencatat semua level (`info`, `warn`, `error`) ke file log harian, sedangkan UI toast hanya menampilkan `Warning` (auto-dismiss) dan `Error` (dismiss manual) di pojok kanan atas tanpa menutupi halaman unduhan atau tombol aksi.

### 5. Waktu Kompilasi Single-Crate
Menyatukan 7 crate menjadi 1 crate menghilangkan boilerplate trait `LauncherBackend`, `BackendFuture`, serta duplikasi model domain ↔ persistence. Konsekuensinya, perubahan UI akan me-link ulang unit crate tunggal beserta `gpui-ce`. Untuk menjaga kecepatan `./dev.sh --watch`, konfigurasi `[profile.dev]` dan `[profile.dev.package."*"]` tetap dipertahankan, serta batas modul (`src/backend/` tidak mengimpor `gpui`) dijaga ketat.

## Goals vs. Non-Goals

* **In-Scope Goals:**
  * Penyatuan menjadi 1 crate aplikasi (`src/main.rs`, `src/lib.rs`, `src/backend/`, `src/ui/`).
  * 1 file manifest lokal terformat rapi (`games.json`) tanpa sync GitHub eksternal dan tanpa `RepoManager` / `AddRepo`.
  * Sistem unduhan 1 halaman: maksimal 1 unduhan aktif pada satu waktu dengan 4 worker tetap, antrean FIFO sederhana, tanpa `FairWorkerPool`, tanpa `DownloadSlotCoordinator`, dan tanpa rate limiter.
  * Penyatuan modul resolver/downloader Sophon dan Kuro di bawah satu runner terpadu.
  * Penghapusan Dynamic Island, diganti dengan navigasi layar yang responsif dan siap navigasi fokus D-pad/controller (`Library`, `Downloads`, `Runners`, `Settings`).
  * Penyederhanaan `media.rs` (cache video lokal berbasis `game_id`) dan satu `reqwest::Client` standar dengan retry ringan.
  * Pemangkasan total fitur stub: `XXMI`, `FPS Unlock`, `MangoHud`, `GameMode`, `Gamescope`, `Authkey Export`, dan mode `dev-mock`.
  * Penyederhanaan `./dev.sh` menjadi `--real` (default), `--watch`, dan `--fresh`.
  * Notifikasi UI hanya untuk `Warning` dan `Error` di pojok terpisah dari halaman unduhan.

* **Out-of-Scope Non-Goals:**
  * Multi-download paralel bersamaan atau pembatasan bandwidth (KB/s) di UI.
  * Mode simulasi/mock (`backend/mock` dan `--mock-preset`).
  * Sinkronisasi manifest atau repositori game dari GitHub.
  * Implementasi input driver gamepad/controller fisik pada fase refactor ini (cukup arsitektur fokus UI yang siap dipetakan ke controller pada fase berikutnya).

## Alternatives Weighed

* **Menulis ulang seluruh proyek dari nol tanpa mengambil kode lama:** Ditolak karena berisiko tinggi memunculkan kembali bug pada parser protobuf Sophon, ekstraksi arsip Proton, pelacakan proses anak `umu-run`, dan deserialisasi `config.json`.
* **Mempertahankan Dynamic Island dengan tab yang disederhanakan:** Ditolak oleh penulis karena pill atas dengan animasi morphing tidak ramah untuk navigasi controller/D-pad di berbagai ukuran layar.
* **Mempertahankan struktur 7 crate:** Ditolak oleh penulis karena boilerplate trait `LauncherBackend` dan pemetaan antar-crate memperlambat perubahan serta menyulitkan penyederhanaan menyeluruh.

## Key Decisions & Staging for Next Steps

* **Skema Config v2:** `config.json` dinaikkan ke `schema_version: 2` dengan migrasi otomatis dari v1 agar instalasi game pengguna yang sudah ada tetap aman.
* **Skema Manifest Tunggal (`games.json`):** Menggunakan `#[serde(tag = "provider")]` (`"sophon"` | `"kuro"`) tertanam sebagai seed lokal.
* **UI Tanpa Dynamic Island:** Tata letak responsif dengan navigasi jelas (`Library`, `Downloads`, `Runners`, `Settings`) berbasis `FocusHandle` yang siap untuk input controller.
* **Batas Settings Per-Game:** Hanya menyisakan Executable/Install Path, Launch Args, Env Vars, Proton Runner, Prefix, serta aksi Verify/Update/Uninstall.
* **Eksekusi Terisolasi:** Seluruh perombakan akan dikerjakan di git worktree baru setelah desain dan rencana implementasi disetujui.
