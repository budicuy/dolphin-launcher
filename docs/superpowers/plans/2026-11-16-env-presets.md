# Implementation Plan: Preset Environment Variable per Game (`presets.json`)

**Goal:** Menambahkan fitur preset environment variable & launch arguments berbasis file `presets.json` terpisah (dengan `Universal Default` + preset bawaan *Wuthering Waves*, *Genshin*, *HSR*, *ZZZ*, *Endfield* + preset kustom), auto-apply dengan fallback manual saat import game, serta manajemen preset di tab `Launch` (`GameSettingsModal`).

**Architecture:**
- `shared/domain` (`std` only) mendefinisikan `EnvPreset`, `CreateInstallRequest.preset_id`, `BootstrapSnapshot.presets`, dan `BackendEvent::PresetsSynced`.
- `backend/api` menambahkan `save_env_preset` dan `delete_env_preset` pada trait `LauncherBackend`.
- `backend/linux` mengelola `$XDG_CONFIG_HOME/dolphin-launcher/presets.json` secara atomik via `LinuxPresetsStore`, melakukan auto-seeding preset bawaan + `universal-default`, serta menerapkan preset (manual atau deteksi `game_id` dengan fallback `universal-default`) saat `add_install`.
- `frontend/ui_shell` menyinkronkan `env_presets` ke `SessionState`, menambahkan pemilih preset manual pada `DownloadGameModal`, dan menambahkan panel kontrol preset pada tab `Launch` di `GameSettingsModal`.

---

### Task 1: Domain Models & Backend API (`shared/domain`, `backend/api`, `backend/mock`)

**Files:**
- Modify: `shared/domain/src/settings.rs`
- Modify: `shared/domain/src/library.rs`
- Modify: `shared/domain/src/events.rs`
- Modify: `backend/api/src/lib.rs`
- Modify: `backend/mock/src/lib.rs`
- Modify: `backend/mock/src/fixtures.rs`
- Test: `shared/domain/tests/domain_models.rs`, `backend/mock/tests/mock_scenarios.rs`

1. Tambahkan `EnvPreset` di `shared/domain/src/settings.rs`:
   - `id: String`, `name: String`, `game_id: Option<String>`, `description: String`, `env_vars: String`, `launch_args: String`, `builtin: bool`.
2. Tambahkan `pub preset_id: Option<String>` pada `CreateInstallRequest` (`shared/domain/src/library.rs`).
3. Tambahkan `pub presets: Vec<EnvPreset>` pada `BootstrapSnapshot` dan `PresetsSynced(Vec<EnvPreset>)` pada `BackendEvent` (`shared/domain/src/events.rs`).
4. Tambahkan `save_env_preset(&self, preset: EnvPreset)` dan `delete_env_preset(&self, preset_id: &str)` pada `LauncherBackend` (`backend/api/src/lib.rs`).
5. Implementasikan keduanya di `MockBackend` dan tambahkan unit test.

---

### Task 2: `LinuxPresetsStore` (`backend/linux/src/presets.rs`) & `LinuxBackend` Integration

**Files:**
- Create: `backend/linux/src/presets.rs`
- Modify: `backend/linux/src/lib.rs`
- Modify: `backend/linux/src/paths.rs` (tambah `presets_file(&self) -> PathBuf`)
- Test: `backend/linux/tests/linux_backend_e2e.rs`, `backend/linux/tests/store_and_prefix.rs`

1. Implementasikan `LinuxPresetsStore` untuk membaca & menulis atomik `presets.json` (+ `.bak` recovery).
2. Seed preset bawaan jika `presets.json` belum ada:
   - `universal-default` (`game_id: None`, `UMU_RUNTIME_UPDATE=0\nSTORE=none\nGAMEID=umu-default`)
   - `wuwa` (`game_id: Some("wuwa")`, `SteamDeck=1\nSteamOS=1\nGAMEID=umu-3513350\nSTORE=none`)
   - `genshin`, `hsr`, `zzz`, `endfield`.
3. Implementasikan `resolve_preset(game_id: &str, preset_id: Option<&str>) -> Option<&EnvPreset>`:
   - Jika `preset_id` dipilih manual -> cari berdasarkan `id`.
   - Jika `None` -> cari berdasarkan `game_id`, fallback ke `"universal-default"`.
4. Hubungkan `LinuxBackend::bootstrap`, `add_install`, `save_env_preset`, dan `delete_env_preset`.
5. Pastikan `launcher.rs` menyetel `GAMEID=umu-default`, `UMU_RUNTIME_UPDATE=0`, `STORE=none` sebelum `env_pairs` sehingga nilai dari preset/user selalu menang.

---

### Task 3: UI State & `DownloadGameModal` Preset Picker (`frontend/ui_shell`)

**Files:**
- Modify: `frontend/ui_shell/src/state/session.rs`
- Modify: `frontend/ui_shell/src/state/dispatcher.rs`
- Modify: `frontend/ui_shell/src/popups/download_game.rs`
- Modify: `frontend/ui_shell/src/popups/mod.rs`
- Test: `frontend/ui_shell/tests/popups_validation.rs`, `frontend/ui_shell/tests/store_and_assets.rs`

1. Simpan `pub env_presets: Vec<EnvPreset>` di `SessionState`, isi dari `BootstrapSnapshot.presets`, dan perbarui saat menerima `BackendEvent::PresetsSynced`.
2. Di `DownloadGameModal` (saat `existing_install == true`), tambahkan dropdown **Environment Preset**:
   - Item pertama: `Otomatis (Deteksi Game / Universal Default)` (`None`)
   - Diikuti semua `EnvPreset` dari `SessionState.env_presets` (memprioritaskan yang cocok dengan `game_id` + `universal-default` + preset lainnya/custom).
3. Kirim `preset_id` terpilih pada `CreateInstallRequest`.

---

### Task 4: `GameSettingsModal` Tab `Launch` Preset Manager & Verifikasi Workspace

**Files:**
- Modify: `frontend/ui_shell/src/popups/game_settings.rs`
- Verify: Full workspace `cargo test --workspace --all-features` & `cargo clippy --workspace --all-targets --all-features -- -D warnings`

1. Di `GameSettingsModal` tab `Launch`, tambahkan kontrol **Environment Preset**:
   - Dropdown pemilih preset (diurutkan: cocok dengan `game_id`, `Universal Default`, preset lain & custom).
   - Tombol **Terapkan Preset** untuk mengisi input `Environment Variables` & `Launch Arguments`.
   - Tombol **Simpan sebagai Preset** (menggunakan input nama preset singkat atau nama game + suffix custom) memanggil `backend.save_env_preset(...)`.
   - Tombol **Hapus Preset** (aktif untuk preset non-builtin) memanggil `backend.delete_env_preset(...)`.
   - Tombol **Buka `presets.json`** memanggil `backend.open_external(...)`.
2. Jalankan `timeout 240s cargo test --workspace --all-features` dan `timeout 180s cargo clippy --workspace --all-targets --all-features -- -D warnings` hingga seluruhnya lulus 0 warning.
