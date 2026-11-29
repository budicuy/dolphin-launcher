# Desain: Wuthering Waves Quality Radio (`-krqlv=`), Multi-Install Packs, & Komponen Radio Reusable

## Ukuran Pekerjaan
Proyek kecil–menengah lintas 7 crate (`components`, `domain`, `storage`, `cdn-kuro`, `download-wizard`, `game-settings-ctrl`, `backend-linux`, `ui`): menambahkan komponen reusable `RadioItem`, mengubah manajemen quality pack Wuthering Waves menjadi multi-install (Opsi A), menambahkan pilihan radio Quality khusus `wuwa` di tab **Launch** dengan status `Installed` (hijau) / `Not Installed` (merah) + konfirmasi unduh, serta menyelaraskan injeksi argumen `-krqlv=` di backend dan membersihkan kode warisan eksklusivitas 1-tier lama.

## Maksud & Alasan
- Pada Wuthering Waves, launcher harus menyuntikkan argumen `-krqlv=sd`, `-krqlv=hd`, atau `-krqlv=uhd` sesuai kualitas yang dipilih pengguna.
- Sebelumnya, kode memaksa pack kualitas WuWa saling eksklusif (hanya 1 tier boleh terinstall di disk) dan tidak menyediakan pemilih kualitas aktif di tab **Launch**.
- Dengan **Opsi A**, pengguna dapat memasang lebih dari satu quality pack sekaligus (mis. `HD` & `UHD` sama-sama `Installed`), menghapus pack mana saja di tab **Manage**, dan memilih quality mana yang aktif dipakai saat launch langsung lewat kontrol **Radio** di tab **Launch** (dengan konfirmasi download jika memilih tier yang masih `Not Installed`).

## Tujuan, Non-Tujuan, & Anti-Tujuan
- **Tujuan:**
  1. **Komponen Radio reusable (`components/src/radio.rs`):**
     - Karena `components/src/` belum memiliki komponen radio, buat komponen reusable `RadioItem` (di-export dari `dolphin_components`) memakai 100% `DesignTokens` (nol `px(...)` atau warna literal di luar `tokens.rs` agar lulus `static_token_audit`).
     - Menampilkan indikator lingkaran radio `(•)` / `( )`, label utama, badge status berwarna opsional (`Installed` hijau `t.colors.success` / `Not Installed` merah `t.colors.danger`), teks sekunder kanan opsional (ukuran pack mis. `42.64 GB`), serta `.on_click(...)`.
  2. **Model & Persistensi `wuwa_quality` (`domain`, `storage`, `game-settings-ctrl`):**
     - Tambahkan field `pub wuwa_quality: String` (nilai valid: `""`, `"sd"`, `"hd"`, `"uhd"`) pada `InstallSettings`, `InstallSettingPatch` (`Option<String>`), dan `PersistedInstallSettings` (`#[serde(default)]`, 100% backward-compatible dengan `config.json` lama).
     - Pastikan saat `wuwa_quality` dipilih dan disimpan, nilai dinormalisasi lowercase (`sd`/`hd`/`uhd`).
  3. **Multi-Install Quality Packs & Bersihkan Kode Warisan Eksklusivitas 1-Tier:**
     - Hapus logika paksaan saling eksklusif WuWa (`sd`/`hd`/`uhd`) di:
       - `crates/backend-linux/src/ops/download_ops.rs` (`normalize_optional_packages`: tetap trim, dedup case-insensitive, canonicalize `sd`/`hd`/`uhd` ke lowercase, tetapi **tidak lagi membuang tier lain**).
       - `crates/game-settings-ctrl/src/lib.rs` (`toggle_optional_package`: menjadi multi-select murni).
       - `crates/download-wizard/src/lib.rs` (`toggle_optional_package_in_set`: menjadi multi-select murni).
     - Di `crates/cdn-kuro/src/lib.rs` (`resolve_kuro_release`): dedup daftar file berdasarkan `dest` agar bila 2 quality pack berbagi file, tidak terunduh ganda.
     - Di `crates/backend-linux/src/ops/download_ops.rs` (`update_optional_packages_impl`): bila user menghapus tier yang sebelumnya menjadi `inst.settings.wuwa_quality` dari tab **Manage**, otomatis fallback `inst.settings.wuwa_quality` ke tier tertinggi yang tersisa di `normalized` (atau `""` jika tidak ada).
     - Di `crates/backend-linux/src/ops/library_ops.rs` (`add_install_impl`): bila `wuwa` di-install/import dengan quality pack dan `wuwa_quality` masih kosong, set awal `wuwa_quality` ke tier tertinggi yang dipilih (`uhd > hd > sd`).
  4. **Injeksi `-krqlv=` di Backend (`crates/backend-linux/src/ops/launch_ops.rs`):**
     - Perbarui `apply_dynamic_game_launch_args(game_id, wuwa_quality, selected_optional_packages, args)`:
       - Tetap khusus `game_id == "wuwa"` dan tetap menghormati override manual `-krqlv...` di `Custom Launch Arguments`.
       - Prioritas 1: gunakan `wuwa_quality` (`"sd"` / `"hd"` / `"uhd"`) bila diisi dan valid (dan bila `selected_optional_packages` tidak kosong, pastikan tier tersebut terinstall; jika tidak terinstall, fallback ke tier tertinggi yang terinstall).
       - Prioritas 2 (fallback instalasi lama yang `wuwa_quality`-nya masih kosong): pilih tier tertinggi di `selected_optional_packages` (`uhd > hd > sd`).
  5. **UI Radio Quality Khusus WuWa di Tab `Launch` + Dialog Konfirmasi Unduh (`ui/src/popups/game_settings/`):**
     - Di tab **Launch** (`ui/src/popups/game_settings/tabs/launch_and_tweaks.rs`), khusus ketika `game_id.eq_ignore_ascii_case("wuwa")`, tampilkan kartu **`Graphics Quality (-krqlv)`** dengan 3 `RadioItem`:
       - `( ) SD` — badge hijau **`Installed`** atau merah **`Not Installed`** (+ ukuran jika preflight tersedia)
       - `( ) HD` — badge hijau **`Installed`** atau merah **`Not Installed`** (+ ukuran)
       - `( ) UHD` — badge hijau **`Installed`** atau merah **`Not Installed`** (+ ukuran)
     - **Klik radio yang `Installed`:** langsung memilih quality tersebut sebagai aktif (langsung memperbarui `wuwa_quality` di state modal dan ikut tersimpan saat `Save Settings` — atau langsung persist via `update_install_setting` agar sinkron instan meski user tutup modal!). *Pilihan desain terbaik:* langsung simpan ke backend (`update_install_setting` patch `wuwa_quality`) saat klik tier yang sudah `Installed` **dan** ikut disinkronkan pada `Save Settings`, supaya tidak ada risiko user klik radio lalu lupa klik Save.
     - **Klik radio yang `Not Installed`:** menampilkan dialog konfirmasi di dalam modal Game Settings (`"Download <TIER> Quality Pack?"` + ukuran download jika tersedia, tombol **`Cancel`** dan **`Download & Activate`**).
       - Jika **`Cancel`**: tutup dialog, pilihan radio tetap di tier sebelumnya.
       - Jika **`Download & Activate`**: simpan `wuwa_quality = <tier>` via `update_install_setting` **dan** panggil `update_optional_packages` dengan daftar `installed_optional_packages + <tier>` (menambahkan pack baru tanpa menghapus pack yang sudah ada!), lalu tutup dialog konfirmasi.
     - Di tab **Manage**, kartu `Optional Packs (Audio / Quality)` tetap berfungsi multi-select sehingga user tetap bebas menambah atau menghapus pack SD/HD/UHD kapan saja.
- **Non-Tujuan:**
  - Tidak menampilkan radio Graphics Quality untuk game selain Wuthering Waves (Genshin, HSR, ZZZ tetap hanya menampilkan audio packs di tab Manage & Download Wizard).
  - Tidak mengubah format argumen manual user jika user mengetik `-krqlv=...` sendiri di `Custom Launch Arguments`.
- **Anti-Tujuan:**
  - Menyisakan kode warisan eksklusivitas 1-tier WuWa yang diam-diam menghapus pack HD ketika user mendownload UHD.
  - Menyisakan `px(...)` atau warna literal di `components/src/radio.rs` yang melanggar `static_token_audit`.
  - Mengizinkan `-krqlv=` menunjuk ke quality tier yang sudah dihapus oleh user dari tab Manage.

## Pendekatan yang Dipertimbangkan
1. **Opsi A — Multi-Install Quality Packs + Field `wuwa_quality` + Reusable `RadioItem` di Tab `Launch` *(Dipilih)***
   - *Trade-off:* Memisahkan secara bersih *pack apa saja yang terinstall di disk* (`selected_optional_packages`) dari *tier mana yang aktif diluncurkan* (`settings.wuwa_quality`). User bebas menginstall lebih dari satu pack (mis. `HD` & `UHD`), berpindah instan lewat radio di tab **Launch**, atau menghapus pack lama di tab **Manage** untuk menghemat disk.
2. **Opsi B — Single-Install Exclusive Quality Pack *(Ditolak)***
   - *Alasan ditolak:* Tidak memungkinkan dua quality pack terinstall bersamaan dan kurang fleksibel untuk berpindah-pindah kualitas tanpa mengunduh ulang puluhan GB.

## Rincian Perubahan per Area
1. **`components`:**
   - Tambah `components/src/radio.rs` (`RadioItem`) menggunakan `DesignTokens` (termasuk token ukuran radio di `components/src/tokens.rs` jika diperlukan), export di `components/src/lib.rs`, dan tambah unit test di `components/tests/interactive_primitives.rs`.
2. **`crates/domain` & `crates/storage`:**
   - Tambah `wuwa_quality: String` pada `InstallSettings`, `wuwa_quality: Option<String>` pada `InstallSettingPatch`, `#[serde(default)] pub wuwa_quality: String` pada `PersistedInstallSettings` (+ unit test backward-compat `config.json` lama).
3. **`crates/cdn-kuro`:**
   - Dedup file berdasarkan `dest` di `resolve_kuro_release` ketika lebih dari satu quality pack dipilih sekaligus (+ unit test).
4. **`crates/download-wizard` & `crates/game-settings-ctrl`:**
   - Hapus kode warisan eksklusivitas 1-tier WuWa di `toggle_optional_package_in_set` & `toggle_optional_package` (ubah menjadi multi-select murni, perbarui unit test).
   - Tambahkan dukungan `wuwa_quality` di `default_install_settings`, `build_install_setting_patch`, `apply_install_setting_patch`, serta helper `resolved_active_wuwa_quality(wuwa_quality, installed_packs)` pada `GameSettingsController`.
5. **`crates/backend-linux`:**
   - `ops/download_ops.rs`: hapus eksklusivitas 1-tier WuWa di `normalize_optional_packages` (tetap canonical lowercase `sd`/`hd`/`uhd` + dedup); di `update_optional_packages_impl`, auto-fallback `inst.settings.wuwa_quality` bila tier aktif ikut dihapus.
   - `ops/library_ops.rs`: persist `patch.wuwa_quality` pada `update_install_setting_impl`; set default `wuwa_quality` pada `add_install_impl` untuk WuWa bila pack dipilih.
   - `ops/launch_ops.rs`: perbarui `apply_dynamic_game_launch_args` agar memakai `inst.settings.wuwa_quality` (dengan fallback aman ke tier tertinggi terinstall & tetap hormati manual `-krqlv`), perbarui unit tests + E2E tests (multi-install HD + UHD, switch `-krqlv=`, auto-fallback saat hapus pack).
6. **`ui`:**
   - `ui/src/popups/game_settings/{mod.rs, actions.rs, tabs/launch_and_tweaks.rs}`: tambah state `selected_wuwa_quality` & `pending_quality_download: Option<String>`, render kartu **`Graphics Quality (-krqlv)`** dengan 3 `RadioItem` (`SD`, `HD`, `UHD`) khusus untuk `wuwa` di tab **Launch** (hijau `Installed` / merah `Not Installed`), render dialog konfirmasi unduh saat klik `Not Installed`, langsung persist saat klik `Installed`, dan perbarui `ui/tests/common/mod.rs`.

## Yang Diserahkan ke Builder
- Penentuan dimensi radio outer/inner dot di `components/src/tokens.rs` (mis. `radio_size_px`, `radio_dot_size_px`) agar tetap 100% lolos `static_token_audit`.
- Penyesuaian seluruh test lama yang sebelumnya menguji eksklusivitas 1-tier WuWa menjadi test perilaku multi-install Opsi A.
