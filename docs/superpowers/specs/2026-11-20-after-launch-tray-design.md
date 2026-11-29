# Desain Migrasi Modul After Launch & System Tray (Default Aktif)

**Tanggal:** 2026-11-20
**Status:** Menunggu Persetujuan

## Tujuan
1. Memisahkan dan menyatukan seluruh logika serta UI pengaturan **After Launch** ke file/modul khusus `after_launch`.
2. Menjadikan **System Tray** sebagai perilaku default saat game berjalan (`AfterLaunchAction::SystemTray`): jendela GPUI ditutup sementara agar Vulkan/`wgpu` surface dilepas (**GPU VRAM = 0 MiB**, **CPU ~0%**), proses launcher tetap idle memantau game lewat tray icon, dan otomatis membuka kembali jendela launcher saat game selesai.
3. Mempertahankan perilaku tombol close (`X`) di jendela launcher agar langsung keluar aplikasi (`cx.quit()`) ketika pengguna menutupnya secara manual saat `Idle`.

## Arsitektur

1. **Domain Model & Persistensi (`AfterLaunchAction`)**
   - `shared/domain/src/settings.rs`:
     - Tambahkan enum `AfterLaunchAction { #[default] SystemTray, KeepOpen, ExitLauncher }`.
     - Perbarui `GlobalSettings` dan `GlobalSettingsPatch` menggunakan `after_launch: AfterLaunchAction` (serta helper `GlobalSettings::exit_after_launch(&self) -> bool` agar pemanggil backend tetap ringkas).
   - `backend/linux/src/store.rs` & `ops/runner_prefix_ops.rs` & `ops/launch_ops.rs`:
     - Simpan `after_launch` di `config.json` dengan migrasi otomatis dari `config.json` lama (`exit_after_launch: true` → `ExitLauncher`; jika belum diset → default `SystemTray`).
     - `launch_ops.rs` memakai `after_launch == AfterLaunchAction::ExitLauncher` untuk menentukan mode detach/exit backend.

2. **Pemisahan UI & State After Launch (`frontend/ui_shell`)**
   - File baru: **`frontend/ui_shell/src/views/island_panels/settings_panel/after_launch.rs`**:
     - Memindahkan seluruh state, sinkronisasi patch (`update_global_settings`), dan komponen render `"After Launch"` dari `settings_panel/mod.rs` dan `sections.rs` ke satu file terpadu.
     - Menampilkan 3 pilihan segmen yang jelas:
       - `System Tray` *(default aktif)*
       - `Keep Open`
       - `Exit Launcher`
   - `frontend/ui_shell/src/state/settings_helpers.rs`: sinkronkan `after_launch: Option<AfterLaunchAction>` pada `SettingsSyncDiff`.

3. **System Tray & Window Lifecycle (`frontend/app/src/after_launch.rs`)**
   - Memisahkan logika lifecycle window & System Tray ke **`frontend/app/src/after_launch.rs`**:
     - `frontend/app/src/main.rs` memakai `QuitMode::Explicit` dan mendelegasikan registrasi close handler (`X` -> `cx.quit()`), pemantauan `SessionEntity`, serta tray event loop ke `after_launch.rs`.
     - **System Tray native Linux (`ksni` StatusNotifierItem over D-Bus, via `zbus`):**
       - Menggunakan ikon launcher (ARGB32 pixmap hasil decode aset ikon Dolphin) tanpa dependensi GTK.
       - Menu tray:
         - **Show Launcher** (buka ulang jendela GPUI & fokuskan)
         - **Stop Game** *(aktif saat `RunningState != Idle`, memanggil `backend.terminate_running_game()`)*
         - **Quit** (keluar penuh dari aplikasi via `cx.quit()`)
     - **Alur Transisi:**
       - `RunningState != Idle` **dan** `after_launch == SystemTray` → spawn/aktifkan tray, tutup `WindowHandle` via `window.remove_window()` (melepas `wgpu`/Vulkan surface → **0 MiB VRAM GPU**, **~0% CPU**), tandai `hidden_for_game = true`.
       - `RunningState::Idle` **dan** `hidden_for_game == true` → otomatis buka kembali jendela launcher (beserta video 1080p) dan reset `hidden_for_game = false`.
       - Klik tombol `X` manual oleh pengguna pada jendela → langsung keluar aplikasi (`cx.quit()`).
