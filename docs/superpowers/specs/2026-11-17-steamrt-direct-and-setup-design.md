# Desain: Penghapusan `umu-run`, Manajemen Steam Runtime, Hapus Prefix, dan Kustomisasi Setup Screen

## Ringkasan Tujuan
Mengganti mekanisme eksekusi game berbasis `umu-run` menjadi eksekusi langsung **Steam Runtime (`_v2-entry-point`) + Proton (`proton waitforexitandrun`)** ala third-party launchers (Opsi A tanpa `reaper`), melengkapi panel Settings Dynamic Island dengan manajemen **Steam Runtime** (`Install` / `Repair` / `Uninstall`) dan **Hapus Prefix**, memvalidasi ketersediaan Steam Runtime sebelum game dijalankan, serta memperbarui `SetupScreen` agar mendukung kustomisasi direktori instalasi, direktori prefix, toggle **Shared Prefix** (default aktif), dan tooltip `(i)` di setiap fitur.

## Arsitektur & Komponen

### 1. Backend Domain & API (`backend/core`, `backend/api`)
- Tambah tipe domain di `dolphin_domain`:
  - `SteamRuntimeId` (`SteamRt3`, `SteamRt4`) & `SteamRuntimeInfo { id, name, installed, entry_point_ok, size_bytes, version }`.
  - `PrefixEntryInfo { name, path, size_bytes, is_shared, used_by_install_ids: Vec<String> }`.
  - Tambah `steam_runtimes: Vec<SteamRuntimeInfo>` dan `prefixes: Vec<PrefixEntryInfo>` ke `BootstrapSnapshot` + event `BackendEvent::SteamRuntimesUpdated(Vec<SteamRuntimeInfo>)` & `BackendEvent::PrefixesUpdated(Vec<PrefixEntryInfo>)`.
  - Tambah `default_install_dir`, `default_prefix_dir`, `use_shared_prefix` di `CompleteSetupRequest` (opsional / default ke path bawaan & `true`).
- Tambah method di `LauncherBackend` (`backend/api`):
  - `install_steam_runtime(&self, id: SteamRuntimeId)`
  - `repair_steam_runtime(&self, id: SteamRuntimeId)`
  - `uninstall_steam_runtime(&self, id: SteamRuntimeId)`
  - `delete_prefix(&self, prefix_name: &str)`

### 2. Backend Linux (`backend/linux`)
- **`paths.rs`:** Tambah `steamrt_dir(&self) -> PathBuf` (`data_dir/runtime/steamrt`) dan `steamrt_variant_dir(&self, id: SteamRuntimeId)`. Pertahankan fallback deteksi `umu_data_dir/{steamrt3,steamrt4}` bila belum ada di `steamrt_dir()` agar instalasi existing langsung terbaca tanpa unduh ulang.
- **`runtime.rs`:** Hapus logika unduh `umu-run` zipapp dan pengecekan `python3`. Ganti dengan `SteamRuntimeManager` yang mengunduh & mengekstrak tarball resmi Valve (`steamrt3` / `steamrt4`) dengan progres ke `QueueCoordinator`, serta mendukung `install`, `repair` (hapus bersih + unduh ulang), dan `uninstall`.
- **`launcher.rs` & `lib.rs`:**
  - `LaunchPlan` mengganti `umu_run` menjadi `steamrt_entry_point: PathBuf` (`_v2-entry-point`) dan `proton_binary: PathBuf` (`<proton_path>/proton`).
  - **Validasi Pra-Launch:** `trigger_game_action(GameAction::Launch)` memvalidasi keberadaan & permission eksekusi `_v2-entry-point` sebelum menjalankan game; jika hilang/rusak, kembalikan `BackendError::NotFound` / `Validation` yang jelas.
  - Perintah eksekusi:
    `"<_v2-entry-point>" --verb=waitforexitandrun -- "<proton>" waitforexitandrun "<executable>" <args>`
    dengan env kompatibilitas Proton lengkap (`WINEPREFIX`, `STEAM_COMPAT_DATA_PATH`, `STEAM_COMPAT_INSTALL_PATH`, `STEAM_COMPAT_TOOL_PATHS`, `STEAM_COMPAT_CLIENT_INSTALL_PATH`, `STEAM_COMPAT_SHADER_PATH`, `STEAM_COMPAT_MOUNTS`, `WINEARCH=win64`, `DOLPHIN_SESSION_ID`).
- **`delete_prefix`:** Tolak jika `running_state != RunningState::Idle`, validasi `is_safe_user_subdir_for_removal` di dalam `prefixes_dir()`, hapus direktori (baik per-game, yatim, maupun `shared`), dan emit `PrefixesUpdated`.

### 3. Frontend (`frontend/ui_shell`)
- **State (`session.rs`, `dispatcher.rs`, `commands.rs`):** Simpan `steam_runtimes` dan `prefixes`, teruskan event `SteamRuntimesUpdated` & `PrefixesUpdated`, dan daftarkan command baru di `LauncherCommand`.
- **Dynamic Island Settings (`views/island_panels/settings_panel.rs`):**
  - Seksi **Steam Runtime (`steamrt3` & `steamrt4`)**: tampilkan status/ukuran + tombol **Install**, **Repair**, **Uninstall**.
  - Seksi **Manajemen Prefix**: tampilkan daftar prefix (`name`, `size`, label `Shared` / `In Use` / `Orphaned`) + tombol **Hapus** dengan dialog konfirmasi eksplisit (khususnya saat menghapus `shared` atau prefix yang sedang dipakai game).
- **Setup Screen (`views/setup_screen.rs`):**
  - Tambahkan `PathInput` untuk **Lokasi Instalasi Game** (default `games_dir()`) dan **Lokasi Prefix** (default `prefixes_dir()`).
  - Tambahkan `ToggleSwitch` **Shared Prefix** (default `checked = true`).
  - Tambahkan badge/ikon `(i)` dengan `TooltipWrapper` di setiap bagian/fitur di `SetupScreen` (Bahasa Indonesia, Ringkas & Informatif).
