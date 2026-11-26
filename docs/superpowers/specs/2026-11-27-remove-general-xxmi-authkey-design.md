# Desain Penghapusan Tab General, XXMI Mods, dan Export Game Wish / Authkey

## Ukuran Pekerjaan
Perubahan kecil–menengah yang bersih (*cleanup refactoring* lintas crate tanpa arsitektur baru): menghapus 3 fitur beserta seluruh kode warisannya di 6 crate (`domain`, `storage`, `backend-api`, `backend-linux`, `game-settings-ctrl`, `ui`) agar nol *dead code*.

## Maksud & Alasan
Menyederhanakan modal **Game Settings** dan membersihkan permukaan kode dari fitur yang tidak dipakai atau masih berupa stub:
- Tab **General** tidak lagi diperlukan karena sebagian besar informasi sudah tercermin di judul modal dan lokasi data prefix lebih cocok berada di tab **Manage**.
- Tab **XXMI Mods** (3DMigoto) tidak digunakan dan meninggalkan field konfigurasi serta injeksi env `XXMI_ENABLE`/`XXMI_PATH` yang tidak diperlukan.
- Fitur **Export Game Wish / Gacha Authkey** (`copy_authkey`) di backend Linux memang masih stub error Fase 1 sehingga hanya menjadi *dead code* di trait, domain, UI, dan test.

## Tujuan, Non-Tujuan, & Anti-Tujuan
- **Tujuan:**
  - Menghapus total `GameSettingTab::General` dan `GameSettingTab::Xxmi` sehingga modal Game Settings menjadi 5 tab: `Launch`, `FPS Unlock`, `Compatibility`, `Manage`, `Uninstall`, dengan `GameSettingTab::Launch` sebagai tab default.
  - Memindahkan kartu **`Game Prefix Data Location`** (path data game spesifik di dalam shared prefix + tombol `Open Folder` + catatan `"Prefix location is managed globally in Settings"`) ke tab **Manage** menggantikan kartu `"Open Wine Prefix Directory"`.
  - Menampilkan versi terpasang pada judul modal Game Settings (mis. `Game Settings - Genshin Impact - 7.2.0` bila versi tersedia, atau `Game Settings - Genshin Impact` jika tidak diketahui) agar info versi tidak hilang saat tab `General` dihapus.
  - Menghapus seluruh kode warisan XXMI (`xxmi_enabled`, `xxmi_path`, `XXMI_ENABLE`, `XXMI_PATH`, `render_xxmi_tab`, state/focus handle UI, patch builder, test).
  - Menghapus seluruh kode warisan Authkey / Export Wish (`AuthkeyMode`, `LauncherBackend::copy_authkey`, `copy_authkey_impl`, tombol `Copy URL`/`Copy Raw Key`/`Direct Clipboard`, focus handles & action `copy_authkey`, test).
  - Memastikan `cargo clippy --workspace --all-targets -- -D warnings` = 0 warning dan seluruh `cargo test --workspace` lulus tanpa menyisakan *dead code*.
- **Non-Tujuan:**
  - Tidak mengubah format migrasi atau merusak `config.json` pengguna yang sudah ada (serde default pada `PersistedInstallSettings` sudah otomatis mengabaikan field lama `"xxmi_enabled"` dan `"xxmi_path"` saat dibaca).
  - Tidak mengubah perilaku perlindungan file user/mod pada Delta Update (`crates/game-downloader/tests/game_downloader.rs` tetap menguji perlindungan file non-manifest).
  - Tidak menghapus dokumen spesifikasi/rencana historis lama di `docs/superpowers/`.
- **Anti-Tujuan:**
  - Hanya menyembunyikan tab/tombol di UI sambil membiarkan field, trait method, stub backend, atau focus handle menjadi *dead code*.
  - Menghilangkan akses pengguna untuk membuka folder data game di dalam shared prefix (`game_prefix_data_dir`).

## Pendekatan yang Dipertimbangkan
1. **Penghapusan Vertikal Tuntas (End-to-End Cleanup) *(Dipilih)***
   - Mencabut tuntas dari `domain` → `storage` → `backend-api` → `backend-linux` → `game-settings-ctrl` → `ui` → test & `README.md`, serta memindahkan kartu `Game Prefix Data Location` ke tab `Manage`.
   - *Trade-off:* Menyentuh ~14 file lintas crate, tetapi menjamin zero *dead code*, zero clippy warning, dan kode jauh lebih ringkas serta mudah dirawat.
2. **Sembunyikan di UI Saja *(Ditolak)***
   - Hanya menghapus tab/tombol dari tampilan UI tanpa menghapus field/method backend & domain.
   - *Alasan ditolak:* Bertentangan langsung dengan permintaan pengguna agar bersih tanpa kode warisan dan akan memicu *dead code* di banyak crate.

## Rincian Perubahan yang Diputuskan
1. **Domain & Storage (`crates/domain`, `crates/storage`):**
   - `crates/domain/src/navigation.rs`: hapus `GameSettingTab::General` dan `GameSettingTab::Xxmi`; jadikan `GameSettingTab::Launch` sebagai `#[default]`.
   - `crates/domain/src/settings.rs`: hapus `xxmi_enabled` dan `xxmi_path` dari `InstallSettings` dan `InstallSettingPatch`.
   - `crates/domain/src/library.rs` & `crates/domain/src/lib.rs`: hapus `AuthkeyMode` dan re-export-nya; bersihkan assertion `AuthkeyMode` di `crates/domain/tests/domain_models.rs`.
   - `crates/storage/src/store.rs`: hapus `xxmi_enabled` dan `xxmi_path` dari `PersistedInstallSettings`, `to_domain`, dan `from_domain`.
2. **Backend API & Linux Backend (`crates/backend-api`, `crates/backend-linux`):**
   - `crates/backend-api/src/lib.rs`: hapus `copy_authkey` dari trait `LauncherBackend` dan import `AuthkeyMode`.
   - `crates/backend-linux/src/lib.rs`: hapus impl `copy_authkey` dan import `AuthkeyMode`.
   - `crates/backend-linux/src/ops/launch_ops.rs`: hapus blok injeksi `XXMI_ENABLE`/`XXMI_PATH`, hapus `copy_authkey_impl` dan import `AuthkeyMode`.
   - `crates/backend-linux/src/ops/library_ops.rs`: hapus penugasan `patch.xxmi_enabled` dan `patch.xxmi_path`.
   - `crates/backend-linux/tests/linux_backend_e2e.rs`: hapus `test_e2e_copy_authkey_validation_error` dan import `AuthkeyMode`.
3. **Controller & UI (`crates/game-settings-ctrl`, `ui`, `README.md`):**
   - `crates/game-settings-ctrl/src/lib.rs`: ubah `GAME_SETTING_TABS` menjadi 5 tab (`[Launch, Fps, Compat, Manage, Uninstall]`), default `active_tab: GameSettingTab::Launch`, hapus parameter/field `xxmi_enabled`/`xxmi_path` dari `default_install_settings`, `build_install_setting_patch`, `apply_install_setting_patch`, serta perbarui unit test.
   - `ui/src/popups/game_settings/`:
     - `mod.rs`: hapus `xxmi_toggle_focus`, `xxmi_path_input`, `xxmi_toggle`, `copy_url_focus`, `copy_raw_focus`, `copy_clipboard_focus`; hapus match arm `General` dan `Xxmi`; tampilkan versi game di judul `PopupFrame` (`Game Settings - {display_name} - {version}` jika versi tersedia, selainnya `Game Settings - {display_name}`).
     - `actions.rs`: hapus `copy_authkey` dan import `AuthkeyMode`; sesuaikan argumen `build_install_setting_patch`.
     - `tabs/general_and_launch.rs` → rename ke `tabs/launch_and_tweaks.rs` (update `tabs/mod.rs`), hapus `render_general_tab` dan `render_xxmi_tab`.
     - `tabs/manage_tab.rs`: hapus kartu `"Export Game Wish / Gacha Authkey"` & import `AuthkeyMode`; ganti kartu `"Open Wine Prefix Directory"` menjadi **`Game Prefix Data Location`** yang menampilkan `self.game_prefix_data_dir(cx)` + tombol `"Open Folder"` + subteks `"Prefix location is managed globally in Settings"`.
   - `ui/src/home_stage/install_context_menu.rs` & `ui/src/home_stage/home_overlays.rs`: ganti `initial_tab: GameSettingTab::General` → `GameSettingTab::Launch`.
   - `ui/tests/common/mod.rs`: hapus `patch.xxmi_enabled`, `patch.xxmi_path`, dan impl `copy_authkey` dari mock backend.
   - `README.md`: perbarui baris ringkasan tab Game Settings dari 7 tab menjadi 5 tab (`Launch`, `FPS Unlock`, `Compatibility`, `Manage`, `Uninstall`).

## Yang Diserahkan ke Builder
- Penyesuaian detail urutan import/formatting agar 100% bersih terhadap `cargo clippy --workspace --all-targets -- -D warnings`.
- Menambah/memperbarui unit test `game-settings-ctrl` dan verifikasi deserialisasi `PersistedInstallSettings` dengan field lama `xxmi_enabled`/`xxmi_path` di `crates/storage` agar kompatibilitas mundur `config.json` terbukti lewat test.
