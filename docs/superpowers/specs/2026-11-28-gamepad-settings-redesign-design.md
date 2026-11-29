# Desain Rombakan UI Settings Gamepad Mode

**Tanggal:** 2026-11-28
**Status:** Draft (menunggu persetujuan pengguna)
**Target Workspace:** `/home/budicuy/Dokumen/PROJEK/dolphin-launcher`

---

## 1. Tujuan & Latar Belakang (*Intent & Why*)

Saat ini, Settings Drawer pada **Gamepad Mode** (`render_settings_drawer` selebar `640px`) meminjam langsung `IslandSettingsPanel` yang aslinya dirancang untuk mode desktop Classic Dynamic Island. Akibatnya:
- Seluruh 6 bagian pengaturan (*Interface & Audio*, *Appearance*, *Downloads*, *Paths & Storage*, *Dolphin Proton*, *Prefix Management*) menumpuk dalam **satu daftar scroll vertikal panjang (~22 kontrol)**, sehingga pengguna controller maupun keyboard harus menekan D-Pad/Arrow belasan kali hanya untuk mencapai *Dolphin Proton* atau *Prefix Management*.
- Kontrol angka seperti `Workers (1–8)` dan `Speed Limit` masih berupa input ketik manual disertai tombol `Save` / `Save Paths` terpisah, yang menyulitkan pengguna konsol/controller.
- Pada *Prefix Management*, tombol `Delete` langsung terpasang pada **Shared Prefix**, sehingga berisiko tinggi menghapus seluruh data Wine/AppData semua game sekaligus bila salah tekan di controller.

Rombakan ini membuat UI Settings khusus **Gamepad Mode** yang responsif, ringkas, nyaman dinavigasi memakai **D-Pad (controller)** maupun **Arrow Keys (keyboard)**, memakai kontrol konsol-native dengan penyimpanan otomatis senyap, 100% ikon SVG vektor asli, serta memproteksi *Shared Prefix* menjadi kartu **Overview** (hapus data khusus per-game).

---

## 2. Goals, Non-Goals, & Anti-Goals

### Goals
1. **Compact Split-Pane Left Sidebar (`760px`):** Tetap berupa sidebar slide-in dari tepi kiri dengan lebar secukupnya (`Rail Kategori 205px` + `Panel Kontrol 555px`) agar sisi kanan artwork Home/Detail Game tetap terlihat dan halaman di belakang tetap terjaga (`return_surface`).
2. **5 Kategori Jelas di Rail Kiri (Sticky):** *General & UI*, *Downloads*, *Paths & Storage*, *Dolphin Proton*, dan *Prefix Management* — Rail kiri tetap diam saat hanya Panel Kontrol kanan yang di-scroll.
3. **100% Ikon SVG Vektor Asli:** Tanpa emoji maupun ikon teks (`<`, `>`, `-`, `+`, `✕`). Menggunakan aset SVG stroke di `assets/icons/`.
4. **Rail Kiri Bersih:** Tanpa tanda chevron `>` di sisi kanan item kategori; status aktif dan fokus cukup ditampilkan melalui latar soft, border aksen, dan `focus_glow_shadow(t)` sesuai Accent Theme.
5. **Kontrol Konsol-Native + Auto-Save Senyap:**
   - Tanpa teks `"Auto-save aktif"` dan tanpa tombol `Save` / `Save Paths` manual.
   - `Download Workers` menggunakan stepper `− / +` (`1..=8`).
   - `Speed Limit` menggunakan selector preset cepat (`Unlimited`, `5 MB/s`, `10 MB/s`, `25 MB/s`, `50 MB/s`, `100 MB/s`) sambil tetap menghormati nilai KB/s kustom yang mungkin sebelumnya disimpan dari Classic Mode.
   - `Paths & Storage` menggunakan kartu path + tombol `Browse` (folder picker native bawaan GPUI via `cx.prompt_for_paths(PathPromptOptions { files: false, directories: true, multiple: false, .. })`, tanpa dependency baru) yang langsung menyimpan path saat folder dipilih.
6. **Proteksi Shared Prefix (`Prefix Management`):**
   - Prefix dengan `is_shared == true` ditampilkan sebagai **Kartu Overview read-only** (nama, jumlah game, total ukuran, lokasi folder) **tanpa tombol Delete full prefix**.
   - Aksi hapus hanya diberikan pada daftar **Per-Game Prefix Data** di bawahnya (dengan nama game ramah pengguna & konfirmasi inline `Cancel` / `Yes, Delete Data`).
7. **Navigasi 2-Zona (`Rail` ↔ `Content`) yang Konsisten:** Bekerja mulus untuk Gamepad D-Pad, Keyboard Arrow Keys, maupun Mouse, lengkap dengan `focus_glow_shadow(t)` dan `scroll_rect_into_view` anti-overshoot.
8. **Zero Regresi Classic Mode:** `IslandSettingsPanel` untuk Classic Mode (`DynamicIsland`) tetap utuh dan tidak rusak.

### Non-Goals
- Tidak mengubah tampilan Classic Mode (`DynamicIsland` Settings).
- Tidak menambah field baru ke `GlobalSettings` maupun mengubah trait `LauncherBackend`.
- Tidak menambahkan teks indikator `"Auto-save aktif"` atau tombol `Save` manual di Gamepad Settings.

### Anti-Goals
- Memunculkan tombol hapus seluruh *Shared Prefix* di Gamepad Settings.
- Menggunakan emoji atau karakter teks sebagai pengganti ikon SVG.
- Membentangkan Settings menjadi modal penuh 84%–100% yang menutup seluruh layar.
- Menyisakan *dead code*, unused asset, atau raw `px(`/`hsla(`/`rgb(`/`rgba(` di luar `components/src/tokens.rs`.

---

## 3. Pendekatan yang Dipertimbangkan (*Approaches*)

| Pendekatan | Ringkasan | Trade-off | Keputusan |
| :--- | :--- | :--- | :--- |
| **Opsi A (Direvisi) — Compact Split-Pane Left Sidebar (`760px`)** | Sidebar slide-in dari tepi kiri berisi Rail Kategori (`205px`) + Panel Kontrol (`555px`), 100% ikon SVG, tanpa `>` di rail, tanpa teks auto-save, dan Shared Prefix Overview. | Sedikit lebih lebar dari `640px` sebelumnya (+120px), tetapi menghilangkan scroll 22-item secara total sambil tetap memperlihatkan artwork/Detail di sisi kanan. | **DIPILIH** (sesuai pilihan & revisi pengguna) |
| **Opsi B — Tabbed Side Drawer (`740px`)** | Sidebar kiri dengan 5 pill tabs horizontal di bagian atas. | 5 tab horizontal mudah terasa padat pada lebar sidebar dan ruang vertikal konten berkurang. | Ditolak |
| **Opsi C — Full-Screen Console Settings (`100%`)** | Layar penuh 3 kolom ala PS5/SteamOS dengan panel inspektor kanan. | Menutup penuh artwork Home/Detail di belakang; terasa seperti pindah halaman penuh, bukan sidebar overlay cepat. | Ditolak |

---

## 4. Desain Fungsional & Arsitektur Teknis

### 4.1 Tata Letak & Token Design System (`components/src/tokens.rs`)
- Perbarui `ScaleTokens::gamepad_settings_drawer_width_px`: `640.0` → **`760.0`**.
- Tambah `ScaleTokens::gamepad_settings_rail_width_px`: **`205.0`** + getter `pub const fn gamepad_settings_rail_width(&self) -> Pixels`.
- Semua ukuran, radius, spacing, dan warna wajib memakai `DesignTokens` (zero raw `px(`/`hsla(`/`rgb(`/`rgba(` di `ui/src/`).

### 4.2 Aset Ikon SVG Vektor (`assets/icons/`)
- Memakai aset vektor stroke yang sudah ada di `assets/icons/`:
  - Header & Close: `icons/settings.svg`, `icons/x.svg`
  - 5 Kategori Rail & Judul Bagian:
    1. *General & UI* → `icons/sliders.svg`
    2. *Downloads* → `icons/download.svg`
    3. *Paths & Storage* → `icons/folder.svg`
    4. *Dolphin Proton* → `icons/cpu.svg`
    5. *Prefix Management* → `icons/layers.svg`
  - Tombol Aksi: `icons/refresh.svg`, `icons/download.svg`, `icons/sliders.svg`, `icons/folder.svg`, `icons/trash.svg`, `icons/plus.svg`
- Menambah **3 file SVG vektor murni** (gaya stroke Lucide `viewBox="0 0 24 24"`, `stroke="currentColor"`, ZERO `<text>`/`<tspan>`):
  - `assets/icons/minus.svg` (stepper `-`)
  - `assets/icons/chevron-left.svg` (preset `‹`)
  - `assets/icons/chevron-right.svg` (preset `›`)
  *(Catatan: `assets/icons/plus.svg` sudah tersedia di repo.)*

### 4.3 Helper Pure Rust di `crates/launcher-settings/src/lib.rs`
Tambahkan fungsi pure & teruji (tanpa ketergantungan GPUI):
- `pub const SPEED_LIMIT_PRESETS_KBPS: [u64; 6] = [0, 5_120, 10_240, 25_600, 51_200, 102_400];`
- `pub fn step_download_workers(current: u8, delta: i8) -> u8` — clamp ke `1..=8`.
- `pub fn step_speed_limit_kbps(current: u64, delta: i8) -> u64` — melangkah maju/mundur pada `SPEED_LIMIT_PRESETS_KBPS` (jika `current` adalah nilai kustom non-preset dari Classic Mode, `delta > 0` melompat ke preset pertama yang lebih besar atau wrap ke `0`, dan `delta < 0` melompat ke preset terbesar yang lebih kecil atau clamp/wrap rapi ke preset terdekat; default: clamp di ujung `0` dan `102_400` agar selaras dengan stepper `Workers`!).
- `pub fn format_speed_limit_label(kbps: u64) -> String` — `0` → `"Unlimited"`, kelipatan `1024` → `"{} MB/s"`, lainnya → `"{} KB/s"`.

### 4.4 Komponen Baru: `GamepadSettingsPanel` (`ui/src/gamepad_mode/settings_panel.rs`)
Entity terpisah khusus Gamepad Mode yang memakai `Arc<dyn LauncherBackend>`, `Entity<SessionEntity>`, `Entity<LibraryEntity>` (untuk meresolve `display_name` game pada daftar *Per-Game Prefix Data*), dan `LauncherSettingsState`.

#### Daftar Kategori & Baris Kontrol
1. **`General & UI` (`SettingsCategory::General`):**
   - `GamepadModeUi` (ToggleSwitch — langsung simpan `update_global_settings`)
   - `UiSoundEffects` (ToggleSwitch — langsung simpan `update_global_settings`)
   - `AccentTheme` (5 swatch `DesignTokens::PRESET_ACCENTS` — `←`/`→` langsung ubah global `DesignTokens`)
   - `AfterLaunch` (Segmented 3 opsi: `System Tray`, `Keep Open`, `Exit Launcher` — `←`/`→` langsung simpan)
   - `PopupNotif` (ToggleSwitch — langsung simpan `set_popup_notifications_enabled`)
2. **`Downloads` (`SettingsCategory::Downloads`):**
   - `DownloadWorkers` (Stepper `−` / `[N]` / `+`, rentang `1..=8` — `←`/`→` langsung simpan via `update_global_settings`)
   - `SpeedLimit` (Selector `‹` / `[Label]` / `›` — `←`/`→` langsung simpan via `update_global_settings`)
   - `AllowWhilePlaying` (ToggleSwitch — langsung simpan)
3. **`Paths & Storage` (`SettingsCategory::Storage`):**
   - `DefaultInstallDir` (Kartu menampilkan path saat ini + tombol `Browse` dengan `icons/folder.svg`; `A`/`Enter`/klik membuka folder picker native GPUI via `cx.prompt_for_paths`, lalu otomatis menyimpan patch ke backend via `build_file_paths_patch` bila user memilih folder)
   - `DefaultPrefixDir` (Sama seperti di atas untuk default prefix directory)
4. **`Dolphin Proton` (`SettingsCategory::Proton`):**
   - Kartu status read-only di atas (menampilkan versi terpasang / tersedia, badge status `Active` / `Update Available` / `Not Installed` / `Corrupted` / operasi berjalan + progress bar + lokasi folder).
   - Baris aksi di bawahnya (hanya baris yang aktif/relevan yang dimasukkan ke focus target):
     - `ProtonCheckUpdate` (bila `!op_active`)
     - `ProtonInstallOrUpdate` (bila `!proton_disabled`)
     - `ProtonRepair` (bila `!proton_disabled && show_repair`)
   - Catatan info singkat bila `running_state != RunningState::Idle` (*"Close the game to Install/Update/Repair."*).
5. **`Prefix Management` (`SettingsCategory::Prefixes`):**
   - **Shared Prefix Overview Card (Read-Only):** Untuk setiap prefix dengan `pfx.is_shared == true`, render kartu Overview berisi ikon `icons/layers.svg`, nama prefix (`SHARED`), badge jumlah game & total ukuran (`format_bytes_compact`), path folder, dan keterangan singkat — **tanpa tombol Delete full prefix**.
   - **Section `PER-GAME PREFIX DATA`:** Untuk setiap `install_id` di dalam `pfx.used_by_install_ids`, render baris dengan nama game (diambil dari `library.read(cx).installs` berdasarkan `install_id`, fallback ke `install_id`) + tombol `Delete Data` (`icons/trash.svg`, tone `Danger`). Jika belum ada game data, tampilkan empty-state singkat (*"No per-game prefix data recorded yet."*).
   - **Legacy / Non-Shared Prefixes (kondisional):** Jika di `session.prefixes` masih ada prefix dengan `!pfx.is_shared`, tampilkan section terpisah *Legacy Prefixes* dengan tombol `Delete` + konfirmasi inline.
   - **Konfirmasi Inline:** Saat tombol hapus diklik/dikonfirmasi, tampilkan banner konfirmasi di bagian bawah panel dengan 2 tombol sejajar (`Cancel` | `Yes, Delete Data` atau `Yes, Delete Prefix`) dan trap fokus D-Pad hanya pada 2 tombol tersebut.

### 4.5 Navigasi D-Pad / Keyboard 2-Zona (`Rail` ↔ `Content`)
State navigasi internal `GamepadSettingsPanel`:
- `active_category: SettingsCategory` (5 kategori berurutan)
- `active_zone: SettingsFocusZone` (`Rail` | `Content`)
- `focused_row: Option<GamepadSettingsRow>` (disimpan untuk kategori aktif)
- `confirm_choice_confirm: bool` (false = `Cancel`, true = `Confirm` saat banner konfirmasi aktif)
- `scroll_handle: ScrollHandle` + `focus_bounds: FocusBoundsMap<GamepadSettingsRow>` + `pending_scroll_to_focus: bool`

Aturan transisi input:
- **Saat Banner Konfirmasi Inline Aktif (`has_inline_confirmation() == true`):**
  - `Left` / `Right` → berpindah antara `Cancel` dan `Yes, Delete ...`
  - `Confirm` (`A` / `Enter`) → jalankan Cancel atau eksekusi hapus backend
  - `Back` (`B` / `Esc`) → batalkan konfirmasi & kembalikan fokus ke baris pemanggil
  - `Start` / `Tab` / `X` / `N` / `Y` / `D` → **diblokir** hingga konfirmasi diselesaikan.
- **Saat Fokus di Zona `Rail`:**
  - `Up` / `Down` → berpindah kategori (clamp `0..4`), langsung menampilkan isi kategori baru di panel kanan dan reset `scroll_handle` ke `0.0`.
  - `Right` atau `Confirm` (`A` / `Enter`) → masuk ke zona `Content` pada baris pertama (jika kategori punya baris fokus; jika kosong seperti *Prefix Management* kosong, tetap di `Rail`).
  - `Back` (`B` / `Esc`) → **tidak di-capture** oleh panel (`is_capturing_back() == false`), sehingga `GamepadUiController` langsung menutup `SettingsDrawer`!
- **Saat Fokus di Zona `Content`:**
  - `Up` / `Down` → berpindah baris kontrol dalam kategori aktif + auto-scroll lewat `scroll_rect_into_view` (`margin = 28.0`, snap puncak pada baris pertama & snap dasar pada baris terakhir).
  - `Left`:
    - Pada kontrol horizontal (`AccentTheme`, `AfterLaunch`, `DownloadWorkers`, `SpeedLimit`): geser nilai ke kiri (step/clamp) & langsung auto-save!
    - Pada kontrol non-horizontal (`Toggle`, `Path`, `Action`): langsung kembali ke zona `Rail` (pada kategori aktif).
  - `Right`:
    - Pada kontrol horizontal (`AccentTheme`, `AfterLaunch`, `DownloadWorkers`, `SpeedLimit`): geser nilai ke kanan (step/clamp) & langsung auto-save!
    - Pada kontrol non-horizontal: no-op (tetap di baris).
  - `Confirm` (`A` / `Enter`):
    - Pada `Toggle`: flip & auto-save.
    - Pada `Path`: buka folder picker native GPUI (`cx.prompt_for_paths`) & auto-save bila dipilih.
    - Pada `Action` (`Proton` / `Delete Data`): jalankan aksi atau buka banner konfirmasi inline.
    - Pada kontrol horizontal (`AccentTheme`, `AfterLaunch`, `DownloadWorkers`, `SpeedLimit`): maju 1 langkah (wrap untuk `AccentTheme`/`AfterLaunch`, step +1 wrap/clamp untuk `Workers`/`SpeedLimit`) agar tombol `A` tetap terasa responsif bila ditekan.
  - `Back` (`B` / `Esc`): kembali ke zona `Rail` (panel meng-capture `Back` via `is_capturing_back() == true`, sehingga `B`/`Esc` **tidak langsung menutup drawer** melainkan mundur 1 tingkat ke Rail — persis pola konsol PS5/SteamOS!).
  - `Start` / `Tab` / `X` / `N` / `Y` / `D`: **tetap bekerja langsung** menutup Settings Drawer atau beralih ke Downloads/Notifications Drawer!
- **Integrasi `GamepadUiController` & `GamepadShell`:**
  - `GamepadUiController::handle_command` di `SettingsDrawer` perlu membedakan dua guard:
    - `Back` dihormati oleh `panel.is_capturing_back()` (true saat konfirmasi inline aktif **atau** fokus di zona `Content` → delegasikan `Back` ke panel!).
    - `Submit` (`Start`), `CheckUpdate` (`Y`), `OpenSettings` (`X`) hanya diblokir oleh `panel.has_inline_confirmation()` (tidak diblokir saat sekadar berada di zona `Content`!).
  - Pada `render_settings_drawer` (`ui/src/gamepad_mode/drawers.rs`): hapus wrapper `.overflow_y_scroll()` luar di sheet Settings karena `GamepadSettingsPanel` mengelola tata letak 2-kolomnya sendiri (Rail kiri sticky penuh + hanya kolom konten kanan yang `.overflow_y_scroll().track_scroll(&self.scroll_handle)`!).
  - Saat `SettingsDrawer` dibuka kembali, fokus ditempatkan di `Rail` (pada `active_category` terakhir) sehingga `B`/`Esc` cepat menutup jika user cuma salah buka.

---

## 5. Yang Diserahkan ke Builder (*Left to the Builder*)

- Detail penamaan internal helper komponen baris (`render_setting_row`, warna badge status Proton saat `Checking`/`Downloading`/`Failed`).
- Penanganan pembaruan `sync_from_session` agar perubahan `GlobalSettings` dari sumber lain langsung tercermin di `GamepadSettingsPanel`.
- Cakupan unit test di `crates/launcher-settings`, `crates/gamepad-ui-ctrl`, `ui/src/gamepad_mode/settings_panel.rs`, serta integration test di `ui/tests/gamepad_mode_ui.rs`.
