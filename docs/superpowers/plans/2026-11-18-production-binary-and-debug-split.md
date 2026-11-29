# Production Binary Optimization & Debug/Dev Code Separation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Memisahkan kode debugging/development dari build production dan mengoptimalkan ukuran serta kecepatan startup binary `--release` `dolphin-launcher`, lalu membandingkan ukuran binary dan waktu startup sebelum vs sesudah.

**Architecture:** Menghilangkan aset gambar background `assets/dev_bg/` (11 MB) yang masih tertanam di binary melalui `rust-embed`, membatasi kode instrumentasi `debug_*` di `NotificationIsland` serta helper dev/mock di balik `#[cfg(any(test, feature = "test-helpers"))]` / `dev-mock`, dan mengoptimalkan `[profile.release]` (`lto = "fat"`, `panic = "abort"`, `strip = true`, `codegen-units = 1`).

**Tech Stack:** Rust, Cargo `[profile.release]`, `rust-embed`, GPUI (`gpui-ce`).

## Global Constraints
- Tetap pertahankan kompatibilitas seluruh test (`cargo test --workspace` dan `cargo clippy --workspace --all-targets --all-features -- -D warnings` harus lulus 100%).
- Jangan menghapus fitur production (`game_icons`, `fonts`, `icons`, `LinuxBackend`, pure-video `BackgroundStage`, `fast_startup`).
- Kerjakan perubahan di worktree `.worktrees/fast-startup` terlebih dahulu.

## Review Focus
- Pengukuran *baseline* `--release` sebelum perubahan (ukuran binary `target/release/dolphin-launcher` dan waktu startup nyata).
- `NotificationIsland` `debug_*` bounds dan closure `on_children_prepainted` benar-benar tidak masuk ke build production, tetapi tetap aktif saat menjalankan `cargo test`.
- `assets/dev_bg/*` (11 MB) tidak tertanam ke binary production lewat `DolphinAssets`.
- Build production `cargo build --release -p dolphin-launcher` dan eksekusi binary produksi berjalan normal tanpa error, lalu ukur ukuran & kecepatan startup sesudah optimasi.

---

### Task 1: Pengukuran Baseline Production Build (Sebelum Optimasi)

**Files:**
- Read/Run: `Cargo.toml`, `target/release/dolphin-launcher`

- [ ] **Step 1: Build binary `--release` baseline dan catat ukuran + waktu startup**
  Jalankan: `cargo build --release -p dolphin-launcher`
  Catat ukuran `ls -lh target/release/dolphin-launcher` dan ukur waktu startup awal binary.

---

### Task 2: Hapus Aset `dev_bg` (11 MB) dari Binary Production (`DolphinAssets`)

**Files:**
- Modify: `frontend/ui_shell/src/assets/mod.rs`
- Modify: `shared/domain/src/catalog.rs`
- Modify: `frontend/ui_shell/tests/store_and_assets.rs`

- [ ] **Step 1: Kecualikan `dev_bg/*` dari `DolphinAssets` (`#[exclude = "dev_bg/*"]`)**
  Pada `frontend/ui_shell/src/assets/mod.rs`, tambahkan `#[exclude = "dev_bg/*"]` pada `#[derive(RustEmbed)]` (atau hapus referensi `dev_bg/preview_*.webp` dari `shared/domain/src/catalog.rs` untuk non-test).
- [ ] **Step 2: Perbarui `frontend/ui_shell/tests/store_and_assets.rs`**
  Pastikan test memverifikasi `dev_bg/` **tidak** ikut tertanam di `DolphinAssets`, sedangkan `fonts/` dan `icons/` tetap ada.
- [ ] **Step 3: Verifikasi test aset**
  Jalankan: `cargo test -p dolphin-ui-shell --test store_and_assets`

---

### Task 3: Pisahkan Kode Debugging `NotificationIsland` & Dev Helpers dari Build Production

**Files:**
- Modify: `frontend/ui_shell/Cargo.toml`
- Modify: `frontend/ui_shell/src/views/notification_island/mod.rs`
- Modify: `frontend/ui_shell/src/views/notification_island/history_and_toasts.rs`

- [ ] **Step 1: Tambahkan feature `test-helpers` pada `frontend/ui_shell/Cargo.toml`**
  Aktifkan `test-helpers` di `[dev-dependencies]` atau `#[cfg(any(test, feature = "test-helpers"))]` untuk test integrasi `ui_shell`.
- [ ] **Step 2: Bungkus seluruh field, method, dan closure `debug_*` di `NotificationIsland`**
  Beri atribut `#[cfg(any(test, feature = "test-helpers"))]` pada:
  - Field `debug_shell_bounds`, `debug_active_avatar_count`, `debug_idle_*_bounds`, `debug_copy_bounds`.
  - Seluruh method `pub fn debug_*`.
  - Penangkapan bounds di `on_children_prepainted` dalam `mod.rs` dan `history_and_toasts.rs`.
- [ ] **Step 3: Verifikasi test `notification_island` dan clippy**
  Jalankan: `cargo test -p dolphin-ui-shell --features test-helpers --test notification_island`

---

### Task 4: Optimasi `[profile.release]` & Pengukuran Akhir Production Build

**Files:**
- Modify: `Cargo.toml`

- [ ] **Step 1: Optimalkan `[profile.release]` di `Cargo.toml`**
  Ubah `[profile.release]` menjadi:
  ```toml
  [profile.release]
  opt-level = 3
  lto = "fat"
  panic = "abort"
  strip = true
  codegen-units = 1
  ```
- [ ] **Step 2: Verifikasi penuh & Build Production Final**
  Jalankan `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace --all-features`, dan `cargo build --release -p dolphin-launcher`.
- [ ] **Step 3: Jalankan binary production & bandingkan Sebelum vs Sesudah**
  Catat ukuran binary `target/release/dolphin-launcher` baru dan jalankan aplikasi untuk memverifikasi startup & tampilan UI berjalan lancar, lalu sajikan tabel perbandingan Sebelum vs Sesudah.
