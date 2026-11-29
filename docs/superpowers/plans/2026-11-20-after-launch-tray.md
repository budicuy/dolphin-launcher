# After Launch Module & System Tray Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Memisahkan dan menyatukan seluruh fitur *After Launch* ke file khusus `after_launch`, menjadikan mode **System Tray** aktif sebagai default (tutup window -> 0 MiB VRAM & ~0% CPU saat game berjalan, buka kembali otomatis saat game selesai), dan tetap keluar penuh saat tombol `X` diklik manual.

**Architecture:** Enum `AfterLaunchAction { SystemTray, KeepOpen, ExitLauncher }` di `shared/domain` dipersistenkan dengan migrasi kompatibel di `backend/linux`. Pengaturan UI/state dipusatkan di `frontend/ui_shell/src/views/island_panels/settings_panel/after_launch.rs`, sementara lifecycle jendela GPUI (`QuitMode::Explicit`) + System Tray (`ksni` StatusNotifierItem) diorkestrasi di `frontend/app/src/after_launch.rs`.

**Tech Stack:** Rust, GPUI (`QuitMode::Explicit`, `remove_window`, `on_window_should_close`), `ksni` (StatusNotifierItem D-Bus / `zbus`), `dolphin-domain`, `dolphin-backend-linux`, `dolphin-ui-shell`, `dolphin-app`.

**Spec:** `docs/superpowers/specs/2026-11-20-after-launch-tray-design.md`

## Global Constraints

- `AfterLaunchAction::SystemTray` wajib menjadi nilai default.
- Tombol tutup `X` manual pada jendela launcher harus selalu keluar penuh dari aplikasi (`cx.quit()`).
- Saat game berjalan dengan `AfterLaunchAction::SystemTray`, jendela GPUI ditutup via `remove_window()` agar surface GPU/Vulkan lepas (**0 MiB VRAM**, **~0% CPU**) sambil ikon tray aktif, dan terbuka kembali otomatis ketika `RunningState` kembali ke `Idle`.
- Kode lama `exit_after_launch` di Settings Panel & `sections.rs` dipindah dan disatukan ke file `after_launch`.
- `make clippy`, `make test`, dan `make build` harus lulus setelah semua perubahan selesai.

## Review Focus

- `config.json` lama dengan `exit_after_launch: true` dan tanpa field `after_launch` terbaca sebagai `AfterLaunchAction::ExitLauncher`, sedangkan `config.json` baru/kosong terbaca sebagai `AfterLaunchAction::SystemTray`.
- Saat `Show Launcher` diklik dari tray ketika game masih berjalan, jendela terbuka kembali tanpa ter-tutup ulang oleh transisi `Preparing -> Launching -> Running` yang masih berjalan (`hidden_for_game` dan edge transition guard mencegah auto-hide berulang dalam satu sesi game yang sama).
- Saat tombol `X` diklik manual di `Idle`, `on_window_should_close` memanggil `cx.quit()` meskipun `QuitMode::Explicit` dipakai.
- Saat game crash atau dihentikan (`Stop Game` dari tray atau keluar normal), `RunningState::Idle` memulihkan jendela launcher secara otomatis jika `hidden_for_game == true`.
- Implementasi ikon tray tidak panic/crash apabila desktop environment tidak memiliki D-Bus `StatusNotifierWatcher` (gagal dengan graceful warning, bukan crash aplikasi).

---

### Task 1: Domain `AfterLaunchAction` + Migrasi & Persistensi Backend

**Files:**
- Modify: `shared/domain/src/settings.rs`
- Modify: `shared/domain/tests/domain_models.rs`
- Modify: `backend/linux/src/store.rs`
- Modify: `backend/linux/src/ops/runner_prefix_ops.rs`
- Modify: `backend/linux/src/ops/launch_ops.rs`
- Modify: `backend/linux/tests/launch_engine.rs`

- [ ] **Step 1: Tambahkan `AfterLaunchAction` (`SystemTray` default, `KeepOpen`, `ExitLauncher`) di `shared/domain/src/settings.rs`**
  Perbarui `GlobalSettings` & `GlobalSettingsPatch` menggunakan `after_launch: AfterLaunchAction` (dengan `#[serde(default)]` dan helper `exit_after_launch(&self) -> bool`).

- [ ] **Step 2: Implementasikan persistensi & migrasi legacy `exit_after_launch` di `backend/linux/src/store.rs`, `runner_prefix_ops.rs`, dan `launch_ops.rs`**
  Pastikan jika `PersistedGlobalSettings.after_launch` bernilai `None` di `config.json` lama, maka `exit_after_launch: true` dimigrasikan menjadi `AfterLaunchAction::ExitLauncher` dan `false` menjadi `AfterLaunchAction::SystemTray`.

- [ ] **Step 3: Perbarui & tambah unit test domain dan store migrasi (`cargo test -p dolphin-domain -p dolphin-backend-linux`)**

---

### Task 2: Migrasi UI & State Pengaturan ke `settings_panel/after_launch.rs`

**Files:**
- Create: `frontend/ui_shell/src/views/island_panels/settings_panel/after_launch.rs`
- Modify: `frontend/ui_shell/src/state/settings_helpers.rs`
- Modify: `frontend/ui_shell/src/views/island_panels/settings_panel/mod.rs`
- Modify: `frontend/ui_shell/src/views/island_panels/settings_panel/sections.rs`
- Modify: `frontend/ui_shell/tests/pages_state.rs`
- Modify: `frontend/ui_shell/tests/island_panels.rs`
- Modify: `frontend/ui_shell/tests/store_and_assets.rs`

- [ ] **Step 1: Perbarui `settings_helpers.rs` untuk `after_launch: Option<AfterLaunchAction>`**
- [ ] **Step 2: Buat `frontend/ui_shell/src/views/island_panels/settings_panel/after_launch.rs` berisi helper state (`after_launch`, `set_after_launch`, `sync_after_launch_from_diff`) dan komponen render `"After Launch"` (3 opsi: `System Tray`, `Keep Open`, `Exit Launcher`)**
- [ ] **Step 3: Bersihkan logika & render `exit_after_launch` dari `settings_panel/mod.rs` dan `sections.rs` agar memanggil modul `after_launch`**
- [ ] **Step 4: Perbarui & tambah test UI state/panel (`cargo test -p dolphin-ui-shell`)**

---

### Task 3: System Tray (`ksni`) & Window Lifecycle di `frontend/app/src/after_launch.rs`

**Files:**
- Modify: `Cargo.toml` (tambah `ksni = "0.3"`)
- Modify: `frontend/app/Cargo.toml` (tambah `ksni`, `dolphin-domain`, `image` / akses logo aset jika dibutuhkan untuk pixmap tray)
- Create: `frontend/app/src/after_launch.rs`
- Modify: `frontend/app/src/lib.rs` (ekspor `pub mod after_launch;`)
- Modify: `frontend/app/src/main.rs` (ubah ke `QuitMode::Explicit` & delegasikan lifecycle ke `after_launch.rs`)
- Modify: `frontend/app/tests/cli_and_startup.rs` (tambah unit test state machine `AfterLaunchController` / transisi hide-on-play & restore-on-exit & manual-close-quits)

- [ ] **Step 1: Tambahkan dependensi `ksni = "0.3"` di `Cargo.toml` dan `frontend/app/Cargo.toml`**
- [ ] **Step 2: Tulis state machine murni & test transisi di `frontend/app/src/after_launch.rs` + `tests/cli_and_startup.rs` (RED → GREEN):**
  - Verifikasi transisi `should_hide_to_tray`, `should_restore_from_tray`, edge-trigger agar satu sesi game hanya auto-hide sekali saat baru dimulai (jika user klik `Show Launcher` saat game masih jalan, jendela tetap terbuka), dan penutupan manual (`X`) selalu menandakan exit aplikasi.
- [ ] **Step 3: Implementasikan `DolphinTray` (`ksni::Tray`) dengan menu `Show Launcher`, `Stop Game`, `Quit` dan hubungkan ke GPUI `QuitMode::Explicit` + `on_window_should_close` + observer `SessionEntity` di `frontend/app/src/main.rs` & `after_launch.rs`**
- [ ] **Step 4: Verifikasi penuh `make clippy && make test && make build` dan commit di `feat/after-launch-tray`**
