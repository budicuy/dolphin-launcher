# Clean Startup & Removal of Legacy Welcome Screen Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Menghilangkan kedipan *"Welcome to Dolphin"* serta frame kosong saat startup dengan menghapus kode warisan `render_empty_library` dan melakukan pre-hidrasi state lokal secara sinkron sebelum membuka jendela GPUI.

**Architecture:** `LinuxBackend::bootstrap_initial_snapshot_blocking` menjalankan pembacaan snapshot lokal (`bootstrap_impl` + `select_install_impl`) di runtime Tokio internal sebelum jendela dibuka. `frontend/app` menghapus `spawn_bootstrap_sync` yang lama dan menggantinya dengan `hydrate_initial_bootstrap_blocking` sebelum `init_after_launch_coordinator`, sementara `HomeOverlaysView` menghapus tuntas `render_empty_library` (`"Welcome to Dolphin"`).

**Tech Stack:** Rust, GPUI, Tokio (`LinuxBackend`), `dolphin-backend-linux`, `dolphin-ui-shell`, `dolphin-launcher`.

**Spec:** `docs/superpowers/specs/2026-11-20-clean-startup-no-welcome-design.md`

## Global Constraints

- Hapus bersih kode warisan (`render_empty_library`, `"Welcome to Dolphin"`, `#empty_library_open_catalog_btn`, dan `spawn_bootstrap_sync` asinkron pasca-window).
- Pertahankan [`SetupScreen`](frontend/ui_shell/src/views/setup_screen.rs) ketika `setup_completed == false`.
- Tetap jalankan deferred post-render background sync di `LinuxBackend::bootstrap_impl`.
- Tidak ada literal warna (`hsla(`, `rgb(`, `rgba(`) atau standalone `px(` di luar `frontend/ui_kit/src/tokens.rs`.
- `make clippy`, `make test`, dan `make build` wajib lulus.

## Review Focus

- Pembukaan ulang mid-game via System Tray (*Show Launcher*): karena `SessionEntity` kini sudah terisi `RunningState::Running` sebelum `init_after_launch_coordinator` dipanggil, observer dan `AfterLaunchController` wajib tetap sinkron dan tidak memicu `HideToTray` seketika untuk `DOLPHIN_SKIP_TRAY_SESSION_TOKEN`, tetapi tetap merespons `Hide to Tray` manual.
- Error pada `select_install_impl` saat `active_install_id` valid namun detail gagal dimuat: tidak boleh menggagalkan startup launcher; laporkan lewat notifikasi sesi seperti perilaku sebelumnya.
- Pengguna baru (`installs` kosong, `catalog` terisi): `apply_bootstrap` memilih entri katalog pertama sehingga Frame 1 langsung menampilkan hero katalog + tombol Download tanpa `render_empty_library`.
- Kasus ekstrem `installs` dan `catalog` sama-sama kosong: tetap menampilkan `home_overlays_root` bersih (dan banner konektivitas bila non-online) tanpa panik atau kartu *"Welcome to Dolphin"*.
- Tidak memblokir GPUI main thread dari dalam Tokio runtime (blok `block_on` hanya dijalankan sebelum window dibuka dari thread utama non-Tokio).

---

### Task 1: `LinuxBackend::bootstrap_initial_snapshot_blocking` di `backend/linux`

**Files:**
- Modify: `backend/linux/src/lib.rs`
- Modify: `backend/linux/tests/linux_backend_e2e.rs`

**Interfaces:**
- Produces: `pub fn bootstrap_initial_snapshot_blocking(&self) -> Result<(BootstrapSnapshot, Result<Option<InstallDetails>, BackendError>), BackendError>` pada `LinuxBackend`.

- [ ] **Step 1: Tulis failing test `test_e2e_bootstrap_initial_snapshot_blocking_hydrates_install_and_catalog` di `backend/linux/tests/linux_backend_e2e.rs`**

Uji `LinuxBackend::with_config(...)` memanggil `backend.bootstrap_initial_snapshot_blocking()` baik saat `installs` kosong (catalog terisi, details `Ok(None)`) maupun setelah `add_install` (install & `Ok(Some(details))` langsung tersedia sinkron).

- [ ] **Step 2: Jalankan test untuk memverifikasi gagal sebelum implementasi**

Run: `cargo test -p dolphin-backend-linux --test linux_backend_e2e test_e2e_bootstrap_initial_snapshot_blocking`
Expected: FAIL (`no method named bootstrap_initial_snapshot_blocking`).

- [ ] **Step 3: Implementasikan `bootstrap_initial_snapshot_blocking` di `backend/linux/src/lib.rs`**

Gunakan `self.inner.handle.clone().block_on(...)` untuk menjalankan `self.bootstrap_impl()`, lalu jika `snapshot.active_install_id` berisi `Some(id)`, jalankan `self.select_install_impl(&id)` menjadi `Result<Option<InstallDetails>, BackendError>`.

- [ ] **Step 4: Verifikasi test `backend/linux`**

Run: `cargo test -p dolphin-backend-linux --test linux_backend_e2e`
Expected: PASS seluruh test `linux_backend_e2e`.

---

### Task 2: Hapus Kode Warisan `"Welcome to Dolphin"` di `frontend/ui_shell`

**Files:**
- Modify: `frontend/ui_shell/src/views/home_overlays/mod.rs`
- Modify: `frontend/ui_shell/tests/home_overlays_format.rs`

**Interfaces:**
- Removes `HomeOverlaysView::render_empty_library` dan blok `if installs_empty` di `frontend/ui_shell/src/views/home_overlays/mod.rs`.

- [ ] **Step 1: Tulis failing test `home_overlays_has_no_legacy_welcome_screen_and_renders_clean_empty_fallback` di `frontend/ui_shell/tests/home_overlays_format.rs`**

Verifikasi source `frontend/ui_shell/src/views/home_overlays/mod.rs` tidak lagi mengandung `render_empty_library`, `"Welcome to Dolphin"`, maupun `home_empty_library_prompt`.

- [ ] **Step 2: Jalankan test untuk memastikan gagal sebelum penghapusan**

Run: `cargo test -p dolphin-ui-shell --test home_overlays_format home_overlays_has_no_legacy_welcome_screen`
Expected: FAIL (string `"Welcome to Dolphin"` / `render_empty_library` masih ada).

- [ ] **Step 3: Hapus `render_empty_library` dan cabang `if installs_empty` di `frontend/ui_shell/src/views/home_overlays/mod.rs`**

Jika `active_install()` maupun `active_catalog_entry()` sama-sama `None`, kembalikan `home_overlays_root` bersih (tetap pasang `limited_banner` bila `banner_opt.is_some()`). Pastikan semua import yang tidak terpakai bersih.

- [ ] **Step 4: Verifikasi test `home_overlays_format`**

Run: `cargo test -p dolphin-ui-shell --test home_overlays_format`
Expected: PASS semua test `home_overlays_format`.

---

### Task 3: Pre-Hidrasi Sinkron Sebelum Buka Window & Hapus `spawn_bootstrap_sync` di `frontend/app`

**Files:**
- Modify: `frontend/app/src/lib.rs`
- Modify: `frontend/app/src/main.rs`
- Modify: `frontend/app/src/after_launch.rs`
- Modify: `frontend/app/tests/cli_and_startup.rs`

**Interfaces:**
- Consumes: `LinuxBackend::bootstrap_initial_snapshot_blocking` dari Task 1.
- Replaces `spawn_bootstrap_sync` dengan `pub fn hydrate_initial_bootstrap_blocking(backend: &LinuxBackend, library: &Entity<LibraryEntity>, queue: &Entity<QueueUiEntity>, runners: &Entity<RunnersEntity>, session: &Entity<SessionEntity>, cx: &mut gpui::App)`.

- [ ] **Step 1: Tulis failing test `pre_hydration_populates_stores_and_active_details_before_window_render` di `frontend/app/tests/cli_and_startup.rs`**

Jalankan `gpui_platform::headless()` dengan `LinuxBackend::with_config` pada `TempDir`, panggil `dolphin_app::hydrate_initial_bootstrap_blocking(&linux, &library, &queue, &runners, &session, cx)`, dan verifikasi bahwa **segera sebelum `open_window`**, `library` sudah berisi catalog (dan `active_catalog_entry().is_some()`) serta `session.global_settings.setup_completed == false` (untuk config baru), tanpa `spawn_bootstrap_sync` warisan di `frontend/app/src`.

- [ ] **Step 2: Jalankan test untuk verifikasi gagal sebelum implementasi**

Run: `cargo test -p dolphin-launcher --test cli_and_startup pre_hydration_populates_stores`
Expected: FAIL (`hydrate_initial_bootstrap_blocking` belum ada).

- [ ] **Step 3: Ganti `spawn_bootstrap_sync` dengan `hydrate_initial_bootstrap_blocking` di `frontend/app/src/lib.rs` & panggil di `frontend/app/src/main.rs` sebelum `init_after_launch_coordinator`**

- Di `frontend/app/src/lib.rs`: hapus `spawn_bootstrap_sync`, tambahkan `hydrate_initial_bootstrap_blocking` yang mengisi semua entity dan memanggil `lib.select_install` + `lib.set_details` sebelum `open_launcher_window` (bila gagal fetch details, catat notifikasi ke `session`; bila `bootstrap` gagal, catat error notification ke `session`).
- Di `frontend/app/src/main.rs`: panggil `hydrate_initial_bootstrap_blocking(&linux, ...)` **sebelum** membuat `Arc<dyn LauncherBackend>` dan memanggil `init_after_launch_coordinator(window_deps, cx)`.
- Di `frontend/app/src/after_launch.rs`: pada awal `init_after_launch_coordinator`, sinkronkan kondisi `running_state` awal ke `AfterLaunchController` sebelum memasang `cx.observe`, agar reopen mid-game dengan `skip_token` maupun peluncuran baru tetap konsisten sejak Frame 1.

- [ ] **Step 4: Verifikasi seluruh workspace (`make clippy && make test && make build`)**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher/.worktrees/clean-startup && make clippy && make test && make build`
Expected: exit code `0`, seluruh suite lulus, zero warnings.
