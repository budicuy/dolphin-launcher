# Desain Penghapusan Simulasi Mock, Workflow `cargo run` / `cargo fresh` dengan Hot Reload, dan Test Idiomatik per Crate

**Tanggal:** 2026-11-19
**Status:** Menunggu Persetujuan

## 1. Tujuan & Alasan
Proyek saat ini masih membawa infrastruktur simulasi *mock* (`backend/mock`, fitur `dev-mock`, `MockScenarioPreset`, `BackendError::MockFailure`, skrip `dev.sh`). Karena pengembangan kini berfokus penuh pada backend Linux nyata (`LinuxBackend`), kode simulasi *mock* beserta skrip pembungkusnya menjadi kode warisan yang tidak terpakai.

Perubahan ini bertujuan untuk:
1. Menghapus seluruh simulasi *mock* dan `./dev.sh`.
2. Menggantikan workflow pengembangan dengan command Cargo murni: `cargo run` dan `cargo fresh` (didukung alias `.cargo/config.toml`), di mana eksekusi debug `cargo run` / `cargo fresh` otomatis menjalankan *hot reload* (*rebuild & restart* saat file berubah) lewat library `notify`.
3. Mempertahankan praktik terbaik Rust (*best practice*): unit test privat (`#[cfg(test)]`) tetap berada di `src/` masing-masing modul, dan integration test tetap modular di `tests/` masing-masing crate (`cargo test -p <crate>` tetap menguji kontrak crate tersebut secara mandiri), dengan mengganti ketergantungan `MockBackend` di `frontend/ui_shell/tests/` menjadi *stub* ringan non-simulasi (`tests/common/mod.rs`).

## 2. Non-Tujuan & Batasan (Anti-Goals)
- **Tidak memusatkan file test lintas crate ke satu folder root:** Struktur unit test di `src/` (`#[cfg(test)]`) dan integration test di `<crate>/tests/` tetap dipertahankan agar isolasi dependensi dan kontrak per crate tetap bersih.
- **Tidak mengubah perilaku download/launch/proton di `LinuxBackend`:** HTTP test server lokal (`start_mock_server`) di dalam `backend/linux/tests/` adalah fixture jaringan standar untuk E2E (bukan `MockBackend` simulasi launcher) dan tetap dipertahankan.
- **Tidak membuat binary release ikut menonton perubahan file:** Supervisor *hot reload* dikompilasi hanya di bawah `#[cfg(debug_assertions)]` dan nonaktif jika dijalankan di luar workspace sumber atau dengan `--no-watch` / `DOLPHIN_NO_WATCH=1`.
- **Tidak menghapus data file game saat `--fresh`:** Logika reset `--fresh` menjaga paritas penuh dengan `dev.sh --fresh` sebelumnya — hanya menghapus state/config/runner/prefix/cache/log XDG & SteamRT milik launcher.

## 3. Pendekatan yang Dipilih & Alternatif
1. **Perintah Cargo & Hot Reload (`cargo run` + `cargo fresh` tanpa `dev.sh`)**:
   - **Dipilih:** Menambahkan `.cargo/config.toml` dengan `[alias] fresh = "run -- --fresh"`, memindahkan reset `--fresh` ke modul Rust (`frontend/app/src/fresh.rs`), memindahkan *file-watcher + rebuild + restart* ke supervisor debug (`#[cfg(debug_assertions)]` di `frontend/app/src/watch.rs`) berbasis crate **`notify`** (`inotify` kernel event-driven), dan menghapus `./dev.sh`.
   - **Alasan:** `cargo 1.100.0` menolak flag tak dikenal pada `cargo run --fresh` secara langsung dan `[alias]` tidak bisa menimpa subcommand bawaan `run`. Menggunakan `notify` di build debug binary memberi deteksi instan (0% CPU polling saat idle) tanpa butuh CLI watcher eksternal (`watchexec`/`cargo-watch`), sekaligus aman terhadap tipe generik GPUI dibanding *live-reload* `cdylib` (`hot-lib-reloader`).
   - **Alternatif yang ditolak:** Mempertahankan `dev.sh` khusus watcher (ditolak sesuai permintaan migrasi murni ke Cargo), polling `mtime` manual (kalah efisien dibanding `notify`/`inotify`), atau *live-reload* `cdylib` (rawan UB pada GPUI & `rust-embed`).
2. **Pembersihan Mock & Test Idiomatik Rust**:
   - **Dipilih:** Menghapus crate `backend/mock`, `MockScenarioPreset`, `BackendError::MockFailure`, fitur `dev-mock`, flag `--mock-preset` & `--real`, serta `SessionState::active_preset`, lalu menambahkan modul helper test ringan `frontend/ui_shell/tests/common/mod.rs` (`StubBackend` in-memory non-simulasi) untuk 4 test GPUI yang sebelumnya memakai `MockBackend`.
   - **Alasan:** Menjaga best practice Rust (`src/` untuk unit test, `<crate>/tests/` untuk integration test), memastikan `cargo test -p <crate>` tetap mandiri, dan benar-benar bebas dari crate/konsep simulasi `MockBackend`.
   - **Alternatif yang ditolak:** Memindah semua integration test ke `/test` root workspace (ditolak agar batas dependensi antar crate dan idiom Cargo tetap bersih).

## 4. Rancangan Teknis

### 4.1. Pembersihan Simulasi Mock Total
Perubahan pembersihan lintas workspace:
- **Hapus direktori:** `backend/mock/` secara penuh.
- **Root [Cargo.toml](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/Cargo.toml):**
  - Hapus `"backend/mock"` dari `[workspace.members]` dan `dolphin-backend-mock` dari `[workspace.dependencies]`.
  - Tambahkan `notify` pada `[workspace.dependencies]` (untuk supervisor debug `frontend/app`).
- **`shared/domain`:**
  - Di [events.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/shared/domain/src/events.rs): hapus `MockScenarioPreset` dan varian `BackendError::MockFailure(String)` (beserta match arm di `Display`).
  - Perbarui [domain_models.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/shared/domain/tests/domain_models.rs) menghapus assertion `MockScenarioPreset` dan `BackendError::MockFailure`.
- **`frontend/ui_shell`:**
  - Di [Cargo.toml](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/Cargo.toml): hapus `[dev-dependencies]` `dolphin-backend-mock`.
  - Di [session.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/state/session.rs): hapus field `active_preset: MockScenarioPreset` dan method `set_preset(...)` beserta import `MockScenarioPreset`.
- **`frontend/app`:**
  - Di [Cargo.toml](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/app/Cargo.toml): hapus bagian `[features]` (`default = []`, `dev-mock = ...`), hapus `dolphin-backend-mock` opsional, dan tambahkan dependency `notify`.
  - Di [cli.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/app/src/cli.rs):
    - Hapus `mock_preset`, `--mock-preset`, `parse_mock_preset`, `next_mock_preset`, dan `--real`.
    - Tambahkan flag `--fresh` (reset state launcher sebelum boot) dan `--no-watch` (menonaktifkan supervisor hot reload di build debug).
    - Perbarui `HELP_TEXT` mencerminkan opsi nyata (`--install <ID>`, `--fresh`, `--no-watch`, `-h, --help`).
  - Di [lib.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/app/src/lib.rs):
    - Hapus parameter `preset: MockScenarioPreset` dari `hydrate_session_state`, `hydrate_store_states`, `hydrate_stores_from_snapshot`, serta pembacaan `session.read(cx).active_preset` di `spawn_bootstrap_sync`.
  - Di [main.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/app/src/main.rs):
    - Hapus `LaunchBackendMode`, `parse_cli_mode`, blok `#[cfg(feature = "dev-mock")]`, shortcut `Ctrl+Shift+B` (*preset cycling*), serta `next_mock_preset`.
    - Gunakan `LinuxBackend::new()` dengan label `"LinuxBackend"` sebagai satu-satunya jalur backend.
- **File root:**
  - Hapus [dev.sh](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/dev.sh).
  - Perbarui [README.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/README.md) dan [AGENTS.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/AGENTS.md) bila merujuk `./dev.sh`, `--mock-preset`, `--features dev-mock`, atau `backend/mock`.

### 4.2. Workflow Cargo (`cargo run`, `cargo fresh`) & Hot Reload Supervisor (`notify`)
- **[.cargo/config.toml](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/.cargo/config.toml):**
  ```toml
  [alias]
  fresh = "run -- --fresh"
  ```
- **Reset `--fresh` (`frontend/app/src/fresh.rs`):**
  - Menyediakan fungsi publik `reset_launcher_state()` yang menghapus jalur XDG/UMU secara aman tanpa menyentuh folder game user:
    - `$XDG_CONFIG_HOME/dolphin-launcher` (fallback `~/.config/dolphin-launcher`)
    - `$XDG_DATA_HOME/dolphin-launcher/{runners,prefixes,runtime,active-session.json}` (fallback `~/.local/share/...`)
    - `$XDG_DATA_HOME/umu/{steamrt3,steamrt4}` (fallback `~/.local/share/umu/...`)
    - `$XDG_CACHE_HOME/dolphin-launcher` (fallback `~/.cache/dolphin-launcher`)
    - `$XDG_STATE_HOME/dolphin-launcher` (fallback `~/.local/state/dolphin-launcher`)
  - Dipanggil tepat **satu kali** saat awal eksekusi (bukan pada restart akibat perubahan kode).
- **Supervisor Hot Reload (`frontend/app/src/watch.rs`, aktif hanya di `#[cfg(debug_assertions)]`):**
  - Kondisi aktif: build debug, tidak ada `--no-watch`, `DOLPHIN_NO_WATCH != "1"`, command bukan `--help`/`-h`, dan root workspace (`Cargo.toml` + `frontend/app/Cargo.toml`) ditemukan dari working directory saat ini (atau fallback `CARGO_MANIFEST_DIR`).
  - Alur eksekusi di `main()`:
    1. Parse argumen (`--help` langsung cetak usage dan keluar tanpa watch; `--fresh` dicatat).
    2. Bila mode supervisor aktif:
       - Jika `--fresh` diberikan, jalankan `reset_launcher_state()` sekali sekarang, lalu teruskan argumen tanpa `--fresh` + `--no-watch` + env `DOLPHIN_NO_WATCH=1` ke proses anak agar auto-restart berikutnya tidak menghapus state ulang.
       - Spawn proses anak menggunakan `std::env::current_exe()` (dengan `DOLPHIN_NO_WATCH=1`).
       - Pantau perubahan file secara event-driven menggunakan **`notify`** (`RecommendedWatcher` / `inotify`) pada direktori `frontend`, `backend`, `shared`, `assets`, dan file `Cargo.toml` khusus ekstensi `.rs`, `.toml`, `.svg`, `.webp`, `.ttf`, `.png`, `.jpg` (mengabaikan `target/`, `.git/`, dan `*/tests/`).
       - Gunakan **trailing debounce (~350ms)** sebelum memicu `cargo build -p dolphin-launcher`.
       - **Tetap aman saat editan belum selesai / gagal compile:** Jika `cargo build` gagal, proses anak yang sedang berjalan tetap dibiarkan hidup sampai user melakukan save berikutnya yang valid.
       - **Antrean `pending_rebuild`:** Jika file berubah lagi saat `cargo build` sedang berjalan, jalankan satu rebuild tambahan setelah build berjalan selesai agar editan terbaru tidak terlewat.
       - Jika `cargo build` sukses (`exit 0`): hentikan proses anak lama secara bersih (`kill` + `wait`) dan spawn ulang binary debug terbaru.
       - Jika proses anak keluar sendiri (user menutup jendela aplikasi) sementara tidak ada rebuild yang memicu restart, supervisor keluar dengan exit code proses anak.
       - Pastikan *drop guard* pada `Child` membersihkan proses anak apabila supervisor dihentikan.
    3. Bila bukan mode supervisor (`--release`, `--no-watch`, atau `DOLPHIN_NO_WATCH=1`):
       - Jika `--fresh` diberikan, jalankan `reset_launcher_state()`.
       - Jalankan `gpui_platform::application()...` dengan `LinuxBackend::new()`.

### 4.3. Pembaruan Test di `src/` & `tests/` per Crate
- **`frontend/ui_shell/tests/common/mod.rs`:**
  - Implementasi `StubBackend` minimal trait `LauncherBackend` memakai `Mutex<StubState>` + broadcast `async_channel` (tanpa thread ticker simulasi, tanpa preset skenario).
  - Menggantikan `MockBackend` pada 4 test GPUI (`popups_validation.rs`, `island_panels.rs`, `reactive_gpui.rs`, `notification_island.rs`), dan memperbarui label `"MockBackend"` di `logger_and_profile.rs` menjadi `"LinuxBackend"`.
- **`frontend/app/tests/cli_and_startup.rs`:**
  - Hapus seluruh test `--mock-preset` & `MockScenarioPreset`; ganti dengan unit test `--fresh`, `--no-watch`, dan penolakan flag warisan `--mock-preset` / `--real` sebagai error unknown flag, serta perbarui pemanggilan `hydrate_store_states` tanpa `preset`.
- **Unit test di `src/`:**
  - Tambah unit test `#[cfg(test)]` di `frontend/app/src/watch.rs` (filter path/ekstensi & deteksi workspace root) dan `frontend/app/src/fresh.rs` (verifikasi pembersihan state launcher pada folder sementara `tempfile::tempdir()` tanpa menyentuh home user nyata).

## 5. Bagian yang Diserahkan ke Implementer / Rencana
- Pemilihan versi `notify` yang kompatibel dengan Rust/edition workspace saat ini.
- Penentuan daftar minimal helper di `frontend/ui_shell/tests/common/mod.rs` sesuai kebutuhan 4 file test GPUI yang ada.

## 6. Verifikasi & Kriteria Selesai
- Tidak ada sisa referensi `MockBackend`, `dolphin-backend-mock`, `MockScenarioPreset`, `BackendError::MockFailure`, `dev-mock`, `--mock-preset`, atau `./dev.sh` pada kode produksi maupun test.
- File `./dev.sh` dan folder `backend/mock` sudah terhapus.
- `cargo clippy --workspace --all-targets -- -D warnings` lolos tanpa warning.
- `cargo test --workspace` lolos seluruh unit test `src/` dan integration test di semua crate (`shared/domain`, `backend/api`, `backend/linux`, `frontend/ui_kit`, `frontend/ui_shell`, `frontend/app`) dengan exit code 0 dan 0 kegagalan.
- Smoke check CLI: `cargo run -- --help` dan `cargo fresh -- --help` keluar bersih dengan usage terbaru.
