# Per-Game Shader Cache Implementation Plan

> **For agentic workers:** Mode eksekusi default adalah **Swarm-driven** (`gemini-4-hydrogen-low` untuk setiap worker implementer per wave + 1 verifier `gemini-4-neon-high` di akhir sesuai aturan *Integrasi Workflow Superpowers + Swarm*). Langkah-langkah memakai sintaks checkbox (`- [ ]`) untuk pelacakan.

**Goal:** Menambahkan pengaturan **Shader Cache** per-game (tab `Shader` di `GameSettingsModal`) yang seragam untuk NVIDIA, AMD, dan Intel dengan ukuran terpadu (`1, 2, 4, 8, 10, 100` GB, `u8`, default `2`), isolasi otomatis berbasis slug nama game, tampilan ukuran dinamis dalam MB, *Open Shader Folder*, *Clear Shader Cache* berkonfirmasi, serta menghapus hardcode global `__GL_SHADER_DISK_CACHE_SKIP_CLEANUP=1` di `dolphin-proton`.

**Architecture:** `dolphin-launcher` memegang penuh kebijakan per-game melalui `InstallSettings::shader_cache_size_gb: u8` dan helper murni `shader_cache_slug()` untuk mengisolasi cache ke `<shared_prefix>/shadercache/<slug>/{nvidia,mesa,dxvk,vkd3d}`, lalu menyuntikkan env var lintas vendor sebelum `env_vars` custom user saat launch. `LauncherBackend` menambah 3 operasi tipis (`get_shader_cache_info`, `open_shader_cache_dir`, `clear_shader_cache`), sedangkan `dolphin-proton` menghapus global `__GL_SHADER_DISK_CACHE_SKIP_CLEANUP=1`, menambah `DXVK_SHADER_CACHE_PATH` (fix DXVK 3.1.1) dan `MESA_SHADER_CACHE_DISABLE=false` sebagai fallback non-overwriting.

**Tech Stack:** Rust workspace (`dolphin-launcher` dengan GPUI, Tokio, Serde; `dolphin-proton` native runner).

**Spec:** `docs/superpowers/specs/2026-11-27-per-game-shader-cache-design.md`

## Global Constraints

- Tipe data batas ukuran shader cache adalah `u8` dengan nilai valid persis `[1, 2, 4, 8, 10, 100]` dan default `2` (`DEFAULT_SHADER_CACHE_SIZE_GB: u8 = 2`). Nilai di luar himpunan ini dinormalisasi aman ke `2`.
- Konversi GB ke byte untuk `__GL_SHADER_DISK_CACHE_SIZE` wajib memakai `u64::from(gb) * 1_073_741_824` (nol risiko overflow `u8`).
- `PersistedInstallSettings::shader_cache_size_gb` wajib memakai `#[serde(default = "default_shader_cache_size_gb")]` agar 100% kompatibel mundur dengan `config.json` lama.
- Isolasi folder shader cache wajib otomatis berdasarkan slug nama game (`[a-z0-9-]`, tanpa daftar game hardcode) di `<shared_prefix>/shadercache/<slug>/` dengan subfolder `nvidia`, `mesa`, `dxvk`, `vkd3d`.
- Override manual user di `inst.settings.env_vars` wajib selalu memiliki prioritas lebih tinggi daripada env var shader bawaan launcher maupun fallback `dolphin-proton`.
- Tidak ada toggle *Skip Shader Cache Cleanup* di UI maupun global `__GL_SHADER_DISK_CACHE_SKIP_CLEANUP=1` di `dolphin-proton`.
- Seluruh UI di `components/` dan `ui/` wajib memakai `DesignTokens` (`t.colors.*`, `t.scale.*`, `t.radius.*`, `t.typography.*`) — **nol** literal `hsla(`, `rgb(`, `rgba(`, atau `px(` di luar `components/src/tokens.rs`.
- Seluruh `Entity<SelectDropdown<u8>>` dan `Entity<TooltipWrapper>` di `GameSettingsModal` wajib dibuat sekali di `new()`, tidak pernah di dalam `render()`.
- Semua string UI, nama simbol kode, komentar kode, dan pesan commit ditulis dalam Bahasa Inggris yang bersih dan profesional.

## Review Focus

- `config.json` lama tanpa field `shader_cache_size_gb`, atau file yang diedit manual berisi nilai tidak valid (`0`, `50`, `255`): wajib deserialisasi tanpa error dan ternormalisasi ke `2` GB (diuji di Task 3).
- Nama game dengan karakter spesial, tanda baca, spasi ganda, huruf kapital campuran, karakter non-ASCII, atau percobaan path traversal (`"../evil"`, `"Honkai: Star Rail"`, `"   "`): `shader_cache_slug` wajib menghasilkan slug `[a-z0-9-]` yang aman dan fallback ke `game_id`/`install_id`/`"game"` tanpa pernah keluar dari `shadercache/` (diuji di Task 3).
- User mengisi override manual di `env_vars` (mis. `__GL_SHADER_DISK_CACHE_SIZE=8589934592` atau `MESA_SHADER_CACHE_MAX_SIZE=16G` atau `__GL_SHADER_DISK_CACHE_SKIP_CLEANUP=1`): nilai manual user wajib mengalahkan nilai otomatis tab Shader (diuji di Task 4).
- Menjalankan `clear_shader_cache` ketika game sedang aktif (`running_state != RunningState::Idle`): backend wajib menolak dengan `BackendError::Validation` dan membiarkan file shader di disk tetap utuh (diuji di Task 4).
- Dua instalasi berbeda yang kebetulan berbagi slug nama game yang sama lalu salah satunya di-uninstall atau dihapus data prefix-nya: folder `<shared_prefix>/shadercache/<slug>` wajib tetap dipertahankan selama instalasi kedua masih ada, dan baru dihapus jika tidak ada lagi instalasi yang memakai slug tersebut (diuji di Task 4).

---

## Struktur Wave & Kepemilikan File (Non-Overlapping)

- **Wave 1 (Paralel):** Task 1 (`dolphin-proton`), Task 2 (`dolphin-launcher/components`), Task 3 (`crates/domain`, `crates/storage`, `crates/wine-prefix/tests`, `crates/backend-api`).
- **Wave 2 (Paralel, setelah Wave 1):** Task 4 (`crates/backend-linux`), Task 5 (`crates/game-settings-ctrl`).
- **Wave 3 (setelah Wave 2):** Task 6 (`ui/` dan `ui/tests/`).

---

### Task 1: Bersihkan Global Skip-Cleanup & Perbaiki Env DXVK 3.1.1 di `dolphin-proton`

**Files:**
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-proton/src/runtime.rs:228-268` dan blok `#[cfg(test)]` di file yang sama
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-proton/src/main.rs:121-131`

**Interfaces:**
- Consumes: `STEAM_COMPAT_SHADER_PATH` dan env var shader opsional yang dikirim oleh `dolphin-launcher`
- Produces: Perilaku `build_runtime_env_with_sync` di `dolphin-proton` tanpa injeksi global `__GL_SHADER_DISK_CACHE_SKIP_CLEANUP=1`, dengan fallback `DXVK_SHADER_CACHE_PATH`, `DXVK_STATE_CACHE_PATH`, `VKD3D_SHADER_CACHE_PATH`, `__GL_SHADER_DISK_CACHE`, `__GL_SHADER_DISK_CACHE_PATH`, `MESA_SHADER_CACHE_DISABLE=false`, `MESA_SHADER_CACHE_DIR` yang non-overwriting.

- [ ] **Step 1: Tulis / perbarui unit test gagal di `/home/budicuy/Dokumen/PROJEK/dolphin-proton/src/runtime.rs`**

Tambahkan atau perbarui test di modul `tests` `src/runtime.rs`:
```rust
#[test]
fn shader_cache_defaults_support_dxvk3_and_do_not_force_nvidia_skip_cleanup() {
    // ... bangun layout dengan compat_data_dir = Some(PathBuf::from("/tmp/compat"))
    // dan host_env kosong, lalu panggil build_runtime_env_with_sync
    assert_eq!(rt.env.get("DXVK_SHADER_CACHE_PATH").map(String::as_str), Some("/tmp/compat/shadercache/dxvk"));
    assert_eq!(rt.env.get("DXVK_STATE_CACHE_PATH").map(String::as_str), Some("/tmp/compat/shadercache/dxvk"));
    assert_eq!(rt.env.get("VKD3D_SHADER_CACHE_PATH").map(String::as_str), Some("/tmp/compat/shadercache/vkd3d"));
    assert_eq!(rt.env.get("__GL_SHADER_DISK_CACHE").map(String::as_str), Some("1"));
    assert_eq!(rt.env.get("__GL_SHADER_DISK_CACHE_PATH").map(String::as_str), Some("/tmp/compat/shadercache/nvidia"));
    assert_eq!(rt.env.get("__GL_SHADER_DISK_CACHE_SKIP_CLEANUP"), None);
    assert_eq!(rt.env.get("MESA_SHADER_CACHE_DISABLE").map(String::as_str), Some("false"));
    assert_eq!(rt.env.get("MESA_SHADER_CACHE_DIR").map(String::as_str), Some("/tmp/compat/shadercache/mesa"));
}

#[test]
fn shader_cache_respects_launcher_provided_overrides() {
    // host_env menyediakan STEAM_COMPAT_SHADER_PATH=/tmp/per-game/wuthering-waves,
    // DXVK_SHADER_CACHE_PATH=/custom/dxvk, __GL_SHADER_DISK_CACHE_SIZE=4294967296,
    // MESA_SHADER_CACHE_MAX_SIZE=4G, MESA_SHADER_CACHE_DISABLE=true
    // Pastikan semua nilai dari host_env tetap utuh dan tidak ditimpa.
}
```
Perbarui juga assertion lama di `src/runtime.rs` bila ada test sebelumnya yang mengharapkan `__GL_SHADER_DISK_CACHE_SKIP_CLEANUP == Some("1")`.

- [ ] **Step 2: Jalankan test untuk verifikasi merah (FAIL)**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-proton && cargo test shader_cache`
Expected: FAIL karena `DXVK_SHADER_CACHE_PATH` belum diset dan `__GL_SHADER_DISK_CACHE_SKIP_CLEANUP` masih `"1"`.

- [ ] **Step 3: Implementasikan perubahan di `src/runtime.rs` dan `src/main.rs`**

1. Di `/home/budicuy/Dokumen/PROJEK/dolphin-proton/src/runtime.rs` (blok `if let Some(root) = shader_root`):
   - Hapus `env.entry("__GL_SHADER_DISK_CACHE_SKIP_CLEANUP".to_string()).or_insert_with(|| "1".to_string());`.
   - Tambahkan `env.entry("DXVK_SHADER_CACHE_PATH".to_string()).or_insert_with(|| root.join("dxvk").display().to_string());`.
   - Tambahkan `env.entry("MESA_SHADER_CACHE_DISABLE".to_string()).or_insert_with(|| "false".to_string());`.
2. Di `/home/budicuy/Dokumen/PROJEK/dolphin-proton/src/main.rs` (`ensure_prefix_ready`):
   - Tambahkan `"DXVK_SHADER_CACHE_PATH"` pada array key yang dibuat via `std::fs::create_dir_all`.

- [ ] **Step 4: Verifikasi lint & full test `dolphin-proton`**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-proton && cargo clippy --all-targets -- -D warnings && cargo test`
Expected: 0 warning, semua test PASS.

---

### Task 2: Tambah Token `tooltip_max_width` & Wrapping di `components`

**Files:**
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/components/src/tokens.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/components/src/tooltip.rs`

**Interfaces:**
- Consumes: `ScaleTokens` dan `TooltipWrapper` yang sudah ada di crate `dolphin-components`
- Produces:
  - `ScaleTokens::tooltip_max_width_px: f32` (default `280.0`)
  - `ScaleTokens::tooltip_max_width(&self) -> Pixels`
  - Bubble `TooltipWrapper` menerapkan `.max_w(t.scale.tooltip_max_width())` sehingga tooltip penjelasan beberapa kalimat di tab `Shader` otomatis wrap rapi.

- [ ] **Step 1: Tulis unit test gagal di `components/src/tokens.rs`**

Tambahkan test di modul `tests` `components/src/tokens.rs`:
```rust
#[test]
fn scale_tokens_exposes_tooltip_max_width() {
    let scale = ScaleTokens::default();
    assert_eq!(scale.tooltip_max_width_px, 280.0);
    assert_eq!(scale.tooltip_max_width(), gpui::px(280.0));
}
```

- [ ] **Step 2: Jalankan test untuk verifikasi merah (FAIL)**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && cargo test -p dolphin-components scale_tokens_exposes_tooltip_max_width`
Expected: FAIL karena field/method `tooltip_max_width` belum ada.

- [ ] **Step 3: Implementasikan token dan terapkan di `TooltipWrapper`**

1. Di `components/src/tokens.rs`: tambahkan `pub tooltip_max_width_px: f32` di `ScaleTokens`, inisialisasi `tooltip_max_width_px: 280.0` di `ScaleTokens::default()` (serta cek bila ada scaling density yang mengalikan field `ScaleTokens`), dan tambahkan method `pub fn tooltip_max_width(&self) -> Pixels { px(self.tooltip_max_width_px) }`.
2. Di `components/src/tooltip.rs` (`Render for TooltipWrapper`, pembuatan `bubble`): tambahkan `.max_w(t.scale.tooltip_max_width())` tanpa menggunakan literal `px(`.

- [ ] **Step 4: Verifikasi lint & test `dolphin-components`**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && cargo clippy -p dolphin-components --all-targets -- -D warnings && cargo test -p dolphin-components`
Expected: 0 warning, semua test PASS.

---

### Task 3: Model Domain, Slug Otomatis, Persistence `u8`, & Kontrak `LauncherBackend`

**Files:**
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/domain/src/settings.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/domain/src/navigation.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/domain/src/lib.rs` (pastikan semua tipe/helper baru di-re-export)
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/storage/src/store.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/wine-prefix/tests/prefix_ops.rs:135-185` (sesuaikan konstruktor `PersistedInstallSettings`)
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/backend-api/src/lib.rs`

**Interfaces:**
- Consumes: Tipe `InstallSettings`, `InstallSettingPatch`, `GameSettingTab`, `PersistedInstallSettings`, `LauncherBackend` yang sudah ada.
- Produces:
  - `dolphin_domain::DEFAULT_SHADER_CACHE_SIZE_GB: u8 = 2`
  - `dolphin_domain::SHADER_CACHE_SIZE_OPTIONS_GB: [u8; 6] = [1, 2, 4, 8, 10, 100]`
  - `dolphin_domain::normalize_shader_cache_size_gb(raw: u8) -> u8`
  - `dolphin_domain::shader_cache_size_bytes(size_gb: u8) -> u64`
  - `dolphin_domain::shader_cache_slug(display_name: &str, game_id: &str, install_id: &str) -> String`
  - `dolphin_domain::ShaderCacheInfo { pub path: String, pub size_bytes: u64, pub exists: bool }`
  - `InstallSettings::shader_cache_size_gb: u8` (dengan `Default::default().shader_cache_size_gb == 2`)
  - `InstallSettingPatch::shader_cache_size_gb: Option<u8>`
  - `GameSettingTab::Shader` (urutan: `Launch`, `Compat`, `Shader`, `Manage`, `Uninstall`)
  - `PersistedInstallSettings::shader_cache_size_gb: u8` (`#[serde(default = "default_shader_cache_size_gb")]`)
  - Method baru pada trait `LauncherBackend`:
    - `fn get_shader_cache_info(&self, install_id: &str) -> BackendFuture<Result<ShaderCacheInfo, BackendError>>;`
    - `fn open_shader_cache_dir(&self, install_id: &str) -> BackendFuture<Result<(), BackendError>>;`
    - `fn clear_shader_cache(&self, install_id: &str) -> BackendFuture<Result<ShaderCacheInfo, BackendError>>;`

- [ ] **Step 1: Tulis unit test gagal di `crates/domain` dan `crates/storage`**

1. Di `crates/domain/src/settings.rs` (`#[cfg(test)]`):
   - `shader_cache_size_normalization_and_bytes`: validasi semua opsi `[1, 2, 4, 8, 10, 100]` lolos, nilai invalid (`0`, `3`, `50`, `255`) fallback ke `2`, dan `shader_cache_size_bytes(2) == 2_147_483_648`, `shader_cache_size_bytes(100) == 107_374_182_400`, serta `InstallSettings::default().shader_cache_size_gb == 2`.
   - `shader_cache_slug_isolates_games_and_blocks_traversal` (**Review Focus #2**):
     - `shader_cache_slug("Genshin Impact", "genshin", "id1") == "genshin-impact"`
     - `shader_cache_slug("Wuthering Waves", "wuwa", "id2") == "wuthering-waves"`
     - `shader_cache_slug("Honkai: Star Rail", "hsr", "id3") == "honkai-star-rail"`
     - `shader_cache_slug("Zenless Zone Zero", "zzz", "id4") == "zenless-zone-zero"`
     - `shader_cache_slug("Arknights: Endfield (CBT)", "custom-1", "id5") == "arknights-endfield-cbt"`
     - `shader_cache_slug("../etc/passwd", "wuwa", "id6") == "etc-passwd"` (tidak mengandung `/` atau `..`)
     - `shader_cache_slug("   !!!   ", "my_game", "id7") == "my-game"`
     - `shader_cache_slug("", "", "") == "game"`
2. Di `crates/storage/src/store.rs` (`#[cfg(test)]`):
   - `legacy_persisted_install_settings_defaults_shader_cache_size_to_2gb` (**Review Focus #1**): deserialisasi JSON lama tanpa `shader_cache_size_gb` menghasilkan `2`, dan JSON manual dengan `"shader_cache_size_gb": 77` atau `0` menghasilkan `to_domain().shader_cache_size_gb == 2`, sedangkan `100` tetap `100`.

- [ ] **Step 2: Jalankan test untuk verifikasi merah (FAIL)**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && cargo test -p dolphin-domain -p dolphin-storage shader_cache`
Expected: FAIL karena simbol dan field baru belum didefinisikan.

- [ ] **Step 3: Implementasikan domain, storage, dan trait `LauncherBackend`**

1. `crates/domain/src/settings.rs`: tambahkan konstanta, `normalize_shader_cache_size_gb`, `shader_cache_size_bytes`, `shader_cache_slug`, `ShaderCacheInfo`, field `shader_cache_size_gb: u8` di `InstallSettings` (ganti `#[derive(Default)]` menjadi manual `impl Default` agar `shader_cache_size_gb: DEFAULT_SHADER_CACHE_SIZE_GB`), dan `shader_cache_size_gb: Option<u8>` di `InstallSettingPatch`.
2. `crates/domain/src/navigation.rs`: tambahkan `Shader` di `GameSettingTab` antara `Compat` dan `Manage`.
3. `crates/domain/src/lib.rs`: pastikan `ShaderCacheInfo`, `DEFAULT_SHADER_CACHE_SIZE_GB`, `SHADER_CACHE_SIZE_OPTIONS_GB`, `normalize_shader_cache_size_gb`, `shader_cache_size_bytes`, `shader_cache_slug` diekspor di root crate.
4. `crates/storage/src/store.rs`: tambahkan `#[serde(default = "default_shader_cache_size_gb")] pub shader_cache_size_gb: u8`, manual `impl Default` dengan nilai `2`, normalisasi di `to_domain`, salin di `from_domain`.
5. `crates/wine-prefix/tests/prefix_ops.rs`: tambahkan `..Default::default()` pada 3 literal `PersistedInstallSettings` di test agar tetap kompilasi bersih.
6. `crates/backend-api/src/lib.rs`: tambahkan 3 method `get_shader_cache_info`, `open_shader_cache_dir`, `clear_shader_cache` pada `LauncherBackend`.

- [ ] **Step 4: Verifikasi lint & test crate terdampak**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && cargo clippy -p dolphin-domain -p dolphin-storage -p dolphin-wine-prefix -p dolphin-backend-api --all-targets -- -D warnings && cargo test -p dolphin-domain -p dolphin-storage -p dolphin-wine-prefix -p dolphin-backend-api`
Expected: 0 warning, semua test PASS.

---

### Task 4: Backend Linux — Isolasi Env Cross-GPU, Info Ukuran Dinamis, Open/Clear, & Cleanup Uninstall

**Files:**
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/backend-linux/src/lib.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/backend-linux/src/ops/launch_ops.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/backend-linux/src/ops/runner_prefix_ops.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/backend-linux/src/ops/library_ops.rs`
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/backend-linux/tests/shader_cache_ops.rs`

**Interfaces:**
- Consumes: `DEFAULT_SHADER_CACHE_SIZE_GB`, `normalize_shader_cache_size_gb`, `shader_cache_size_bytes`, `shader_cache_slug`, `ShaderCacheInfo`, dan method `LauncherBackend` dari Task 3.
- Produces:
  - Helper publik/crate `build_shader_cache_env_vars(shader_dir: &Path, size_gb: u8) -> Vec<(&'static str, String)>` (atau `BTreeMap<String, String>`) yang dipakai oleh `launch_ops.rs` dan diuji langsung.
  - Implementasi penuh `LinuxBackend::{get_shader_cache_info, open_shader_cache_dir, clear_shader_cache}`.
  - Pembaruan `update_install_setting_impl`, `add_install_impl`, `remove_install_impl`, `delete_game_data_in_prefix_impl`.

- [ ] **Step 1: Tulis test gagal di `crates/backend-linux/tests/shader_cache_ops.rs` (dan unit test di `launch_ops.rs`)**

Sertakan minimal 5 test yang mengunci spec dan Review Focus:
1. `shader_cache_env_vars_cover_nvidia_amd_intel_dxvk3_and_vkd3d`:
   - Untuk `size_gb = 4` dan `shader_dir = "/pfx/SHARED/shadercache/wuthering-waves"`, memverifikasi semua 10 key:
     `STEAM_COMPAT_SHADER_PATH`, `__GL_SHADER_DISK_CACHE="1"`, `__GL_SHADER_DISK_CACHE_PATH=".../nvidia"`, `__GL_SHADER_DISK_CACHE_SIZE="4294967296"`, `MESA_SHADER_CACHE_DISABLE="false"`, `MESA_SHADER_CACHE_DIR=".../mesa"`, `MESA_SHADER_CACHE_MAX_SIZE="4G"`, `DXVK_SHADER_CACHE_PATH=".../dxvk"`, `DXVK_STATE_CACHE_PATH=".../dxvk"`, `VKD3D_SHADER_CACHE_PATH=".../vkd3d"`.
   - Memverifikasi `__GL_SHADER_DISK_CACHE_SKIP_CLEANUP` TIDAK diset secara otomatis.
   - Memverifikasi `size_gb = 100` menghasilkan `__GL_SHADER_DISK_CACHE_SIZE="107374182400"` dan `MESA_SHADER_CACHE_MAX_SIZE="100G"`.
2. `user_custom_env_vars_override_shader_defaults` (**Review Focus #3**):
   - Jika `inst.settings.env_vars` berisi `__GL_SHADER_DISK_CACHE_SIZE=8589934592 MESA_SHADER_CACHE_MAX_SIZE=16G`, nilai akhir pada `env_map` adalah milik user, bukan default tab Shader.
3. `get_shader_cache_info_and_clear_shader_cache_update_size_dynamically`:
   - Sebelum ada file: `exists == false, size_bytes == 0`.
   - Buat file dummy di `nvidia/`, `mesa/`, `dxvk/` dengan total ukuran diketahui (mis. 4096 bytes) → `get_shader_cache_info` mengembalikan `exists == true, size_bytes == 4096`.
   - Panggil `clear_shader_cache` → mengembalikan `exists == false, size_bytes == 0`, dan direktori sudah bersih dari disk.
4. `clear_shader_cache_rejected_while_game_running` (**Review Focus #4**):
   - Set/simulasikan status running aktif (atau panggil helper guard dengan `RunningState::Running`) → wajib menghasilkan `Err(BackendError::Validation(_))` dan file di disk tetap utuh.
5. `uninstall_and_delete_game_data_clean_shader_only_when_slug_unshared` (**Review Focus #5**):
   - Tambah 2 instalasi dengan `display_name` sama (`"Wuthering Waves"`) dan buat file shader di `SHARED/shadercache/wuthering-waves/nvidia/test.bin`.
   - `remove_install` instalasi pertama → folder `shadercache/wuthering-waves` **masih ada**.
   - `remove_install` instalasi kedua → folder `shadercache/wuthering-waves` **terhapus**.
   - Uji juga `delete_game_data_in_prefix` pada instalasi tunggal → folder `shadercache/<slug>` ikut terhapus.

- [ ] **Step 2: Jalankan test untuk verifikasi merah (FAIL)**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && cargo test -p dolphin-backend-linux shader_cache`
Expected: FAIL (belum terimplementasi).

- [ ] **Step 3: Implementasikan backend ops di `crates/backend-linux`**

1. Buat helper resolusi path terpusat (mis. di `runner_prefix_ops.rs` atau `crates/backend-linux/src/lib.rs`):
   - `resolve_shader_cache_root(dirs, default_prefix_dir) -> PathBuf` (`shared_prefix_path(&base).join("shadercache")`).
   - `resolve_install_shader_cache_dir(dirs, default_prefix_dir, inst) -> PathBuf` (`root.join(shader_cache_slug(&inst.display_name, &inst.game_id, &inst.id))`).
   - `is_safe_shader_subdir(shader_root: &Path, target: &Path) -> bool` (memastikan `target.parent() == Some(shader_root)` dan `is_safe_user_subdir_for_removal(target)`).
2. Di `crates/backend-linux/src/ops/launch_ops.rs`:
   - Tambahkan fungsi helper `pub fn apply_shader_cache_env_vars(env_map: &mut BTreeMap<String, String>, shader_dir: &Path, size_gb: u8)` dan panggil **sebelum** `parse_env_vars(&inst.settings.env_vars)?`.
3. Di `crates/backend-linux/src/ops/runner_prefix_ops.rs` & `lib.rs`:
   - Implementasikan `get_shader_cache_info_impl` (menghitung ukuran via `spawn_blocking(move || calculate_dir_size_bytes(&dir))`).
   - Implementasikan `open_shader_cache_dir_impl` (validasi aman, `create_dir_all`, lalu spawn `xdg-open`).
   - Implementasikan `clear_shader_cache_impl` (guard `RunningState::Idle`, validasi `is_safe_shader_subdir`, hapus via `spawn_blocking`, kembalikan `ShaderCacheInfo { path, size_bytes: 0, exists: false }`, emit info toast).
   - Di `delete_game_data_in_prefix_impl`: cek apakah masih ada instalasi lain selain `install_id` dengan slug sama; jika tidak ada dan `target_prefix.join("shadercache").join(slug)` ada & aman, hapus direktori tersebut.
4. Di `crates/backend-linux/src/ops/library_ops.rs`:
   - `update_install_setting_impl`: terapkan `if let Some(gb) = patch.shader_cache_size_gb { inst.settings.shader_cache_size_gb = normalize_shader_cache_size_gb(gb); }`.
   - `add_install_impl`: isi `shader_cache_size_gb: DEFAULT_SHADER_CACHE_SIZE_GB` pada konstruktor `PersistedInstallSettings`.
   - `remove_install_impl`: setelah `guard.installs.remove(pos)`, cek `!guard.installs.iter().any(|other| shader_cache_slug(&other.display_name, &other.game_id, &other.id) == target_slug)`; jika unik, hapus `shared_prefix.join("shadercache").join(&target_slug)` secara aman.

- [ ] **Step 4: Verifikasi lint & test `dolphin-backend-linux`**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && cargo clippy -p dolphin-backend-linux --all-targets -- -D warnings && cargo test -p dolphin-backend-linux`
Expected: 0 warning, semua test PASS.

---

### Task 5: Headless Controller 5 Tab, Format MB Dinamis, & State Shader di `crates/game-settings-ctrl`

**Files:**
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/crates/game-settings-ctrl/src/lib.rs`

**Interfaces:**
- Consumes: `GameSettingTab::Shader`, `ShaderCacheInfo`, `DEFAULT_SHADER_CACHE_SIZE_GB`, `SHADER_CACHE_SIZE_OPTIONS_GB`, `normalize_shader_cache_size_gb`, `InstallSettings::shader_cache_size_gb`, `InstallSettingPatch::shader_cache_size_gb` dari Task 3.
- Produces:
  - `pub const GAME_SETTING_TABS: [GameSettingTab; 5]` = `[Launch, Compat, Shader, Manage, Uninstall]`
  - `game_setting_tab_label(GameSettingTab::Shader) -> "Shader"`
  - `pub fn format_shader_cache_size_mb(size_bytes: u64) -> String` (format `"{:.1} MB"` berbasis `1_048_576.0`)
  - `pub fn shader_cache_size_option_label(size_gb: u8) -> &'static str` (`"1 GB"`, `"2 GB (Default)"`, `"4 GB"`, `"8 GB"`, `"10 GB"`, `"100 GB"`)
  - `pub fn shader_cache_size_index(size_gb: u8) -> usize`
  - `build_install_setting_patch(..., shader_cache_size_gb: u8) -> InstallSettingPatch` (menjaga agar Save footer tidak menimpa pilihan shader)
  - Field & method `GameSettingsController`:
    - `pub active_shader_cache_size_gb: u8`
    - `pub shader_cache_info: Option<ShaderCacheInfo>`
    - `pub is_loading_shader_info: bool`
    - `pub is_clearing_shader_cache: bool`
    - `pub shader_info_error: Option<String>`
    - `pub shader_info_generation: u64`
    - `pub pending_shader_clear: bool`
    - `pub fn begin_shader_info_load(&mut self) -> u64`
    - `pub fn apply_shader_info(&mut self, generation: u64, target_install_id: &str, result: Result<ShaderCacheInfo, String>) -> bool`
    - `pub fn request_clear_shader_cache(&mut self)`
    - `pub fn cancel_clear_shader_cache(&mut self)`
    - `pub fn take_clear_shader_cache_confirmation(&mut self) -> bool`

- [ ] **Step 1: Tulis unit test gagal di `crates/game-settings-ctrl/src/lib.rs`**

Tambahkan/perbarui test:
1. Perbarui test tab count/wrapping untuk 5 tab (`Launch -> Compat -> Shader -> Manage -> Uninstall -> Launch`).
2. `format_shader_cache_size_mb_formats_dynamically`:
   - `format_shader_cache_size_mb(0) == "0.0 MB"`
   - `format_shader_cache_size_mb(1_048_576) == "1.0 MB"`
   - `format_shader_cache_size_mb(406_218_342) == "387.4 MB"`
   - `format_shader_cache_size_mb(1_309_253_632) == "1248.6 MB"`
3. `shader_cache_size_labels_and_indices`:
   - Opsi `2` berlabel `"2 GB (Default)"` di indeks `1`, opsi `100` berlabel `"100 GB"` di indeks `5`, nilai invalid fallback ke indeks `1`.
4. `shader_info_generation_guard_ignores_stale_results_and_handles_clear_confirm`:
   - Panggil `begin_sync_for_install("wuwa", GameSettingTab::Shader, [], false)`, `gen1 = ctrl.begin_shader_info_load()`, lalu `gen2 = ctrl.begin_shader_info_load()`.
   - `apply_shader_info(gen1, "wuwa", Ok(...))` mengembalikan `false`.
   - `apply_shader_info(gen2, "wuwa", Ok(info))` mengembalikan `true` dan menyimpan `shader_cache_info`.
   - `request_clear_shader_cache()` → `pending_shader_clear == true`; `cancel_clear_shader_cache()` → `false`; `request` + `take_clear_shader_cache_confirmation()` → `true` lalu `pending_shader_clear == false`.
5. `build_and_apply_patch_preserves_shader_cache_size_gb`: pastikan `build_install_setting_patch(..., 100)` dan `apply_install_setting_patch` menyimpan `100` (dan menormalisasi nilai invalid ke `2`).

- [ ] **Step 2: Jalankan test untuk verifikasi merah (FAIL)**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && cargo test -p dolphin-game-settings-ctrl`
Expected: FAIL (simbol dan varian baru belum diimplementasi).

- [ ] **Step 3: Implementasikan perubahan di `crates/game-settings-ctrl/src/lib.rs`**

Perbarui seluruh konstanta, helper, `default_install_settings`, `build_install_setting_patch`, `apply_install_setting_patch`, dan `GameSettingsController` (termasuk reset state shader saat `begin_sync_for_install`).

- [ ] **Step 4: Verifikasi lint & test `dolphin-game-settings-ctrl`**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && cargo clippy -p dolphin-game-settings-ctrl --all-targets -- -D warnings && cargo test -p dolphin-game-settings-ctrl`
Expected: 0 warning, semua test PASS.

---

### Task 6: Tab `Shader` di `GameSettingsModal`, Tooltips `(i)`, Dialog Konfirmasi, & Headless GPUI Tests

**Files:**
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/ui/tests/common/mod.rs`
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/ui/src/popups/game_settings/tabs/shader_tab.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/ui/src/popups/game_settings/tabs/mod.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/ui/src/popups/game_settings/mod.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/ui/src/popups/game_settings/actions.rs`
- Modify: `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/ui/tests/reactive_gpui.rs`

**Interfaces:**
- Consumes:
  - `TooltipWrapper` dengan `tooltip_max_width` dari Task 2
  - `ShaderCacheInfo`, `SHADER_CACHE_SIZE_OPTIONS_GB`, `DEFAULT_SHADER_CACHE_SIZE_GB`, `GameSettingTab::Shader`, `LauncherBackend::{get_shader_cache_info, open_shader_cache_dir, clear_shader_cache}` dari Task 3
  - `GAME_SETTING_TABS`, `format_shader_cache_size_mb`, `shader_cache_size_option_label`, `shader_cache_size_index`, dan state/method `GameSettingsController` dari Task 5
- Produces:
  - Tab `Shader` lengkap di `GameSettingsModal` dengan:
    - Overview card di bagian atas
    - Dropdown `SelectDropdown<u8>` auto-save (`1 GB`, `2 GB (Default)`, `4 GB`, `8 GB`, `10 GB`, `100 GB`) + `(i)` `TooltipWrapper`
    - Tampilan ukuran dinamis dalam **MB** + path folder + `(i)` `TooltipWrapper`
    - Tombol **Open Shader Folder** + `(i)` `TooltipWrapper`
    - Tombol **Clear Shader Cache** (`ButtonTone::Danger`) + `(i)` `TooltipWrapper` + overlay dialog konfirmasi peringatan kompilasi shader ulang
    - Navigasi keyboard (`Tab`, `Left/Right`, `Escape`) dan gamepad penuh (`LB/RB`, D-pad, `Confirm`, `Back`)
  - Aksesors pengujian di `GameSettingsModal` bila diperlukan oleh headless GPUI test (`shader_cache_size_dropdown()`, `shader_cache_info()`, `is_pending_shader_clear()`).

- [ ] **Step 1: Perbarui `StubBackend` di `ui/tests/common/mod.rs` dan tulis headless GPUI test gagal di `ui/tests/reactive_gpui.rs`**

1. Di `ui/tests/common/mod.rs`, tambahkan state `Mutex<ShaderCacheInfo>` (default `size_bytes = 406_218_342` ≈ `387.4 MB`, `exists = true`) dan counter `shader_open_calls`, `shader_clear_calls` pada `StubBackend` serta implementasikan `get_shader_cache_info`, `open_shader_cache_dir`, `clear_shader_cache` (meng-nol-kan `size_bytes = 0, exists = false` saat clear).
2. Di `ui/tests/reactive_gpui.rs`, tambahkan headless test:
   - `game_settings_shader_tab_loads_size_autosaves_dropdown_and_confirms_clear`:
     - Buka `GameSettingsModal` via `sync_for_install(&id, GameSettingTab::Shader, cx)` → tunggu background task selesai → verifikasi ukuran dinamis terbaca (`387.4 MB`).
     - Pilih ukuran `100` GB → verifikasi `library.settings[id].shader_cache_size_gb == 100` dan `StubBackend` menerima `update_install_setting` dengan `shader_cache_size_gb: Some(100)`.
     - Panggil `request_clear_shader_cache(cx)` → verifikasi `is_pending_shader_clear() == true` dan `shader_clear_calls == 0`.
     - Panggil `cancel_clear_shader_cache(cx)` → verifikasi `is_pending_shader_clear() == false` dan `shader_clear_calls == 0`.
     - Panggil `request_clear_shader_cache(cx)` lalu `confirm_clear_shader_cache(cx)` → tunggu async selesai → verifikasi `shader_clear_calls == 1` dan `shader_cache_info` ter-refresh ke `size_bytes == 0` (`0.0 MB`).

- [ ] **Step 2: Jalankan test untuk verifikasi merah (FAIL)**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && cargo test -p dolphin-ui --test reactive_gpui game_settings_shader_tab`
Expected: FAIL (belum terimplementasi).

- [ ] **Step 3: Implementasikan `shader_tab.rs`, wiring `GameSettingsModal`, actions, dan dialog konfirmasi**

1. Di `ui/src/popups/game_settings/mod.rs`:
   - Ubah `tab_focus_handles: [FocusHandle; 5]`.
   - Tambahkan focus handle & entity yang dibuat **sekali di `new()`** (JANGAN di `render()`):
     - `shader_cache_size_dropdown: Entity<SelectDropdown<u8>>` dengan items `SHADER_CACHE_SIZE_OPTIONS_GB.to_vec()`, label `|&gb| SharedString::from(shader_cache_size_option_label(gb))`, dan `on_select` memanggil `modal.select_shader_cache_size(*gb, cx)`.
     - 4 `Entity<TooltipWrapper>` untuk ikon `(i)` (`shader_size_tooltip`, `shader_usage_tooltip`, `shader_open_tooltip`, `shader_clear_tooltip`), masing-masing membungkus badge `(i)` melingkar bergaya design system (`t.colors.bg_surface_elevated`, `t.colors.border_subtle`, `t.colors.text_secondary`, `t.radius.full`, `t.scale.icon_sm()`).
     - Focus handle: `shader_open_folder_focus`, `shader_clear_cache_focus`.
   - Tambahkan varian `SettingsFocusTarget::{ShaderSizeDropdown, ShaderOpenFolder, ShaderClearCache}`.
   - Pada `sync_for_install`: sinkronkan `active_shader_cache_size_gb`, panggil `shader_cache_size_dropdown.update(cx, |dd, cx| dd.set_selected_index(Some(shader_cache_size_index(gb)), cx))`, dan panggil `self.refresh_shader_cache_info(cx)`.
   - Saat berpindah ke `GameSettingTab::Shader` (klik tab, keyboard, atau gamepad), panggil `self.refresh_shader_cache_info(cx)` agar ukuran MB selalu segar.
   - Di `render()`:
     - Render `GameSettingTab::Shader => self.render_shader_tab(&t, window, cx)`.
     - Tambahkan handler `Escape` untuk `this.ctrl.pending_shader_clear` sebelum `close(cx)`.
     - Tambahkan overlay dialog konfirmasi ketika `self.ctrl.pending_shader_clear` aktif: judul `"Clear Shader Cache?"`, pesan menyebut nama game + ukuran MB dinamis + peringatan eksplisit bahwa game akan mengkompilasi ulang shader dari awal pada peluncuran berikutnya (loading awal lebih lama dan berpotensi stutter singkat), dengan tombol `Cancel` dan `Clear Shader Cache` (`ButtonTone::Danger`).
   - Perbarui unit test 4-tab lama di `mod.rs` agar cocok dengan 5 tab.
2. Di `ui/src/popups/game_settings/tabs/shader_tab.rs` & `tabs/mod.rs`:
   - Implementasikan `render_shader_tab(&self, t: &DesignTokens, window: &mut Window, cx: &mut Context<Self>)`:
     - **Overview Card** di paling atas (`bg_surface`, border `info` / `border_subtle`, badge info `info_soft` + teks penjelasan shader cache lintas NVIDIA, AMD, dan Intel + isolasi otomatis per game).
     - **Section `STORAGE & LIMIT`**:
       - Baris **Shader Cache Size Limit** + `self.shader_size_tooltip.clone()` + `self.shader_cache_size_dropdown.clone()`.
       - Baris **Current Cache Usage** + `self.shader_usage_tooltip.clone()` + teks ukuran MB dinamis (`format_shader_cache_size_mb` / `"Calculating..."` / pesan error jika gagal) + subtitle path folder cache (dipersingkat `~/` bila diawali `$HOME` atau path asli).
     - **Section `ACTIONS`**:
       - Tombol **Open Shader Folder** + `self.shader_open_tooltip.clone()`.
       - Tombol **Clear Shader Cache** (`ButtonTone::Danger`, disabled saat `is_clearing_shader_cache` atau game sedang berjalan) + `self.shader_clear_tooltip.clone()`.
3. Di `ui/src/popups/game_settings/actions.rs`:
   - Perbarui `save_settings` untuk menyertakan `self.ctrl.active_shader_cache_size_gb` ke `build_install_setting_patch`.
   - Tambahkan `select_shader_cache_size(&mut self, size_gb: u8, cx: &mut Context<Self>)` (optimistic update + `update_install_setting` + rollback dropdown & state jika error).
   - Tambahkan `refresh_shader_cache_info(&mut self, cx: &mut Context<Self>)` dengan guard `shader_info_generation`.
   - Tambahkan `open_shader_cache_folder(&mut self, cx: &mut Context<Self>)`.
   - Tambahkan `request_clear_shader_cache`, `cancel_clear_shader_cache`, `confirm_clear_shader_cache`.
   - Perbarui `has_confirmation_overlay`, `focus_targets_for_active_tab`, `handle_gamepad_command`, dan `activate_gamepad_target` untuk tab `Shader` + overlay `pending_shader_clear` (termasuk navigasi dropdown via gamepad `Confirm` / `Left`/`Right` memilih opsi dropdown atau toggle open).

- [ ] **Step 4: Verifikasi lint, seluruh workspace test, & audit design tokens**

Run:
```bash
cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher && \
  cargo clippy --workspace --all-targets -- -D warnings && \
  cargo test --workspace && \
  ! rg -n '\b(hsla|rgb|rgba|px)\(' components/src/ ui/src/ -g '!components/src/tokens.rs'
```
Expected: 0 clippy warning, seluruh workspace test PASS, dan 0 pelanggaran raw token (`hsla`/`rgb`/`rgba`/`px`) di luar `components/src/tokens.rs`.

---

## Verifikasi Akhir, Build Release, & Instalasi Lokal (Pasca Verifier `gemini-4-neon-high`)

Setelah verifier `gemini-4-neon-high` menyelesaikan audit *spec compliance* + *code quality* (`superpowers:requesting-code-review`) dan verifikasi penuh (`superpowers:verification-before-completion`) tanpa temuan `Critical`/`Important`:
1. Build release & install `dolphin-proton` ke `/home/budicuy/.local/share/dolphin-launcher/runners/Dolphin-Proton/current`, lalu verifikasi `proton doctor` 100% `[OK]`.
2. Build release `dolphin-launcher` (`cargo build --release`) dan install binary ke `/usr/local/bin/dolphin-launcher`.
3. Commit lokal di kedua repo (tanpa `git push` kecuali diminta user).
