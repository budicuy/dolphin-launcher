# Optimasi Notifikasi Update Proton & Launcher (UI Gamepad Mode + Cache 15 Menit) — Writing Plan

> **Untuk eksekutor:** Jalankan rencana ini menggunakan skill `swarm-executor` (Worker Neon Low, Verifier Neon High, terisolasi di `.worktree/gamepad-update-notifications` yang di-branch dari `HEAD`). Pindahkan (`mv`) dokumen desain (`docs/brains/design/2026-12-06-gamepad-update-notifications-design.md`) dan rencana ini (`docs/brains/plan/2026-12-06-gamepad-update-notifications-plan.md`) ke `.worktree/gamepad-update-notifications` sebelum commit awal. Jangan commit ke branch `main`/`master`.

**Tujuan:** Menambahkan ikon Settings dengan badge counter update gabungan di Top Bar Gamepad Mode, badge counter per kategori (`Dolphin Proton` & `Launcher Updates`) di left rail Settings Gamepad Mode, serta auto-check update pasca Instant Startup dengan cache TTL 15 menit, periodic idle check 15 menit (terlarang saat game berjalan), dan manual Check Update bypass cache.
**Arsitektur:** `crates/storage/src/fast_startup.rs` mengelola cache TTL 15 menit (`900 detik`) untuk Proton dan Dolphin Launcher (per channel & versi/commit terpasang). `crates/backend-linux` menyerialisasi akses `StartupSyncCache` melalui `sync_cache_lock` (`read_sync_cache`/`update_sync_cache` pasca-`.await`), menjalankan auto-check pasca `POST_RENDER_SYNC_DELAY` (120 ms) dan periodik 15 menit hanya saat `RunningState::Idle` (tanpa info/error toast), sementara UI Gamepad Mode (`top_bar.rs`, `mod.rs`, `settings_panel.rs`) merender ikon Settings + badge counter dari `SessionState`.
**Tech Stack:** Rust Edition 2024, Cargo Workspace (`dolphin-launcher`), GPUI (`gpui-ce`), `tokio`, `serde`/`serde_json`, `cargo test`, `cargo clippy`.
**Referensi Desain:** `docs/brains/design/2026-12-06-gamepad-update-notifications-design.md` (Revisi v2, pasca Code Review Opsi 1).

---

## Batasan Global
- **Lingkungan Linker Lokal:** Setiap perintah `cargo` di mesin host ini WAJIB diawali `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld"` (karena `.cargo/config.toml` memakai `-fuse-ld=mold` sedangkan host memakai `lld`).
- **Scope UI Ketat:** DILARANG mengubah tampilan atau komponen **UI Classic Mode** (`ui/src/dynamic_island/`, `ui/src/home_stage/`, dll.). Perubahan di `ui/src/root_shell/mod.rs` HANYA menghapus blok startup check App Update lama (baris 469–506) yang dimigrasikan ke backend.
- **Larangan Auto-Check Saat Game Berjalan:** Seluruh network fetch auto-check update (baik pada startup post-render maupun loop periodik 15 menit, untuk Proton maupun Launcher) WAJIB diblokir ketat ketika `*inner.running_state.lock() != RunningState::Idle` (`Preparing` atau `Running`).
- **Instant Startup 0 ms Overhead:** DILARANG menambahkan network I/O sinkron di dalam `bootstrap_impl` sebelum mengembalikan `BootstrapSnapshot`; seluruh background sync berjalan pasca `POST_RENDER_SYNC_DELAY` (`120 ms`).
- **Cache TTL 15 Menit & Anti-Lost-Update:**
  - `UPDATE_CHECK_CACHE_TTL_SECS = 15 * 60` (`900` detik) untuk Proton & Launcher.
  - Seluruh pembacaan/penulisan `StartupSyncCache` di `crates/backend-linux` WAJIB memakai `inner.read_sync_cache(...)` dan `inner.update_sync_cache(...)` (sinkron pasca-`.await`; dilarang menahan struct `StartupSyncCache` lintas `.await`).
  - Semua field baru pada `StartupSyncState` WAJIB memakai `#[serde(default)]` agar 100% backward-compatible dengan `startup-cache-state.json` lama.
- **Guard Operasi Aktif & Manual Bypass Cache:**
  - Cabang cache hit di `run_background_app_update_sync` WAJIB return segera bila `operation != AppUpdateOperationState::Idle || app_update_op_in_progress`; `run_startup_proton_sync` WAJIB return segera bila `proton_op_in_progress`.
  - Tombol manual Check Update (`run_check_proton_update` & `check_app_update_impl`) WAJIB bypass cache 100% (selalu fetch live), memakai `AtomicFlagGuard`, dan memperbarui cache via `update_sync_cache` pasca fetch sukses.
- **Tanpa Info/Error Toast Otomatis (Opsi B):** Background auto-check Proton & Launcher (startup maupun periodic) DILARANG meng-emit `BackendEvent::info_toast` maupun `BackendEvent::error_toast` saat menemukan update atau gagal jaringan (tetap pertahankan `mark_proton_notified` + log `eprintln!` di `run_startup_proton_sync` demi kompatibilitas tes existing `proton_updater_e2e.rs:437`).
- **Kebijakan Git:** Worker di shared `.worktree` DILARANG menjalankan `git commit` atau `git push`.

---

## Fokus Verifikasi
1. **Cache TTL 15 Menit & Invalidation (`fast_startup.rs`):** Fresh (`< 900s`) → skip network; expired (`>= 900s`) → fetch live; pergantian channel (`beta` ↔ `stable`) atau upgrade `current_version`/`current_commit` → cache miss; file JSON lama tanpa field app update tetap deserialize mulus.
2. **Larangan Keras Saat Game Running & `auto_check_updates == false`:** Ketika `running_state == RunningState::Running` (atau `Preparing`), background sync Proton & Launcher melakukan **0 network fetch**; ketika `auto_check_updates == false`, Launcher background sync melakukan **0 network fetch** (namun tetap memuat cache valid `< 15m`).
3. **Manual Check Bypass Cache & Guard Operasi Aktif:** Manual `check_app_update` & `check_proton_update` tetap melakukan live fetch meski cache masih `< 15m`, lalu memperbarui timestamp cache; cabang cache hit background sync tidak menimpa operasi aktif (`Downloading`/`Verifying`/`Applying`/`ReadyToRestart`); 0 info toast dari background auto-check.
4. **Bebas Race `startup-cache-state.json` & Periodic Proton Safety:** Seluruh akses cache melewati `sync_cache_lock` pasca-`.await` (termasuk `(a2)` media sync di `library_ops.rs`), dan `run_periodic_proton_update_check` hanya berjalan saat `ProtonHealth::Healthy` (0 spam toast saat `Corrupted`/`NotInstalled`).
5. **UI Gamepad Mode Top Bar & Settings Left Rail:** Ikon Settings (`icons/settings.svg`) muncul tepat di kanan Downloads dengan badge gabungan `0` (tersembunyi) / `1` / `2` (termasuk `ReadyToRestart`), klik membuka/menutup `SettingsDrawer` (dengan `is_morphing()`, `on_drawer_opened`, `focus_handle`, `play_sfx`), dan left rail Settings menampilkan badge `1` hanya pada `Dolphin Proton` dan `Launcher Updates` (0 perubahan pada Classic Mode).

---

## Peta Gelombang (Wave)

- **Wave 1 (Paralel lintas crate — nol overlap & beda compilation unit):**
  - Task 1 (`crates/storage/src/fast_startup.rs`)
  - Task 2 (`ui/src/root_shell/mod.rs`, `ui/src/gamepad_mode/top_bar.rs`, `ui/src/gamepad_mode/mod.rs`, `ui/src/gamepad_mode/settings_panel.rs`)
- **Wave 2 (Setelah Wave 1 selesai):**
  - Task 3 (`crates/backend-linux/src/state.rs`, `crates/backend-linux/src/lib.rs`)
- **Wave 3 (Setelah Wave 2 selesai):**
  - Task 4 (`crates/backend-linux/src/ops/proton_ops.rs`, `crates/backend-linux/src/ops/app_update_ops.rs`, `crates/backend-linux/src/ops/library_ops.rs`)
- **Wave 4 (Setelah Wave 3 selesai):**
  - Task 5 (`crates/backend-linux/tests/app_updater_e2e.rs`, `crates/backend-linux/tests/proton_updater_e2e.rs` + Verifikasi Penuh Workspace)

---

### Task 1: Cache TTL 15 Menit Proton & App Update di `crates/storage/src/fast_startup.rs` (Wave 1 — Paralel dengan Task 2)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/storage/src/fast_startup.rs`

**Kontrak Interface:**
- Mengonsumsi: `crate::fs_ops::atomic_write_bytes` (eksisting).
- Menghasilkan:
  - `pub const UPDATE_CHECK_CACHE_TTL_SECS: u64 = 15 * 60;` (dan perbarui doc comment `METADATA_SYNC_TTL_SECS` agar tidak lagi mengklaim dipakai untuk Proton 6 jam).
  - `pub struct CachedAppUpdateEntry { pub channel: String, pub current_version: String, pub current_commit: String, pub latest_version: Option<String>, pub latest_commit: Option<String>, pub release_notes: Option<String>, pub published_at: Option<String>, pub update_available: bool, pub is_channel_switch: bool }`.
  - Field baru `#[serde(default)]` pada `StartupSyncState`: `last_app_update_check_unix`, `cached_app_update_channel`, `cached_app_current_version`, `cached_app_current_commit`, `cached_app_latest_version`, `cached_app_latest_commit`, `cached_app_release_notes`, `cached_app_published_at`, `cached_app_update_available`, `cached_app_is_channel_switch`.
  - `StartupSyncCache::should_sync_proton(&self, now_s: u64) -> bool` memakai `UPDATE_CHECK_CACHE_TTL_SECS` (`900`s).
  - `StartupSyncCache::should_sync_app_update(&self, channel: &str, current_version: &str, current_commit: &str, now_s: u64) -> bool`.
  - `StartupSyncCache::mark_app_update_synced(&mut self, now_s: u64, entry: CachedAppUpdateEntry)`.
  - `StartupSyncCache::cached_app_update(&self, channel: &str, current_version: &str, current_commit: &str) -> Option<CachedAppUpdateEntry>`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambahkan unit tests di `mod tests` pada `crates/storage/src/fast_startup.rs`:
  - `proton_and_app_update_cache_use_15_minute_ttl_and_invalidate_on_channel_or_build_change` (cek `UPDATE_CHECK_CACHE_TTL_SECS == 900`; `should_sync_proton` `false` pada `now + 899`, `true` pada `now + 900`; `should_sync_app_update` `false` saat fresh + channel/version/commit cocok, `true` pada `now + 900`, `true` saat channel ganti `"beta"` → `"stable"`, `true` saat `current_version` atau `current_commit` berubah; `cached_app_update` mengembalikan `Some` saat cocok dan `None` saat mismatch).
  - `legacy_startup_cache_json_without_app_update_fields_loads_cleanly` (tulis JSON lama hanya berisi `last_proton_check_unix` → `StartupSyncCache::load` berhasil dengan `should_sync_app_update == true`).
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan:
  `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-storage fast_startup`
  → Expected: FAIL karena konstanta/struct/method baru belum ada.
- [ ] **Langkah 3 (GREEN):** Implementasikan `UPDATE_CHECK_CACHE_TTL_SECS`, `CachedAppUpdateEntry`, field `#[serde(default)]` pada `StartupSyncState`, perbarui `should_sync_proton`, dan implementasikan `should_sync_app_update`, `mark_app_update_synced`, `cached_app_update` di `crates/storage/src/fast_startup.rs`. (Perbarui juga tes lama di `fast_startup.rs` bila ada assertion eksplisit 6 jam pada `should_sync_proton`.)
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan:
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-storage` → Expected: PASS (0 gagal).
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy -p dolphin-storage --all-targets -- -D warnings` → Expected: PASS (0 warning).

**Kriteria Selesai:**
- Seluruh unit & integration tests `dolphin-storage` lulus 100%, backward compatibility JSON lama teruji, dan clippy bersih.

---

### Task 2: UI Gamepad Mode Settings Icon, Rail Badges, & Hapus Startup Check Lama di `root_shell` (Wave 1 — Paralel dengan Task 1)

**Files (Kepemilikan Eksklusif):**
- Modify: `ui/src/root_shell/mod.rs`
- Modify: `ui/src/gamepad_mode/top_bar.rs`
- Modify: `ui/src/gamepad_mode/mod.rs`
- Modify: `ui/src/gamepad_mode/settings_panel.rs`

**Kontrak Interface:**
- Mengonsumsi:
  - `dolphin_domain::{AppUpdateOperationState, AppUpdateStatus, NativeProtonStatus}` (eksisting)
  - `dolphin_gamepad_ui_ctrl::{GamepadSurface, GamepadUiEffect}` & `toggle_settings_drawer` (eksisting)
  - `assets/icons/settings.svg` (eksisting)
- Menghasilkan:
  - Di `ui/src/gamepad_mode/top_bar.rs`:
    - `pub fn proton_update_badge_count(proton: &NativeProtonStatus) -> usize`
    - `pub fn app_update_badge_count(app_update: &AppUpdateStatus) -> usize`
    - `pub fn total_settings_update_badge_count(proton: &NativeProtonStatus, app_update: &AppUpdateStatus) -> usize`
    - `render_top_bar(...)` diperbarui menerima `settings_update_count: usize` dan `on_toggle_settings: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static`, merender `render_top_icon_chip("gamepad-top-settings-chip", "icons/settings.svg", settings_update_count, None, on_toggle_settings, t)` tepat di kanan `gamepad-top-downloads-chip`.
  - Di `ui/src/gamepad_mode/mod.rs`:
    - Menghitung `settings_update_count = total_settings_update_badge_count(&sess.native_proton, &sess.app_update)` dan memasang callback `on_toggle_settings` (dengan guard `if this.is_morphing() { return; }`, `toggle_settings_drawer(open)`, `settings_panel.on_drawer_opened(cx)` + `open_drawer_anim()` saat buka, `close_drawer_anim(ClosingDrawer::Settings, cx)` + `focus_handle.focus(window, cx)` saat tutup, `play_sfx(res.sfx)`, `cx.notify()`).
  - Di `ui/src/gamepad_mode/settings_panel.rs`:
    - Helper `pub(crate) fn settings_category_badge_count(cat: SettingsCategory, proton: &NativeProtonStatus, app_update: &AppUpdateStatus) -> usize` (`Proton` → `proton_update_badge_count`, `Updates` → `app_update_badge_count`, lainnya `0`).
    - Pada loop left rail `for cat in SettingsCategory::ALL`: label dibungkus `.flex_1().min_w_0()` dan bila `badge_count > 0`, render pill counter bulat di ujung kanan item rail (`min_w(t.scale.badge_size())`, `h(t.scale.badge_size())`, `rounded(t.radius.full)`, `bg(t.colors.accent_primary)`, `text_color(t.colors.text_on_accent)`, teks `badge_count.to_string()`).
  - Di `ui/src/root_shell/mod.rs`:
    - Hapus blok startup check App Update lama (baris 469–506) yang langsung memanggil `backend.check_app_update().await` dan memicu info toast.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambahkan unit tests:
  - Di `ui/src/gamepad_mode/top_bar.rs`: `update_badge_counters_cover_proton_app_and_ready_to_restart_combinations` (uji semua kombinasi: 0/0 → 0, proton only → 1, app only → 1, `ReadyToRestart` tanpa `update_available` → 1, keduanya → 2).
  - Di `ui/src/gamepad_mode/settings_panel.rs`: `settings_category_badge_count_marks_only_proton_and_updates_categories` (uji ke-6 kategori `SettingsCategory::ALL`).
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan:
  `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui --lib update_badge_counters`
  → Expected: FAIL karena fungsi helper badge belum ada.
- [ ] **Langkah 3 (GREEN):** Implementasikan helper & perubahan UI pada `top_bar.rs`, `mod.rs`, `settings_panel.rs`, dan hapus blok lama di `ui/src/root_shell/mod.rs`. Pastikan **0 perubahan** pada `ui/src/dynamic_island/` dan `ui/src/home_stage/`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan:
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-ui --lib gamepad_mode` → Expected: PASS (0 gagal).
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy -p dolphin-ui --all-targets -- -D warnings` → Expected: PASS (0 warning).

**Kriteria Selesai:**
- Seluruh unit test `gamepad_mode` lulus, `cargo clippy -p dolphin-ui --all-targets -- -D warnings` bersih, dan blok startup check lama di `root_shell/mod.rs` terhapus bersih.

---

### Task 3: Sinkronisasi Mutex `StartupSyncCache` pada `LinuxBackendInner` (Wave 2)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/backend-linux/src/state.rs`
- Modify: `crates/backend-linux/src/lib.rs`

**Kontrak Interface:**
- Mengonsumsi: `crate::fast_startup::StartupSyncCache` (Task 1).
- Menghasilkan:
  - Field `pub(crate) sync_cache_lock: std::sync::Mutex<()>` pada `LinuxBackendInner` (`state.rs`), diinisialisasi di `lib.rs` (`with_config_registry_and_endfield_sources`).
  - Helper pada `impl LinuxBackendInner` (`state.rs`):
    - `pub(crate) fn read_sync_cache<T>(&self, f: impl FnOnce(&fast_startup::StartupSyncCache) -> T) -> T`
    - `pub(crate) fn update_sync_cache<T>(&self, f: impl FnOnce(&mut fast_startup::StartupSyncCache) -> T) -> T` (lock → load → mutate → save → unlock secara sinkron).

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Tambahkan unit test di `crates/backend-linux/src/lib.rs` (`sync_cache_helpers_serialize_read_and_atomic_update`) yang memverifikasi `backend.inner.update_sync_cache` menyimpan perubahan ke disk dan `backend.inner.read_sync_cache` membacanya kembali secara konsisten.
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan:
  `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --lib sync_cache_helpers`
  → Expected: FAIL karena field & method belum ada.
- [ ] **Langkah 3 (GREEN):** Tambahkan `sync_cache_lock`, `read_sync_cache`, dan `update_sync_cache` di `crates/backend-linux/src/state.rs` dan inisialisasi di `crates/backend-linux/src/lib.rs`.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan:
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --lib sync_cache_helpers` → Expected: PASS.
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy -p dolphin-backend-linux --all-targets -- -D warnings` → Expected: PASS (0 warning).

**Kriteria Selesai:**
- `read_sync_cache` & `update_sync_cache` terpasang, teruji, dan clippy bersih.

---

### Task 4: Background Auto-Check 15m (Idle Only), Manual Bypass Cache, & Wiring `library_ops.rs` (Wave 3)

**Files (Kepemilikan Eksklusif):**
- Modify: `crates/backend-linux/src/ops/proton_ops.rs`
- Modify: `crates/backend-linux/src/ops/app_update_ops.rs`
- Modify: `crates/backend-linux/src/ops/library_ops.rs`

**Kontrak Interface:**
- Mengonsumsi:
  - `fast_startup::{CachedAppUpdateEntry, StartupSyncCache, UPDATE_CHECK_CACHE_TTL_SECS}` (Task 1)
  - `LinuxBackendInner::{read_sync_cache, update_sync_cache}` (Task 3)
- Menghasilkan:
  - **`proton_ops.rs`:**
    - `is_backend_idle(inner: &LinuxBackendInner) -> bool`.
    - `run_startup_proton_sync`: guard `proton_op_in_progress`, guard `is_backend_idle(&inner)` pada `NotInstalled` & cabang network fetch `Healthy`, seluruh akses `StartupSyncCache` memakai `read_sync_cache` & `update_sync_cache` pasca-`.await`, pertahankan `mark_proton_notified` + log `eprintln!` (**0 info toast**).
    - `pub(crate) async fn run_periodic_proton_update_check(inner: Arc<LinuxBackendInner>)`: guard `setup_completed`, `!is_auto_download_disabled()`, `is_backend_idle`, `local.health == ProtonHealth::Healthy`, hormati TTL 15 menit via `read_sync_cache`, acquire `AtomicFlagGuard`, fetch live, simpan via `update_sync_cache` pasca-`.await`, emit `NativeProtonUpdated` (**0 info/error toast**).
    - `run_check_proton_update` (manual): tambah `AtomicFlagGuard::try_acquire(&inner.proton_op_in_progress)`, tetap bypass cache 100%, simpan via `update_sync_cache` pasca-`.await`.
    - `#[doc(hidden)] pub fn test_run_periodic_proton_update_check(&self) -> BackendFuture<()>` pada `impl LinuxBackend`.
  - **`app_update_ops.rs`:**
    - `pub(crate) async fn run_background_app_update_sync(inner: Arc<LinuxBackendInner>)`:
      - Guard awal sebelum cabang cache hit: return segera bila `current_status.operation != AppUpdateOperationState::Idle || inner.app_update_op_in_progress.load(Ordering::Acquire)`.
      - Cek cache via `read_sync_cache` (cocokkan `channel`, `build.version`, `build.commit`, TTL 15 menit); bila valid → emit `AppUpdateUpdated` (**0 network fetch**, 0 toast).
      - Bila stale/miss: return segera bila `!auto_check_updates || running_state != RunningState::Idle`; acquire `AtomicFlagGuard`; re-check `Idle`; fetch manifest live; bila `Ok` → evaluasi, simpan `cached_app_manifest`, simpan via `update_sync_cache` pasca-`.await`, emit `AppUpdateUpdated` (**0 info toast**); bila `Err` → silent log `eprintln!` (0 error toast, tidak ubah `operation` ke `Failed`).
    - `check_app_update_impl` (manual): tetap bypass cache 100%, dan pada `Ok(manifest)` simpan hasil ke `StartupSyncCache` via `update_sync_cache` pasca-`.await`.
    - `#[doc(hidden)] pub fn test_run_background_app_update_sync(&self) -> BackendFuture<()>` pada `impl LinuxBackend`.
  - **`library_ops.rs`:**
    - Di `(a2)` media sync: gunakan `inner_bg.read_sync_cache` / `inner_bg.update_sync_cache` (hapus `load`/`save` langsung yang tidak terproteksi lock).
    - Di `bootstrap_impl` pasca `POST_RENDER_SYNC_DELAY`: spawn `crate::ops::app_update_ops::run_background_app_update_sync(Arc::clone(&inner_app_bg))`.
    - Di loop periodik 15 menit (`if !is_idle { continue; }`): spawn juga `crate::ops::proton_ops::run_periodic_proton_update_check(Arc::clone(&inner_periodic))` dan `crate::ops::app_update_ops::run_background_app_update_sync(Arc::clone(&inner_periodic))`.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (RED):** Periksa apakah tes existing `proton_updater_e2e` & `app_updater_e2e` sudah jalan, lalu tambahkan stub fungsi baru (`run_periodic_proton_update_check`, `run_background_app_update_sync`, dan 2 helper `#[doc(hidden)]`) + unit test di `app_update_ops.rs` atau `proton_ops.rs` untuk `is_backend_idle` / guard `RunningState::Running`.
- [ ] **Langkah 2 (Verifikasi RED):** Jalankan:
  `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --lib`
  → Expected: FAIL pada stub/behavior baru yang belum diimplementasikan.
- [ ] **Langkah 3 (GREEN):** Implementasikan penuh perubahan pada `proton_ops.rs`, `app_update_ops.rs`, dan `library_ops.rs` sesuai Kontrak Interface & Batasan Global.
- [ ] **Langkah 4 (Verifikasi GREEN):** Jalankan:
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --lib` → Expected: PASS.
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --test proton_updater_e2e --test app_updater_e2e` → Expected: PASS (seluruh tes existing tetap lulus, termasuk `proton_updater_e2e.rs:437`).
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy -p dolphin-backend-linux --all-targets -- -D warnings` → Expected: PASS (0 warning).

**Kriteria Selesai:**
- Seluruh tes existing `proton_updater_e2e` & `app_updater_e2e` lulus tanpa regresi, seluruh akses `StartupSyncCache` di `backend-linux` memakai `sync_cache_lock`, dan clippy bersih.

---

### Task 5: Integration Tests E2E Background Cache 15m & Verifikasi Akhir Workspace (Wave 4)

**Files (Kepemilikan Eksklusif):**
- Test (Modify): `crates/backend-linux/tests/app_updater_e2e.rs`
- Test (Modify): `crates/backend-linux/tests/proton_updater_e2e.rs`

**Kontrak Interface:**
- Mengonsumsi:
  - `LinuxBackend::test_run_background_app_update_sync` & `LinuxBackend::test_run_periodic_proton_update_check` (Task 4)
  - `StartupSyncCache` & `UPDATE_CHECK_CACHE_TTL_SECS` (Task 1)
  - `LinuxBackend::check_app_update`, `LinuxBackend::check_proton_update`, `LauncherBackend::subscribe_events` (eksisting)
- Menghasilkan:
  - Suite E2E lengkap memverifikasi seluruh 5 poin Fokus Verifikasi dan bukti lulus bersih penuh seluruh workspace.

**Langkah Implementasi (TDD):**
- [ ] **Langkah 1 (Tulis Suite E2E):**
  - Di `crates/backend-linux/tests/app_updater_e2e.rs`, tambahkan tes:
    1. `background_app_update_uses_15m_cache_blocks_when_running_and_manual_bypasses_cache`:
       - Panggilan 1 `test_run_background_app_update_sync()` → 1 HTTP request, emit `AppUpdateUpdated`, **0 `BackendEvent::Toast`** (Opsi B), cache tersimpan di `startup-cache-state.json`.
       - Panggilan 2 dalam `< 15 menit` → **0 HTTP request tambahan** (cache hit), tetap emit `AppUpdateUpdated`.
       - Panggilan `check_app_update()` manual saat cache masih `< 15 menit` → **+1 HTTP request** (bypass cache 100%) & timestamp cache terbarui.
       - Saat cache expired (`>= 15 menit`) namun `running_state == RunningState::Running` → **0 HTTP request** (larangan keras saat game berjalan).
       - Saat cache expired (`>= 15 menit`) namun `auto_check_updates == false` → **0 HTTP request**.
    2. `background_app_update_does_not_overwrite_ready_to_restart_or_active_operation`:
       - Saat `operation == ReadyToRestart` atau `app_update_op_in_progress == true`, `test_run_background_app_update_sync()` tidak menimpa status dan tidak memanggil HTTP.
  - Di `crates/backend-linux/tests/proton_updater_e2e.rs`, tambahkan tes:
    1. `periodic_proton_check_respects_15m_ttl_blocks_when_running_and_skips_unhealthy`:
       - Saat `ProtonHealth::Healthy` + cache expired + `Idle` → fetch live + simpan cache (0 toast).
       - Panggilan ke-2 dalam `< 15 menit` → **0 HTTP request** (cache hit).
       - Saat cache expired + `RunningState::Running` → **0 HTTP request**.
       - Saat `ProtonHealth::NotInstalled` / `Corrupted` → **0 HTTP request & 0 toast** (tidak spam pada tick periodik).
- [ ] **Langkah 2 (Verifikasi Suite E2E):** Jalankan:
  `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test -p dolphin-backend-linux --test app_updater_e2e --test proton_updater_e2e`
  → Expected: PASS (0 gagal).
- [ ] **Langkah 3 (Verifikasi Penuh Workspace):** Jalankan:
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy --workspace --all-targets -- -D warnings` → Expected: PASS (0 warning).
  - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test --workspace` → Expected: PASS (seluruh crate workspace 0 gagal).

**Kriteria Selesai:**
- Semua tes baru di `app_updater_e2e.rs` dan `proton_updater_e2e.rs` lulus 100%.
- Seluruh workspace `dolphin-launcher` bersih pada `cargo clippy --workspace --all-targets -- -D warnings` dan lulus 100% pada `cargo test --workspace`.
