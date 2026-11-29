# Desain Fitur: Pengaturan Shader Cache Per-Game (`Shader` Tab)

Tanggal: 2026-11-27
Repo terdampak:
- `dolphin-launcher` (`/home/budicuy/Dokumen/PROJEK/dolphin-launcher`)
- `dolphin-proton` (`/home/budicuy/Dokumen/PROJEK/dolphin-proton`)

## 1. Tujuan & Ringkasan

Menambahkan pengaturan **Shader Cache** per-game di `GameSettingsModal` dengan pendekatan lintas vendor GPU (**NVIDIA**, **AMD**, dan **Intel**) yang seragam, terisolasi otomatis berdasarkan nama game, dan tidak memerlukan registrasi manual saat game baru ditambahkan di masa depan.

Perubahan inti:
1. Menghapus perilaku global `__GL_SHADER_DISK_CACHE_SKIP_CLEANUP=1` yang sebelumnya di-hardcode di `dolphin-proton/src/runtime.rs`, dan memindahkan seluruh kontrol ukuran shader cache ke pengaturan per-game di `dolphin-launcher`.
2. Mengisolasi folder shader cache per game secara otomatis ke `<shared_prefix>/shadercache/<game-slug>/` berdasarkan slug nama game (mis. `genshin-impact`, `wuthering-waves`, `honkai-star-rail`, `zenless-zone-zero`, serta game katalog atau kustom baru mana pun tanpa konfigurasi tambahan).
3. Menyediakan 1 dropdown terpadu **Shader Cache Size Limit** (`1 GB`, `2 GB (Default)`, `4 GB`, `8 GB`, `10 GB`, `100 GB`) bertipe `u8` tanpa toggle *skip cleanup* terpisah — opsi `100 GB` berfungsi sebagai mode kuota besar yang identik di NVIDIA, AMD, dan Intel.
4. Menambahkan tab baru **`Shader`** di `GameSettingsModal` lengkap dengan kartu **Overview** di bagian atas, ikon tooltip `(i)` di setiap pengaturan/aksi, informasi ukuran shader cache aktual secara dinamis dalam satuan **MB**, tombol **Open Shader Folder**, serta tombol **Clear Shader Cache** dengan dialog konfirmasi wajib yang memperingatkan bahwa game akan mengkompilasi ulang shader dari awal.
5. Memperbaiki env var **DXVK 3.1.1** (`DXVK_SHADER_CACHE_PATH`) agar cache DXVK 3.x ikut tersimpan rapi di subfolder `dxvk/` per game.
6. Membersihkan folder shader cache game secara otomatis saat uninstall game atau hapus data game di prefix (dengan guard agar aman jika ada instalasi lain yang memakai slug nama game yang sama).

---

## 2. Model Domain & Penyimpanan (`dolphin-domain`, `dolphin-storage`)

### 2.1 Konstanta & Helper di `crates/domain/src/settings.rs`

- `pub const DEFAULT_SHADER_CACHE_SIZE_GB: u8 = 2;`
- `pub const SHADER_CACHE_SIZE_OPTIONS_GB: [u8; 6] = [1, 2, 4, 8, 10, 100];`
- `pub fn normalize_shader_cache_size_gb(raw: u8) -> u8`:
  - Jika `SHADER_CACHE_SIZE_OPTIONS_GB.contains(&raw)` → kembalikan `raw`.
  - Selain itu → fallback ke `DEFAULT_SHADER_CACHE_SIZE_GB` (`2`).
- `pub fn shader_cache_size_bytes(size_gb: u8) -> u64`:
  - Menghitung `u64::from(normalize_shader_cache_size_gb(size_gb)) * 1_073_741_824` (konversi aman ke `u64` tanpa risiko overflow `u8`).
- `pub fn shader_cache_slug(display_name: &str, game_id: &str, install_id: &str) -> String`:
  - Menormalisasi `display_name` ke ASCII lowercase kebab-case (`[a-z0-9-]`), menggabungkan deretan karakter non-alfanumerik menjadi satu `-`, dan memotong `-` di awal/akhir.
  - Fallback berurutan jika hasil kosong: `slugify(game_id)` → `slugify(install_id)` → `"game"`.
  - Contoh hasil otomatis:
    - `"Genshin Impact"` → `"genshin-impact"`
    - `"Wuthering Waves"` → `"wuthering-waves"`
    - `"Honkai: Star Rail"` → `"honkai-star-rail"`
    - `"Zenless Zone Zero"` → `"zenless-zone-zero"`
    - Game katalog/kustom baru apa pun (mis. `"Arknights: Endfield"`) → `"arknights-endfield"` secara otomatis tanpa daftar manual.
  - Dijamin bebas path traversal (hanya karakter `[a-z0-9-]`, tidak mungkin `"."`, `".."`, `/`, atau `\`).

### 2.2 Tipe Baru & Pembaruan Struct

- `crates/domain/src/settings.rs`:
  - `InstallSettings` menambah field `pub shader_cache_size_gb: u8` (pada `Default`, implementasi manual memastikan nilai default `DEFAULT_SHADER_CACHE_SIZE_GB` = `2`).
  - `InstallSettingPatch` menambah `pub shader_cache_size_gb: Option<u8>`.
  - Struct baru:
    ```rust
    #[derive(Debug, Clone, PartialEq, Eq, Default)]
    pub struct ShaderCacheInfo {
        pub path: String,
        pub size_bytes: u64,
        pub exists: bool,
    }
    ```
- `crates/domain/src/navigation.rs`:
  - `GameSettingTab` menambah varian `Shader` di antara `Compat` dan `Manage`:
    `Launch`, `Compat`, `Shader`, `Manage`, `Uninstall`.
- `crates/storage/src/store.rs`:
  - `PersistedInstallSettings` menambah:
    ```rust
    #[serde(default = "default_shader_cache_size_gb")]
    pub shader_cache_size_gb: u8,
    ```
    dengan `fn default_shader_cache_size_gb() -> u8 { DEFAULT_SHADER_CACHE_SIZE_GB }` (kompatibel 100% dengan `config.json` lama yang belum memiliki field ini).
  - `PersistedInstallSettings::Default` juga mengisi `shader_cache_size_gb: DEFAULT_SHADER_CACHE_SIZE_GB`.
  - `to_domain()` menormalisasi nilai via `normalize_shader_cache_size_gb(self.shader_cache_size_gb)`.

---

## 3. Isolasi Path, Env Var Lintas GPU & Sinkronisasi `dolphin-proton`

### 3.1 Struktur Direktori Shader Cache

Untuk setiap instalasi game, path dasar dihitung di backend dari prefix aktif:
```text
<shared_prefix>/shadercache/<game-slug>/
├── nvidia/   # NVIDIA OpenGL & Vulkan shader disk cache
├── mesa/     # AMD (RADV) & Intel (ANV) Mesa shader cache
├── dxvk/     # DXVK 3.x (DXVK_SHADER_CACHE_PATH) & fallback DXVK 2.x
└── vkd3d/    # VKD3D-Proton DX12 shader cache
```

### 3.2 Injeksi Env Var di `dolphin-launcher` (`launch_ops.rs` & `game-launcher`)

- `LaunchPlan` (`crates/game-launcher/src/lib.rs`) menambah field `pub shader_cache_dir: PathBuf`.
- Pada `crates/backend-linux/src/ops/launch_ops.rs`, sebelum menerapkan `inst.settings.env_vars` (agar override manual user di tab Launch selalu memiliki prioritas tertinggi), launcher menyuntikkan env var berikut:
  - `STEAM_COMPAT_SHADER_PATH` = `<shader_dir>`
  - **NVIDIA:**
    - `__GL_SHADER_DISK_CACHE` = `"1"`
    - `__GL_SHADER_DISK_CACHE_PATH` = `<shader_dir>/nvidia`
    - `__GL_SHADER_DISK_CACHE_SIZE` = `<shader_cache_size_bytes(size_gb)>` (contoh: `2147483648` untuk 2 GB, `107374182400` untuk 100 GB)
  - **AMD & Intel (Mesa RADV / ANV):**
    - `MESA_SHADER_CACHE_DISABLE` = `"false"`
    - `MESA_SHADER_CACHE_DIR` = `<shader_dir>/mesa`
    - `MESA_SHADER_CACHE_MAX_SIZE` = `format!("{size_gb}G")` (contoh: `"2G"`, `"100G"`)
  - **DXVK 3.1.1 & VKD3D-Proton:**
    - `DXVK_SHADER_CACHE_PATH` = `<shader_dir>/dxvk`
    - `DXVK_STATE_CACHE_PATH` = `<shader_dir>/dxvk`
    - `VKD3D_SHADER_CACHE_PATH` = `<shader_dir>/vkd3d`
- Pada `crates/game-launcher/src/lib.rs`, `STEAM_COMPAT_SHADER_PATH` diset dari `&plan.shader_cache_dir` (fallback ke `compat_data_path.join("shadercache")` jika kosong) **sebelum** loop `plan.env_pairs`, sehingga tidak menimpa override manual user.

### 3.3 Pembaruan `dolphin-proton` (`src/runtime.rs` & `src/main.rs`)

- **Hapus** injeksi global `__GL_SHADER_DISK_CACHE_SKIP_CLEANUP=1` dari `src/runtime.rs`.
- Pertahankan `.entry(...).or_insert_with(...)` agar `dolphin-proton` tetap bekerja aman saat dijalankan standalone di luar launcher, dan tetap menghormati seluruh env var dari `dolphin-launcher`:
  - Tambahkan `DXVK_SHADER_CACHE_PATH` (`<root>/dxvk`) selain `DXVK_STATE_CACHE_PATH`.
  - Tambahkan `MESA_SHADER_CACHE_DISABLE` (`"false"`) selain `MESA_SHADER_CACHE_DIR`.
- Pada `src/main.rs` (`ensure_prefix_ready`), tambahkan `"DXVK_SHADER_CACHE_PATH"` ke daftar direktori yang otomatis dibuat dengan `create_dir_all`.

---

## 4. Kontrak Backend (`dolphin-backend-api`, `dolphin-backend-linux`)

Tambahkan 3 method pada trait `LauncherBackend` (`crates/backend-api/src/lib.rs`), diimplementasikan oleh `LinuxBackend` (`crates/backend-linux`) dan `StubBackend` (`ui/tests/common/mod.rs`):

1. `fn get_shader_cache_info(&self, install_id: &str) -> BackendFuture<Result<ShaderCacheInfo, BackendError>>`
   - Mencari instalasi `install_id`, menyelesaikan path `<shared_prefix>/shadercache/<slug>`.
   - Menghitung total ukuran folder rekursif (`calculate_dir_size_bytes`) di dalam `tokio::task::spawn_blocking` agar tidak memblokir runtime async/UI.
   - Jika folder belum ada, mengembalikan `ShaderCacheInfo { path, size_bytes: 0, exists: false }`.

2. `fn open_shader_cache_dir(&self, install_id: &str) -> BackendFuture<Result<(), BackendError>>`
   - Menyelesaikan `<shared_prefix>/shadercache/<slug>`, memvalidasi path berada di dalam `<shared_prefix>/shadercache`, membuat direktori jika belum ada (`std::fs::create_dir_all`), lalu membukanya via `xdg-open`.

3. `fn clear_shader_cache(&self, install_id: &str) -> BackendFuture<Result<ShaderCacheInfo, BackendError>>`
   - **Guard proses aktif:** menolak dengan `BackendError::Validation("Cannot clear shader cache while a game is running")` jika `running_state != RunningState::Idle`.
   - **Guard keamanan path:** memverifikasi slug valid dan path target berada tepat di bawah `<shared_prefix>/shadercache/` serta lulus `is_safe_user_subdir_for_removal`.
   - Menghapus folder `<shared_prefix>/shadercache/<slug>` melalui `spawn_blocking` (jika ada), lalu mengembalikan `ShaderCacheInfo { path, size_bytes: 0, exists: false }`.

### Pembaruan Operasi Existing di `backend-linux`

- `update_install_setting_impl`: menerapkan `patch.shader_cache_size_gb` setelah dinormalisasi dengan `normalize_shader_cache_size_gb`.
- `remove_install_impl`: saat uninstall game, jika tidak ada instalasi lain yang tersisa dengan slug shader yang sama, hapus `<shared_prefix>/shadercache/<slug>` secara aman (best-effort setelah validasi path).
- `delete_game_data_in_prefix_impl`: ikut menghapus `<target_prefix>/shadercache/<slug>` jika tidak ada instalasi lain dengan slug shader yang sama.

---

## 5. Kontroler & Antarmuka Pengguna (`dolphin-game-settings-ctrl`, `dolphin-components`, `dolphin-ui`)

### 5.1 Pembaruan `components` (Design System Compliant)

- `components/src/tokens.rs`: tambahkan `tooltip_max_width_px: f32` (`280.0`) beserta accessor `pub fn tooltip_max_width(&self) -> Pixels` di `ScaleTokens`.
- `components/src/tooltip.rs`: terapkan `.max_w(t.scale.tooltip_max_width())` pada bubble tooltip agar penjelasan beberapa kalimat membungkus (*wrap*) rapi dan tidak melebar keluar jendela.
- Seluruh UI baru **wajib** memakai `DesignTokens` (`t.colors.*`, `t.scale.*`, `t.radius.*`, `t.typography.*`) — nol literal `hsla(`, `rgb(`, `rgba(`, atau `px(` di luar `tokens.rs`.

### 5.2 Pembaruan `crates/game-settings-ctrl`

- `GAME_SETTING_TABS: [GameSettingTab; 5]` = `[Launch, Compat, Shader, Manage, Uninstall]`.
- `game_setting_tab_label(GameSettingTab::Shader) => "Shader"`.
- `format_shader_cache_size_mb(size_bytes: u64) -> String`:
  - Mengembalikan format ukuran dinamis dalam **MB** (basis MiB `1_048_576.0`), mis. `0.0 MB`, `387.4 MB`, `1248.6 MB`.
- `shader_cache_size_option_label(size_gb: u8) -> &'static str`:
  - `"1 GB"`, `"2 GB (Default)"`, `"4 GB"`, `"8 GB"`, `"10 GB"`, `"100 GB"`.
- `GameSettingsController` menambah state headless:
  - `active_shader_cache_size_gb: u8`
  - `shader_cache_info: Option<ShaderCacheInfo>`
  - `is_loading_shader_info: bool`
  - `is_clearing_shader_cache: bool`
  - `shader_info_error: Option<String>`
  - `shader_info_generation: u64` (mencegah hasil async lama menimpa game yang baru dibuka)
  - `pending_shader_clear: bool`
- Method baru: `begin_shader_info_load()`, `apply_shader_info(generation, target_install_id, res)`, `request_clear_shader_cache()`, `cancel_clear_shader_cache()`, `take_clear_shader_cache_confirmation()`.
- `build_install_setting_patch` dan `apply_install_setting_patch` ikut membawa `shader_cache_size_gb` agar klik tombol **Save Settings** di footer tidak pernah menimpa nilai dropdown shader.

### 5.3 Tab `Shader` di `ui/src/popups/game_settings/`

File baru: `ui/src/popups/game_settings/tabs/shader_tab.rs`, ditambah wiring di `mod.rs`, `actions.rs`, dan `tabs/mod.rs`.

> **Catatan GPUI Entity Lifecycle:** `shader_cache_size_dropdown: Entity<SelectDropdown<u8>>` dan keempat `Entity<TooltipWrapper>` untuk ikon `(i)` (`shader_size_tooltip`, `shader_usage_tooltip`, `shader_open_tooltip`, `shader_clear_tooltip`) **wajib** dibuat sekali di `GameSettingsModal::new()` dan disimpan sebagai field struct (jangan pernah memanggil `cx.new(...)` di dalam `render()`).

1. **Overview Card (bagian atas tab):**
   - Kartu informasi (`bg_surface` + aksen `info_soft` / `info`) yang menjelaskan fungsi shader cache, isolasi otomatis per game, dan dukungan otomatis untuk GPU NVIDIA, AMD, dan Intel.
2. **Bagian `STORAGE & LIMIT`:**
   - **Shader Cache Size Limit** + ikon **`(i)`** (`TooltipWrapper`) + `SelectDropdown<u8>` (`[1, 2, 4, 8, 10, 100]`):
     - Tooltip `(i)`: menjelaskan batas maksimal kapasitas disk shader cache untuk game ini (berlaku untuk NVIDIA dan AMD/Intel Mesa), serta bahwa opsi `100 GB` secara praktis menonaktifkan pembersihan otomatis.
     - Memilih item langsung **auto-save** via `update_install_setting` (dengan rollback + toast error bila gagal, dan toast sukses singkat).
   - **Current Cache Usage** + ikon **`(i)`** (`TooltipWrapper`) + nilai dinamis dalam **MB** (mis. `387.4 MB`, atau `"Calculating..."` saat memuat) + subtitle path folder terisolasi:
     - Tooltip `(i)`: menjelaskan bahwa angka ini adalah total ukuran aktual shader cache game di disk (gabungan NVIDIA, Mesa, DXVK, dan VKD3D).
     - Dimuat ulang otomatis saat `sync_for_install`, saat tab `Shader` dibuka, dan segera setelah *Clear Shader Cache* selesai.
3. **Bagian `ACTIONS`:**
   - **Open Shader Folder** + ikon **`(i)`** (`TooltipWrapper`): memanggil `backend.open_shader_cache_dir(install_id)`.
   - **Clear Shader Cache** (tombol destructive `ButtonTone::Danger`) + ikon **`(i)`** (`TooltipWrapper`):
     - Nonaktif sementara saat sedang memuat/menghapus atau saat game sedang berjalan.
     - Mengklik tombol membuka **dialog konfirmasi overlay** (seragam dengan `pending_pack_removal` & `pending_quality_download`):
       - Judul: `"Clear Shader Cache?"`
       - Pesan peringatan eksplisit: menyebutkan nama game, ukuran cache saat ini (dalam MB), dan memperingatkan bahwa menghapus shader cache akan membuat game **mengkompilasi ulang shader dari awal** pada peluncuran berikutnya (loading awal lebih lama dan berpotensi stutter sementara).
       - Tombol: `Cancel` dan `Clear Shader Cache` (`ButtonTone::Danger`).
4. **Dukungan Keyboard & Gamepad:**
   - `tab_focus_handles: [FocusHandle; 5]`, `SettingsFocusTarget` menambah `ShaderSizeDropdown`, `ShaderOpenFolder`, `ShaderClearCache`, `ShaderClearConfirmCancel`, `ShaderClearConfirmProceed`.
   - `Escape` dan gamepad `Back` membatalkan dialog konfirmasi `pending_shader_clear` terlebih dahulu sebelum menutup modal.

---

## 6. Rencana Verifikasi

1. **Unit & Integration Tests (`dolphin-launcher`):**
   - `crates/domain`: slugifikasi berbagai nama game (katalog & kustom, simbol khusus, karakter non-ASCII, fallback kosong, proteksi traversal), normalisasi ukuran `u8` (`1, 2, 4, 8, 10, 100`, invalid → `2`), konversi bytes (`u64`).
   - `crates/storage`: backward-compatibility deserialisasi `config.json` lama tanpa `shader_cache_size_gb` → default `2`, round-trip `u8`.
   - `crates/game-settings-ctrl`: 5 tab, format MB dinamis (`0.0 MB`, `1.5 MB`, `387.4 MB`), state generasi async shader info, konfirmasi clear.
   - `crates/backend-linux`: injeksi env var NVIDIA/AMD/Intel/DXVK/VKD3D di `launch_ops`, prioritas override user `env_vars`, `get_shader_cache_info`, `clear_shader_cache` (sukses + ditolak saat game berjalan), pembersihan shader saat uninstall / delete game data (termasuk guard multi-install slug sama).
   - `ui` headless GPUI tests: tab `Shader` aktif, dropdown auto-save, dialog konfirmasi clear + cancel/confirm + refresh ke `0.0 MB`.
2. **Unit Tests (`dolphin-proton`):**
   - Verifikasi `__GL_SHADER_DISK_CACHE_SKIP_CLEANUP` **tidak** di-inject secara global.
   - Verifikasi `DXVK_SHADER_CACHE_PATH` & `MESA_SHADER_CACHE_DISABLE` diset dan menghormati override dari launcher.
3. **Quality & Audit Gates:**
   - `cargo clippy --workspace --all-targets -- -D warnings` dan `cargo test --workspace` di kedua repo.
   - Audit token design system: nol `hsla(`, `rgb(`, `rgba(`, atau `px(` di luar `components/src/tokens.rs`.
   - Build release dan instalasi lokal `dolphin-proton` + `dolphin-launcher`.
