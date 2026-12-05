# Desain Plan — Optimasi Notifikasi Update Proton & Launcher (UI Gamepad Mode + Cache 15 Menit)

- **Tanggal:** 2026-12-06
- **Topik:** `gamepad-update-notifications`
- **Repo Target:** `/home/budicuy/Dokumen/PROJEK/PROJEK/dolphin-launcher`
- **Revisi:** v2 (Menyelaraskan seluruh temuan Code Review: `sync_cache_lock` + `update_sync_cache` pasca-`.await`, guard operasi aktif pada cabang cache hit, `mark_proton_notified` + `AtomicFlagGuard` pada `run_check_proton_update`, serta 3 catatan minor)

---

## 1. Ringkasan Kebutuhan & Keputusan Brainstorming

### Tujuan & Alasan (*Intent & Why*)
Mengoptimalkan visibilitas dan ketepatan waktu notifikasi pembaruan **Dolphin Proton** dan **Dolphin Launcher** pada **UI Gamepad Mode** melalui badge counter di Top Bar dan halaman Settings tanpa menambah beban waktu pada **Instant Startup** maupun memboroskan request jaringan ke GitHub.

### Tujuan (*Goals*), Non-Tujuan (*Non-Goals*), & Anti-Tujuan (*Anti-Goals*)
- **Goals:**
  - Menambahkan tombol ikon **Settings** (`assets/icons/settings.svg`) di sebelah kanan ikon **Downloads** pada Top Bar Gamepad Mode (`ui/src/gamepad_mode/top_bar.rs` & `mod.rs`) yang membuka `SettingsDrawer` saat diklik, dilengkapi **badge counter** gabungan jumlah update (`0` disembunyikan, `1` jika Proton *atau* Launcher ada update, `2` jika keduanya ada update — termasuk status Launcher `ReadyToRestart`).
  - Menambahkan **penanda counter notif (`1`)** pada left rail halaman Settings Gamepad Mode (`ui/src/gamepad_mode/settings_panel.rs`) di kategori **`Dolphin Proton`** (`SettingsCategory::Proton`) bila `native_proton.update_available`, dan di kategori **`Launcher Updates`** (`SettingsCategory::Updates`) bila `app_update.update_available` atau `app_update.operation == ReadyToRestart`.
  - Memigrasikan auto-check update Dolphin Launcher dari `ui/src/root_shell/mod.rs` ke background post-render sync di `bootstrap_impl` agar berjalan bersama Proton **setelah Instant Startup selesai** (`POST_RENDER_SYNC_DELAY = 120 ms`, 0 ms tambahan pada frame pertama UI).
  - Menerapkan **cache TTL 15 menit** (`900 detik`) di `StartupSyncCache` (`startup-cache-state.json`) untuk Proton dan Dolphin Launcher (per channel `beta`/`stable` & versi/commit terpasang): startup berikutnya memeriksa cache dulu — jika masih berlaku (`< 15 menit`), langsung pakai cache lokal tanpa request jaringan; jika kadaluarsa (`>= 15 menit`) atau kosong, lakukan fetch live lalu simpan cache.
  - Menjalankan auto-check periodik **15 menit** saat aplikasi berada dalam kondisi **`RunningState::Idle`** (menghormati cache TTL 15 menit & status idle), sehingga badge counter terbarui otomatis.
  - Memastikan tombol **Check Update manual** di halaman Settings (Proton maupun Dolphin Launcher) selalu melakukan **fetch langsung (bypass cache 100%)**, lalu memperbarui cache lokal pasca fetch sukses.
- **Non-Goals:**
  - Tidak mengubah tampilan atau komponen **UI Classic Mode** (`ui/src/dynamic_island/`, `ui/src/home_stage/`, dll.).
  - Tidak mengubah mekanisme instalasi aktual Dolphin Proton maupun self-updater Dolphin Launcher.
  - Tidak mengubah alur pengecekan update game.
- **Anti-Goals:**
  - **Sangat dilarang** menjalankan network fetch auto-check update (baik pada startup post-render maupun pada loop periodik 15 menit) ketika game dalam status **`Preparing` atau `Running`** (`running_state != RunningState::Idle`).
  - Tidak ada network I/O sinkron di `bootstrap_impl` sebelum mengembalikan `BootstrapSnapshot` (Instant Startup 0 ms overhead).
  - Tidak menampilkan info toast otomatis saat auto-check menemukan update (**Opsi B** — notifikasi murni melalui badge counter, bebas spam toast).
  - Tidak menampilkan error toast saat background auto-check gagal jaringan/offline.
  - Tidak melakukan network fetch auto-check Launcher saat `global.auto_check_updates == false`, atau network fetch auto-check Proton saat `DOLPHIN_PROTON_NO_AUTO_DOWNLOAD=1` / `setup_completed == false`.
  - Tidak merusak kompatibilitas `startup-cache-state.json` lama (`#[serde(default)]`).

### Pendekatan Terpilih & Trade-off
- **Terpilih:** Post-Render Instant Startup Sync (`120 ms`) + Cache TTL **15 Menit** (`StartupSyncCache`) + Periodic Idle Auto-Check **15 Menit** (`RunningState::Idle` only) + Manual Check Bypass Cache + Gamepad UI Settings Icon & Rail Badges (Tanpa Info Toast).
- **Trade-off:** Menambah beberapa field `#[serde(default)]` pada `StartupSyncState` di `crates/storage/src/fast_startup.rs` serta menghapus pemanggilan duplikat di `ui/src/root_shell/mod.rs` (yang juga memperbaiki performa startup di Classic Mode tanpa menyentuh layout UI Classic Mode).

### Keputusan User vs Usulan Agen
- **Keputusan User:**
  - Fokus khusus pada **UI Gamepad Mode** (tidak menyentuh UI Classic Mode).
  - Tambah ikon **Settings** di sebelah ikon Downloads di Top Bar Gamepad + badge counter gabungan update Proton & Launcher, serta penanda counter notif di halaman Settings Gamepad.
  - Auto-check berjalan pasca Instant Startup, di-cache **15 menit**, berjalan otomatis lagi hanya saat **Idle**, **dilarang keras saat game running**, startup berikutnya memakai cache jika masih berlaku (`< 15 menit`), dan tombol **Check Update manual** selalu fetch live (bypass cache).
  - **Opsi B:** Tanpa info toast otomatis saat auto-check menemukan update.
- **Usulan Agen:**
  - Posisi ikon Settings di Top Bar kanan: tepat di sebelah kanan ikon Downloads (`[Downloads] [Settings] [Notifications] [Jam 12h]`), membuka `GamepadSurface::SettingsDrawer`.
  - Bila `global.auto_check_updates == false`, hanya network fetch yang diblokir sementara cache lokal `< 15 menit` yang valid tetap dimuat (konsisten dengan `DOLPHIN_PROTON_NO_AUTO_DOWNLOAD=1` di Proton).
  - Tick periodic idle 15 menit menghormati TTL cache 15 menit dan khusus Proton hanya berjalan saat `ProtonHealth::Healthy`.
  - Pergantian channel (`beta` ↔ `stable`) atau upgrade versi/commit binary lokal otomatis dianggap cache miss untuk App Update.

---

## 2. Ringkasan Arsitektur & Alur Data

```mermaid
flowchart TD
    subgraph Startup["Instant Startup (bootstrap_impl)"]
        Boot["1. Kembalikan BootstrapSnapshot instan<br/>(100% lokal, 0 ms network)"]
        Delay["2. Tunggu POST_RENDER_SYNC_DELAY (120 ms)"]
        Boot --> Delay
    end

    subgraph Cache["crates/storage (fast_startup.rs)"]
        TTL["StartupSyncCache<br/>UPDATE_CHECK_CACHE_TTL_SECS = 900s (15m)<br/>startup-cache-state.json"]
    end

    subgraph Backend["crates/backend-linux"]
        ProtonSync["proton_ops.rs<br/>run_startup_proton_sync()<br/>run_periodic_proton_update_check()"]
        AppSync["app_update_ops.rs<br/>run_background_app_update_sync()"]
        Periodic["library_ops.rs<br/>Loop Periodik 15 Menit<br/>(HANYA jika RunningState::Idle)"]
        Manual["Manual Check Update (Settings)<br/>run_check_proton_update()<br/>check_app_update_impl()<br/>(Bypass Cache 100% + Update Cache)"]
    end

    subgraph Events["BackendEvent Stream -> SessionState"]
        EvProton["NativeProtonUpdated(status)"]
        EvApp["AppUpdateUpdated(status)"]
    end

    subgraph GamepadUI["UI Gamepad Mode (ui/src/gamepad_mode/)"]
        TopBar["top_bar.rs + mod.rs<br/>[Downloads] [Settings (badge 0/1/2)] [Bell] [Jam]"]
        SettingsRail["settings_panel.rs<br/>Left Rail: Dolphin Proton (1) · Launcher Updates (1)"]
    end

    Delay --> ProtonSync
    Delay --> AppSync
    Periodic -->|"Idle only"| ProtonSync
    Periodic -->|"Idle only"| AppSync

    ProtonSync <-->|"Check TTL 15m<br/>(No fetch if Running)"| TTL
    AppSync <-->|"Check TTL 15m + channel/ver<br/>(No fetch if Running or !auto_check)"| TTL
    Manual -->|"Always Live Fetch -> Save Cache"| TTL

    ProtonSync --> EvProton
    AppSync --> EvApp
    Manual --> EvProton
    Manual --> EvApp

    EvProton --> TopBar
    EvApp --> TopBar
    EvProton --> SettingsRail
    EvApp --> SettingsRail
```

### Aturan Guard Ketat `RunningState::Idle`
- Baik pada **startup post-render** (penting saat launcher dibuka ulang ketika sesi game masih aktif / `recovered_session` sehingga `running_state == RunningState::Running`) **maupun** pada **loop periodik 15 menit**:
  - Sebelum melakukan network fetch apa pun (Proton maupun Launcher), backend WAJIB memeriksa `*inner.running_state.lock() == RunningState::Idle`.
  - Jika `running_state != RunningState::Idle` (`Preparing` atau `Running`) → **batalkan network fetch segera**!

---

## 3. Peta File (Create / Modify / Test)

| Aksi | Jalur File | Tanggung Jawab Tunggal |
|---|---|---|
| **Modify** | `crates/storage/src/fast_startup.rs` | Tambah `UPDATE_CHECK_CACHE_TTL_SECS = 15 * 60` (900s), perbarui doc comment `METADATA_SYNC_TTL_SECS`, ubah `should_sync_proton` ke 15 menit, tambah `CachedAppUpdateEntry` + field `#[serde(default)]` cache App Update di `StartupSyncState` serta method `should_sync_app_update`, `mark_app_update_synced`, `cached_app_update` + unit tests. |
| **Modify** | `crates/backend-linux/src/state.rs` | Tambah `pub(crate) sync_cache_lock: std::sync::Mutex<()>` pada `LinuxBackendInner` beserta helper sinkron `pub(crate) fn update_sync_cache<T>(&self, f: impl FnOnce(&mut fast_startup::StartupSyncCache) -> T) -> T` (lock → load → mutate → save → unlock). |
| **Modify** | `crates/backend-linux/src/lib.rs` | Inisialisasi `sync_cache_lock: std::sync::Mutex::new(())` pada `LinuxBackendInner` di `with_config_registry_and_endfield_sources`. |
| **Modify** | `crates/backend-linux/src/ops/proton_ops.rs` | Tambah guard `RunningState::Idle` + `proton_op_in_progress` pada `run_startup_proton_sync`, pertahankan `mark_proton_notified` (hanya log `eprintln!`, 0 toast), gunakan `update_sync_cache` pasca-`.await`, tambah `AtomicFlagGuard::try_acquire(&inner.proton_op_in_progress)` pada `run_check_proton_update`, dan tambah `run_periodic_proton_update_check` (khusus `Healthy` + `Idle` + hormati TTL 15m). |
| **Modify** | `crates/backend-linux/src/ops/app_update_ops.rs` | Tambah `run_background_app_update_sync` (guard awal `operation != Idle || app_update_op_in_progress` sebelum cabang cache hit, cache-aware TTL 15m via `update_sync_cache` pasca-`.await`, guard `RunningState::Idle` & `auto_check_updates`, tanpa toast), dan perbarui `check_app_update_impl` (manual bypass cache) agar menyimpan hasil fetch sukses ke `StartupSyncCache` via `update_sync_cache`. |
| **Modify** | `crates/backend-linux/src/ops/library_ops.rs` | Gunakan `inner_bg.update_sync_cache(...)` pada `(a2)` media sync, wiring `run_background_app_update_sync` di `bootstrap_impl` pasca `POST_RENDER_SYNC_DELAY`, serta wiring `run_periodic_proton_update_check` + `run_background_app_update_sync` di loop periodik 15 menit (`RunningState::Idle` only). |
| **Modify** | `ui/src/root_shell/mod.rs` | Hapus blok startup check App Update lama (baris 469–506) yang langsung menembak jaringan di `RootShell::new` & mendorong info toast. |
| **Modify** | `ui/src/gamepad_mode/top_bar.rs` | Tambah helper hitung badge (`proton_update_badge_count`, `app_update_badge_count`, `total_settings_update_badge_count`), tambah tombol ikon `icons/settings.svg` tepat di kanan Downloads pada `render_top_bar` dengan badge counter gabungan + unit tests. |
| **Modify** | `ui/src/gamepad_mode/mod.rs` | Hitung `settings_update_count` dari `session.read(cx)` dan sambungkan callback `on_toggle_settings` ke `render_top_bar` (memanggil `toggle_settings_drawer`, `on_drawer_opened`, `open_drawer_anim` / `close_drawer_anim` + restore `focus_handle`). |
| **Modify** | `ui/src/gamepad_mode/settings_panel.rs` | Tampilkan badge counter bulat (`1`) di ujung kanan item left rail untuk `SettingsCategory::Proton` dan `SettingsCategory::Updates` berdasarkan helper badge + unit tests. |
| **Modify (Test)** | `crates/backend-linux/tests/app_updater_e2e.rs` | Tambah integration tests untuk `run_background_app_update_sync` (cache hit `< 15m` 0 HTTP, cache expired `>= 15m` fetch live, channel switch miss, blokir fetch saat `RunningState::Running` & `auto_check_updates == false`, manual `check_app_update` bypass cache + refresh cache, 0 info toast). |
| **Modify (Test)** | `crates/backend-linux/tests/proton_updater_e2e.rs` | Tambah integration tests untuk TTL 15 menit Proton, blokir fetch saat `RunningState::Running`, dan `run_periodic_proton_update_check` skip saat `Corrupted`/`NotInstalled` atau cache segar. |

*(Catatan: Tidak ada perubahan pada `ui/src/dynamic_island/`, `ui/src/home_stage/`, `crates/domain/`, `crates/backend-api/`, maupun `crates/gamepad-ui-ctrl/`.)*

---

## 4. Kontrak Interface & Skema Data

### 4.1 `crates/storage/src/fast_startup.rs`
```rust
/// Time-to-live for background Dolphin Proton & Dolphin Launcher update checks (15 minutes).
pub const UPDATE_CHECK_CACHE_TTL_SECS: u64 = 15 * 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CachedAppUpdateEntry {
    pub channel: String,
    pub current_version: String,
    pub current_commit: String,
    pub latest_version: Option<String>,
    pub latest_commit: Option<String>,
    pub release_notes: Option<String>,
    pub published_at: Option<String>,
    pub update_available: bool,
    pub is_channel_switch: bool,
}
```
Penambahan pada `StartupSyncState` (semua memakai `#[serde(default)]` agar 100% backward-compatible):
```rust
#[serde(default)]
pub last_app_update_check_unix: u64,
#[serde(default)]
pub cached_app_update_channel: Option<String>,
#[serde(default)]
pub cached_app_current_version: Option<String>,
#[serde(default)]
pub cached_app_current_commit: Option<String>,
#[serde(default)]
pub cached_app_latest_version: Option<String>,
#[serde(default)]
pub cached_app_latest_commit: Option<String>,
#[serde(default)]
pub cached_app_release_notes: Option<String>,
#[serde(default)]
pub cached_app_published_at: Option<String>,
#[serde(default)]
pub cached_app_update_available: bool,
#[serde(default)]
pub cached_app_is_channel_switch: bool,
```
Kontrak method `StartupSyncCache`:
- `should_sync_proton(&self, now_s: u64) -> bool`: `true` bila `last_proton_check_unix == 0` atau `now_s.saturating_sub(last_proton_check_unix) >= UPDATE_CHECK_CACHE_TTL_SECS`.
- `should_sync_app_update(&self, channel: &str, current_version: &str, current_commit: &str, now_s: u64) -> bool`:
  - `true` bila `last_app_update_check_unix == 0`, ATAU `now_s.saturating_sub(last_app_update_check_unix) >= UPDATE_CHECK_CACHE_TTL_SECS`, ATAU `cached_app_update_channel` != `channel` (case-insensitive), ATAU `cached_app_current_version` != `current_version`, ATAU `cached_app_current_commit` != `current_commit`.
- `mark_app_update_synced(&mut self, now_s: u64, entry: CachedAppUpdateEntry)`
- `cached_app_update(&self, channel: &str, current_version: &str, current_commit: &str) -> Option<CachedAppUpdateEntry>`: mengembalikan `Some(...)` HANYA jika `last_app_update_check_unix > 0` dan `channel`, `current_version`, `current_commit` ketiganya cocok.

### 4.2 Sinkronisasi `StartupSyncCache` (`crates/backend-linux/src/state.rs` & `lib.rs`)
- Tambah field `pub(crate) sync_cache_lock: std::sync::Mutex<()>` pada `LinuxBackendInner`.
- Tambah helper pada `impl LinuxBackendInner`:
  ```rust
  /// Reads `startup-cache-state.json` under `sync_cache_lock` without writing.
  pub(crate) fn read_sync_cache<T>(&self, f: impl FnOnce(&fast_startup::StartupSyncCache) -> T) -> T {
      let _guard = self.sync_cache_lock.lock().unwrap_or_else(|p| p.into_inner());
      let cache = fast_startup::StartupSyncCache::load(&self.config.dirs.cache_dir);
      f(&cache)
  }

  /// Atomically performs lock -> load -> mutate -> save -> unlock on `startup-cache-state.json`.
  /// MUST only be called synchronously AFTER any `.await` completes (never hold cache across `.await`).
  pub(crate) fn update_sync_cache<T>(
      &self,
      f: impl FnOnce(&mut fast_startup::StartupSyncCache) -> T,
  ) -> T {
      let _guard = self.sync_cache_lock.lock().unwrap_or_else(|p| p.into_inner());
      let mut cache = fast_startup::StartupSyncCache::load(&self.config.dirs.cache_dir);
      let out = f(&mut cache);
      let _ = cache.save();
      out
  }
  ```
- Seluruh pembacaan/penulisan `StartupSyncCache` di `proton_ops.rs`, `app_update_ops.rs`, dan `library_ops.rs` (`(a2)` media sync) WAJIB melalui `read_sync_cache` / `update_sync_cache` sehingga tidak pernah terjadi *lost update* antar task paralel.

### 4.3 `crates/backend-linux/src/ops/proton_ops.rs`
- Helper internal `fn is_backend_idle(inner: &LinuxBackendInner) -> bool`:
  `*inner.running_state.lock().unwrap_or_else(|p| p.into_inner()) == RunningState::Idle`.
- **`run_startup_proton_sync(inner: Arc<LinuxBackendInner>)`:**
  - Tetap cek `setup_completed`.
  - Jika `inner.proton_op_in_progress.load(Ordering::Acquire)` bernilai `true` → return segera (jangan menimpa operasi Proton aktif).
  - Pada cabang `ProtonHealth::NotInstalled`: tambah guard `is_backend_idle(&inner)` agar tidak auto-download saat game sedang berjalan.
  - Pada cabang `ProtonHealth::Healthy`:
    - Baca cache via `inner.read_sync_cache(|c| (c.should_sync_proton(now_s), c.cached_proton_latest().0.map(str::to_string), c.cached_proton_latest().1.map(str::to_string)))`.
    - Jika `should_sync`:
      - Jika `no_auto || !is_backend_idle(&inner)` → **return tanpa network fetch**.
      - Acquire `AtomicFlagGuard::try_acquire(&inner.proton_op_in_progress)` (jika sudah sibuk, skip).
      - Fetch manifest → pasca `.await`, panggil `inner.update_sync_cache(|c| { c.mark_proton_synced(...); if update_avail && c.should_notify_proton_update(&manifest.version) { c.mark_proton_notified(&manifest.version); ... } })` (tetap pertahankan `mark_proton_notified` + log `eprintln!` untuk kompatibilitas tes `proton_updater_e2e.rs:437`, **0 info toast**) → `emit_proton_status(&inner, updated)`.
    - Else (cache `< 15 menit` valid):
      - Hitung `compute_update_available(&local, latest)`, dan bila `!inner.proton_op_in_progress.load(Ordering::Acquire)` → `emit_proton_status(&inner, updated)` (**0 network fetch**).
- **`pub(crate) async fn run_periodic_proton_update_check(inner: Arc<LinuxBackendInner>)`:**
  - Return segera jika `!setup_completed || is_auto_download_disabled() || !is_backend_idle(&inner)`.
  - Probe lokal → return segera jika `local.health != ProtonHealth::Healthy`.
  - Cek `inner.read_sync_cache(|c| c.should_sync_proton(now_s))` → jika masih valid `< 15 menit`, return (0 jaringan).
  - Acquire `AtomicFlagGuard::try_acquire(&inner.proton_op_in_progress)` → fetch manifest → pasca `.await` panggil `inner.update_sync_cache(|c| c.mark_proton_synced(...))` → `emit_proton_status` (**0 info/error toast**).
- **`run_check_proton_update` (Manual):**
  - Pasang `let Some(_op_guard) = AtomicFlagGuard::try_acquire(&inner.proton_op_in_progress) else { return Err(BackendError::Validation("Another Dolphin Proton operation is already in progress.".to_string())); };` (konsisten dengan `check_app_update_impl`).
  - Tidak memeriksa TTL cache (bypass cache 100%). Pasca fetch sukses, simpan via `inner.update_sync_cache(|c| c.mark_proton_synced(...))`.

### 4.4 `crates/backend-linux/src/ops/app_update_ops.rs`
- **`pub(crate) async fn run_background_app_update_sync(inner: Arc<LinuxBackendInner>)`:**
  1. **Guard operasi aktif (sebelum cabang cache hit):** Baca `current_status` dari `inner.app_update_status`. Jika `current_status.operation != AppUpdateOperationState::Idle` **atau** `inner.app_update_op_in_progress.load(Ordering::Acquire)` bernilai `true` → **return segera** (melindungi `Checking`/`Downloading`/`Verifying`/`Applying`/`ReadyToRestart` agar tidak pernah tertimpa cabang cache hit).
  2. Baca `channel = current_update_channel(&inner)`, `auto_check = current_auto_check_updates(&inner)`, `build = BuildInfo::current()`.
  3. Baca cache via `inner.read_sync_cache(|c| (!c.should_sync_app_update(channel.as_str(), build.version, build.commit, now_s), c.cached_app_update(channel.as_str(), build.version, build.commit)))`.
  4. Jika cache masih valid (`< 15 menit` & channel/current_version/current_commit cocok):
     - Jika `Some(cached)` dan operasi masih `Idle` (`!inner.app_update_op_in_progress.load(Ordering::Acquire)`): perbarui field `channel`, `latest_version`, `latest_commit`, `update_available`, `is_channel_switch`, `release_notes`, `published_at` pada `current_status`, lalu `emit_app_update_status(&inner, current_status)`.
     - Return (**0 network fetch**, 0 toast).
  5. Cache miss/stale:
     - Jika `!auto_check` ATAU `*inner.running_state.lock() != RunningState::Idle` → return segera (**0 network fetch**).
     - Acquire `AtomicFlagGuard::try_acquire(&inner.app_update_op_in_progress)` → jika sedang sibuk, return.
     - Re-check `current_status.operation == AppUpdateOperationState::Idle` & `RunningState::Idle`.
     - Panggil `fetch_manifest(&inner.http, channel).await`:
       - `Ok(manifest)`: evaluasi `evaluate_update(&build, channel, &manifest)`, simpan ke `inner.cached_app_manifest`, simpan pasca-`.await` via `inner.update_sync_cache(|c| c.mark_app_update_synced(now_s, ...))`, lalu `emit_app_update_status(&inner, updated_status)` (**0 info toast**).
       - `Err(err)`: log `eprintln!("[app_update_ops] background check skipped/failed: {err}")` tanpa mengubah `status.operation` ke `Failed` dan tanpa error toast.
- **`check_app_update_impl` (Manual):**
  - Tetap bypass cache 100% (selalu panggil `fetch_manifest`).
  - Saat `Ok(manifest)`, selain `emit_app_update_status`, juga panggil `inner.update_sync_cache(|c| c.mark_app_update_synced(now_s, ...))`.
- **Helper uji `#[doc(hidden)]` pada `LinuxBackend`:**
  - `pub fn test_run_background_app_update_sync(&self) -> BackendFuture<()>` dan `pub fn test_run_periodic_proton_update_check(&self) -> BackendFuture<()>` agar integration test dapat menguji alur background sync secara deterministik tanpa menunggu timer 15 menit.

### 4.5 `ui/src/gamepad_mode/top_bar.rs`, `mod.rs`, & `settings_panel.rs`
```rust
/// Returns `1` when Dolphin Proton has an available update, otherwise `0`.
pub fn proton_update_badge_count(proton: &dolphin_domain::NativeProtonStatus) -> usize {
    usize::from(proton.update_available)
}

/// Returns `1` when Dolphin Launcher has an available update or a staged update ready to restart.
pub fn app_update_badge_count(app_update: &dolphin_domain::AppUpdateStatus) -> usize {
    usize::from(
        app_update.update_available
            || app_update.operation == dolphin_domain::AppUpdateOperationState::ReadyToRestart,
    )
}

/// Combined update badge counter shown on the Gamepad Mode top bar Settings icon (`0..=2`).
pub fn total_settings_update_badge_count(
    proton: &dolphin_domain::NativeProtonStatus,
    app_update: &dolphin_domain::AppUpdateStatus,
) -> usize {
    proton_update_badge_count(proton) + app_update_badge_count(app_update)
}
```
- **`top_bar.rs`:** `render_top_bar` menambah parameter `settings_update_count: usize` dan `on_toggle_settings: impl Fn(&mut gpui::Window, &mut gpui::App) + 'static`, merender `render_top_icon_chip("gamepad-top-settings-chip", "icons/settings.svg", settings_update_count, None, on_toggle_settings, t)` tepat di sebelah kanan `gamepad-top-downloads-chip`.
- **`mod.rs`:** membaca `settings_update_count = total_settings_update_badge_count(&sess.native_proton, &sess.app_update)` dan memasang handler `on_toggle_settings` yang konsisten dengan `downloads_btn_entity` (`if this.is_morphing() { return; }`, `toggle_settings_drawer(open)`, `settings_panel.on_drawer_opened(cx)` + `open_drawer_anim()` saat buka, `close_drawer_anim(ClosingDrawer::Settings, cx)` + `focus_handle.focus(window, cx)` saat tutup, `this.play_sfx(res.sfx); cx.notify();`).
- **`settings_panel.rs`:** pada left rail `for cat in SettingsCategory::ALL`, hitung `badge_count` per kategori (`Proton` → `proton_update_badge_count`, `Updates` → `app_update_badge_count`, lainnya `0`), beri label `.flex_1().min_w_0()`, dan bila `badge_count > 0`, tampilkan badge counter bulat (`min_w(t.scale.badge_size())`, `h(t.scale.badge_size())`, `rounded(t.radius.full)`, `bg(t.colors.accent_primary)`, `text_color(t.colors.text_on_accent)`, teks `badge_count.to_string()`).

---

## 5. Penanganan Error, Edge Case, & Keamanan

1. **Game Sedang Berjalan (`RunningState::Preparing | RunningState::Running`):**
   - Seluruh network fetch pada `run_startup_proton_sync`, `run_periodic_proton_update_check`, dan `run_background_app_update_sync` diblokir ketat ketika `running_state != RunningState::Idle`.
2. **Cache Invalidation Pasca Upgrade / Ganti Channel:**
   - Jika user meng-update Dolphin Launcher atau berpindah channel (`beta` ↔ `stable`), `cached_app_current_version`, `cached_app_current_commit`, atau `cached_app_update_channel` tidak cocok → otomatis dianggap cache miss (tidak memunculkan badge palsu dari versi sebelumnya).
3. **Konkurensi `AtomicFlagGuard`:**
   - Background sync Proton & App Update keduanya memakai `AtomicFlagGuard::try_acquire(...)` sehingga tidak pernah berbenturan dengan aksi manual *Check Update* atau *Install Update*.
4. **Offline / Gagal Jaringan di Background:**
   - Background auto-check tidak pernah memunculkan error toast maupun menimpa `AppUpdateOperationState::Idle` menjadi `Failed`, agar pengalaman pengguna tetap tenang saat offline.
5. **Backward Compatibility `startup-cache-state.json`:**
   - Semua field baru pada `StartupSyncState` memakai `#[serde(default)]`; file lama dari `v0.2.0` terbaca mulus tanpa error.

---

## 6. Strategi Pengujian

1. **`crates/storage` (`fast_startup.rs` unit tests):**
   - Verifikasi `UPDATE_CHECK_CACHE_TTL_SECS == 900`, `should_sync_proton` (fresh `< 900s` → `false`, expired `>= 900s` → `true`), `should_sync_app_update` (fresh → `false`, expired → `true`, channel mismatch → `true`, current_version/commit mismatch → `true`), serta backward compatibility deserialize JSON lama tanpa field app update.
2. **`crates/backend-linux/tests/app_updater_e2e.rs` & `proton_updater_e2e.rs`:**
   - Startup/background sync App Update: cache miss → fetch live & simpan cache (0 info toast); panggilan ke-2 dalam `< 15m` → 0 HTTP request (cache hit); panggilan saat `RunningState::Running` → 0 HTTP request; panggilan saat `auto_check_updates == false` → 0 HTTP request; manual `check_app_update` saat cache masih `< 15m` → tetap fetch live (bypass cache) & perbarui cache.
   - Proton periodic & startup sync: TTL 15 menit dipatuhi, blokir network fetch saat `RunningState::Running`, dan `run_periodic_proton_update_check` tidak memicu auto-download/toast saat `Corrupted`/`NotInstalled`.
3. **`ui` (`top_bar.rs` & `settings_panel.rs` unit tests):**
   - Uji `proton_update_badge_count`, `app_update_badge_count` (termasuk `ReadyToRestart`), dan `total_settings_update_badge_count` untuk semua kombinasi `(0, 1, 2)`.
   - Uji helper badge per kategori `SettingsCategory` pada `settings_panel.rs` (hanya `Proton` dan `Updates` yang dapat bernilai `1`; kategori lain selalu `0`).
4. **Verifikasi Akhir Workspace:**
   - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo clippy --workspace --all-targets -- -D warnings`
   - `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld" cargo test --workspace`

---

## 7. Risiko & Batasan Teknis

| Risiko | Dampak | Mitigasi |
|---|---|---|
| `StartupSyncCache::load`/`save` dipanggil dari beberapa task paralel (Proton, App Update, dan `(a2)` media sync) | Potensi lost update bila keduanya `load` lalu `save` bersamaan pada file `startup-cache-state.json` | Seluruh akses `StartupSyncCache` diserialisasi melalui `LinuxBackendInner::sync_cache_lock` (`read_sync_cache` & `update_sync_cache` sinkron pasca-`.await`, tanpa menahan struct cache lintas `.await`). |
| `ui/src/root_shell/mod.rs` menghapus info toast startup lama | Classic Mode tidak lagi menerima info toast startup otomatis untuk App Update | Sesuai keputusan eksplisit user (**Opsi B**: tanpa info toast otomatis, fokus UI Gamepad Mode). |
| Linker lokal `.cargo/config.toml` memakai `-fuse-ld=mold` | Build lokal gagal tanpa override | Semua perintah `cargo` lokal wajib diawali `CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C link-arg=-fuse-ld=lld"`. |
