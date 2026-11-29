# Desain: Per-Pack Install/Repair/Remove, Dual File Integrity Verify, & Fix Layout `Open Folder`

## Ukuran Pekerjaan
Proyek kecil–menengah lintas 7 crate (`domain`, `cdn-sophon`, `cdn-kuro`, `game-downloader`, `backend-api`, `backend-linux`, `game-settings-ctrl`, `ui`): menggantikan alur lama checkbox + `Apply & Sync Packs` dengan tombol aksi langsung per-pack (`Install` / `Repair` / `Remove`) yang hanya menyentuh file milik pack tersebut, membagi `File Integrity` menjadi 2 mode verifikasi (`Repair Game Files Only` dan `Repair Game + Audio/Quality`), serta memperbaiki tombol `Open Folder` yang meluap keluar kotak.

## Maksud & Alasan
- Alur lama (`[x]` checkbox + `Apply & Sync Packs`) memaksa verifikasi ulang seluruh file game inti (60–100+ GB) hanya untuk menginstall, memperbaiki, atau menghapus satu pack audio/kualitas, dan gagal menghapus file pack lama pada game hasil import yang belum punya `.dolphin-manifest.json`.
- Pengguna menginginkan kontrol langsung per-pack untuk semua game (HoYoPlay audio packs: Genshin, HSR, ZZZ; dan Kuro quality packs: Wuthering Waves), opsi verifikasi terpisah untuk game-only vs game+pack (dengan syarat minimal 1 pack terinstall), serta perbaikan layout path panjang pada kartu `Game Prefix Data Location`.

## Tujuan, Non-Tujuan, & Anti-Tujuan
- **Tujuan:**
  1. **Aksi Per-Pack Langsung (`Install`, `Repair`, `Remove`) Tanpa Verifikasi File Game Inti:**
     - **Hapus** tombol `Apply & Sync Packs`, checkbox `[x]`/`[ ]` di tab **Manage**, dan method warisan `LauncherBackend::update_optional_packages` (digantikan oleh `LauncherBackend::manage_optional_package(install_id, package_id, action)` dengan enum `OptionalPackAction { Install, Repair, Remove }`).
     - Di `crates/cdn-sophon`: tambah `resolve_sophon_pack_only(http, spec, pack_id)` yang hanya mengunduh & mem-parse manifest `.zstd` dengan `matching_field == pack_id` (tanpa manifest `"game"`).
     - Di `crates/cdn-kuro`: tambah `resolve_kuro_pack_only(http, spec, pack_id)` yang hanya mengambil `indexFile.json` untuk tier `sd`/`hd`/`uhd` tersebut (tanpa `common` pack).
     - Di `crates/game-downloader`: tambah mode / opsi agar job pack-only (`Install` / `Repair` 1 pack) hanya memproses aset milik pack tersebut, **tidak** menghapus file milik game inti atau pack lain (`prune_obsolete = false`), dan **menggabungkan (merge)** `managed_files` serta `selected_components` ke `.dolphin-manifest.json`.
     - **`[Install]`** (untuk pack `Not Installed`): mengunduh hanya file milik pack itu saja, menambahkan `pack_id` ke `selected_optional_packages` (di `config.json` & `.dolphin-manifest.json`). Dipakai juga oleh dialog `Download & Activate` di tab **Launch** WuWa agar tidak re-verify file `common`!
     - **`[Repair]`** (untuk pack `Installed`): hanya memverifikasi & memperbaiki file milik pack tersebut (tanpa memverifikasi file game inti).
     - **`[Remove]`** (untuk pack `Installed`): memunculkan dialog konfirmasi singkat (`"Remove <Pack>?"`, `Cancel` / `Remove`) agar anti salah klik, lalu secara **instan** (tanpa antrean verify seluruh game!) me-resolve daftar file pack tersebut dari CDN (dengan *safety guard* mengecualikan file yang masih dipakai oleh core `common`/pack lain yang tetap terinstall), menghapus file-file eksklusif milik pack itu dari disk, menghapus `pack_id` dari `config.json` & `.dolphin-manifest.json`, dan untuk WuWa otomatis fallback `wuwa_quality` bila tier aktif yang dihapus.
  2. **Dua Opsi di Kartu `File Integrity`:**
     - Ganti `LauncherBackend::verify_install(install_id)` menjadi `LauncherBackend::verify_install(install_id, scope: VerifyScope)` dengan `pub enum VerifyScope { GameFilesOnly, GameAndOptionalPacks }`.
     - **`[Repair Game Files Only]`**: hanya memverifikasi & memperbaiki file game inti (tidak memverifikasi dan **tidak menghapus** file audio/quality packs yang terinstall; `selected_optional_packages` di `config.json` dan `.dolphin-manifest.json` tetap terjaga utuh!).
     - **`[Repair Game + Audio/Quality]`**: memverifikasi & memperbaiki file game inti + semua audio/quality packs yang terinstall.
     - **Validasi wajib:** tombol **`[Repair Game + Audio/Quality]`** **disabled** di UI (dan ditolak dengan `BackendError::Validation` di backend) apabila belum ada minimal 1 audio/quality pack yang terinstall (`installed_optional_packages.is_empty()`).
  3. **Tampilan UI Tab `Manage` (Pure English):**
     - Kartu **`File Integrity`** dengan 2 tombol sejajar: **`Repair Game Files Only`** dan **`Repair Game + Audio/Quality`** (disabled bila tidak ada pack terinstall).
     - Kartu **`Optional Packs (Audio / Quality)`** tanpa tombol `Apply & Sync Packs`:
       - Pack `Installed`: `<Label>` + badge hijau **`Installed`** + `<Size>` di kiri, tombol **`Repair`** + tombol merah **`Remove`** di kanan.
       - Pack `Not Installed`: `<Label>` + badge merah **`Not Installed`** + `<Size>` di kiri, tombol **`Install`** di kanan.
  4. **Perbaikan Layout Tombol `Open Folder` Keluar Kotak:**
     - Pada kartu **`Open Game Installation Directory`** dan **`Game Prefix Data Location`** di `ui/src/popups/game_settings/tabs/manage_tab.rs`, tambahkan `.flex_1().min_w_0().overflow_hidden()` pada blok teks kiri + `.truncate()` / wrap aman pada teks path, dan `.flex_shrink_0()` pada tombol **`Open Folder`** agar tombol tidak pernah terdorong keluar batas kotak meski path sangat panjang.
- **Non-Tujuan:**
  - Tidak mengubah tampilan & perilaku checklist `Optional Packs` di **Download Wizard** (Fresh Install / Import tetap memakai multi-select sebelum unduhan awal).
  - Tidak mengubah alur `Update` (delta update game tetap memperbarui core + seluruh pack yang terinstall dan membersihkan file usang).
- **Anti-Tujuan:**
  - `Repair Game Files Only` tidak sengaja menghapus file audio/quality packs yang sedang terinstall saat langkah cleanup obsolete files.
  - `[Remove]` menghapus file yang ternyata masih dipakai bersama oleh core game atau pack lain yang tetap terinstall.
  - Menyisakan kode warisan `Apply & Sync Packs`, `update_optional_packages`, atau `toggle_optional_package` di `GameSettingsModal`/`GameSettingsController`.

## Pendekatan yang Dipertimbangkan
1. **Per-Pack Resolver (`resolve_*_pack_only`) + `manage_optional_package` + `VerifyScope` *(Dipilih)***
   - *Cara kerja:* Memanfaatkan fakta bahwa Sophon (manifest `.zstd` per `matching_field`) dan Kuro (`indexFile.json` per tier `sd`/`hd`/`uhd`) memang memisahkan metadata setiap pack. Menyatukan aksi per-pack dalam 1 method trait `manage_optional_package(install_id, package_id, OptionalPackAction)` dan memperluas `verify_install(install_id, VerifyScope)` menjaga permukaan `LauncherBackend` tetap ramping tanpa *dead code*.
   - *Trade-off:* Operasi Install/Repair/Remove 1 pack menjadi sangat cepat karena tidak menyentuh 60–100 GB file game inti, dan Remove bekerja bahkan pada game hasil Import tanpa `.dolphin-manifest.json`.
2. **Menyaring di Sisi Downloader Saja Tanpa `resolve_*_pack_only` *(Ditolak)***
   - *Alasan ditolak:* Tetap memaksa mengunduh & mem-parse seluruh manifest `.zstd` / `indexFile.json` file game inti setiap kali user hanya ingin memperbaiki atau menghapus satu pack.

## Rincian Perubahan per Area
1. **`crates/domain` & `crates/backend-api`:**
   - Tambah `pub enum VerifyScope { GameFilesOnly, GameAndOptionalPacks }` dan `pub enum OptionalPackAction { Install, Repair, Remove }` di `crates/domain/src/library.rs` (re-export di `crates/domain/src/lib.rs`).
   - Di `crates/backend-api/src/lib.rs`: ubah `verify_install(&self, install_id: &str, scope: VerifyScope)` dan ganti `update_optional_packages` → `manage_optional_package(&self, install_id: &str, package_id: &str, action: OptionalPackAction)`.
2. **`crates/cdn-sophon` & `crates/cdn-kuro`:**
   - `cdn-sophon`: tambah `resolve_sophon_pack_only(http, spec, pack_id)` (hanya manifest dengan `matching_field.eq_ignore_ascii_case(pack_id)`) + unit test.
   - `cdn-kuro`: tambah `resolve_kuro_pack_only(http, spec, pack_id)` (hanya tier URL `sd`/`hd`/`uhd` yang cocok) + unit test.
3. **`crates/game-downloader`:**
   - Tambah flag/mode (mis. `prune_obsolete: bool` & `merge_manifest: bool`, atau varian `GameDownloadMode::PackInstall` / `GameDownloadMode::PackRepair` / `GameDownloadMode::VerifyCoreOnly`):
     - `VerifyCoreOnly` (`Repair Game Files Only`): verifikasi core saja, **jangan** prune obsolete files dan **jangan** timpa `selected_components` / hapus daftar file pack di `.dolphin-manifest.json` (merge core files ke manifest yang ada).
     - `PackInstall` / `PackRepair`: hanya proses file milik pack tersebut, **jangan** prune obsolete files, dan merge `managed_files` + `pack_id` ke `.dolphin-manifest.json`.
4. **`crates/backend-linux`:**
   - Implementasi `verify_install_impl(install_id, scope)`: validasi `GameAndOptionalPacks` menolak bila `selected_optional_packages` kosong; `GameFilesOnly` menjalankan `VerifyCoreOnly` (menjaga pack tetap utuh).
   - Implementasi `manage_optional_package_impl(install_id, package_id, action)`:
     - `Install` → tambahkan `package_id` ke `selected_optional_packages` (persist `config.json`, emit `InstallSelected`) dan enqueue job pack-only (`PackInstall`) dengan `resolve_*_pack_only`.
     - `Repair` → validasi `package_id` ada di `selected_optional_packages`, enqueue job pack-only (`PackRepair`) dengan `resolve_*_pack_only`.
     - `Remove` → validasi `package_id` terinstall, resolve daftar file milik `package_id` dari CDN (`resolve_*_pack_only`), kurangi file yang juga berada di core + remaining packs (untuk Kuro multi-pack safety; untuk Sophon audio packs terpisah per bahasa tapi tetap bisa proteksi terhadap core/remaining bila perlu), hapus file-file tersebut dari disk + bersihkan folder kosong di dalamnya, hapus `package_id` dari `config.json` & `.dolphin-manifest.json`, auto-fallback `wuwa_quality` bila tier aktif dihapus, emit `InstallSelected` + `InstallSettingsUpdated` + info toast.
   - Perbarui E2E tests (`linux_backend_e2e.rs`) untuk menguji `VerifyScope::{GameFilesOnly, GameAndOptionalPacks}` (termasuk penolakan saat pack kosong), `OptionalPackAction::{Install, Repair, Remove}` (termasuk verifikasi file game inti tidak disentuh & fallback `wuwa_quality`).
5. **`crates/game-settings-ctrl` & `ui`:**
   - `crates/game-settings-ctrl`: hapus `selected_optional_packages` & `toggle_optional_package` (kode warisan `Apply & Sync Packs` — cukup pertahankan `installed_optional_packages`, `available_optional_packages`, dan tambah `pending_pack_removal: Option<String>` untuk dialog konfirmasi hapus pack).
   - `ui/src/popups/game_settings/tabs/manage_tab.rs`:
     - Kartu `File Integrity`: 2 tombol **`Repair Game Files Only`** & **`Repair Game + Audio/Quality`** (disabled bila `installed_optional_packages.is_empty()`).
     - Kartu `Optional Packs (Audio / Quality)`: hapus tombol `Apply & Sync Packs` & checkbox; render per-pack baris dengan badge hijau `Installed` (`[Repair]` + merah `[Remove]`) atau badge merah `Not Installed` (`[Install]`).
     - Kartu `Open Game Installation Directory` & `Game Prefix Data Location`: tambah `.flex_1().min_w_0().overflow_hidden()` pada kolom teks kiri + `.truncate()` pada path dan `.flex_shrink_0()` pada tombol `Open Folder`.
   - `ui/src/popups/game_settings/{mod.rs, actions.rs}`: hapus `apply_optional_packages` & `toggle_optional_package`; ganti dengan `verify_files(scope)`, `install_optional_pack`, `repair_optional_pack`, `request_remove_optional_pack`, `cancel_remove_optional_pack`, `confirm_remove_optional_pack` (dengan dialog konfirmasi overlay yang juga ditutup oleh `Esc`), dan ubah `confirm_wuwa_quality_download` di tab Launch agar memakai `manage_optional_package(..., OptionalPackAction::Install)` yang cepat!
   - `ui/tests/common/mod.rs`: sesuaikan mock `LauncherBackend` untuk `verify_install(id, scope)` dan `manage_optional_package(id, pkg, action)`.

## Yang Diserahkan ke Builder
- Penentuan teks pesan toast/dialog konfirmasi yang ringkas dalam Bahasa Inggris murni dan pembersihan seluruh import/test usang agar 0 warning clippy dan lulus `static_token_audit`.
