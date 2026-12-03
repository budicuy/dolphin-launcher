# Rencana Perbaikan (Revisi 2): Realtime Live API Game Updates, Penghapusan Folder `manifests/`, & Strategi Unit Test

**Tanggal:** 2026-12-04  
**Branch / Worktree:** `fix/realtime-game-updates` (`.worktrees/fix-realtime-game-updates`)  
**Status:** Siap Eksekusi (Revisi mencakup peta dependensi, audit startup/pre-launch, dan matriks unit test)

---

## 1. Latar Belakang & Akar Masalah (Lintas Semua Game)

Saat pengguna menekan **Check Update** pada halaman detail game (atau ketika game merilis patch baru di server resmi), tombol **Update** gagal muncul dan versi terbaru tidak terdeteksi secara *realtime*. Investigasi menyeluruh dari lapisan UI hingga CDN menemukan **6 akar masalah**:

1. **Stale `details.latest_version` menutupi data baru (`app-state` & `home-stage`):**
   - Saat bootstrap (`crates/backend-linux/src/ops/library_ops.rs`), map `latest_versions` masih kosong sehingga `details_map[id].latest_version` diisi fallback `Some(installed_version)`.
   - Ketika `BackendEvent::LibrarySynced(cards)` diterima, `LibraryState::update_installs` (`crates/app-state/src/library.rs`) hanya menimpa `self.installs` tanpa menyinkronkan `self.details`.
   - Di `crates/home-stage/src/overlays.rs:344` dan `ui/src/home_stage/home_overlays.rs:340`, `details.latest_version` diprioritaskan di atas `card.latest_version`, sehingga versi baru di `card` terabaikan dan tombol tetap **`Play`**.
2. **Backend hanya meng-emit `InstallSelected` untuk `selected_install_id` (`backend-linux`):**
   - Pada `GameAction::CheckUpdate` (`launch_ops.rs:170-180`) dan background startup refresh (`library_ops.rs:297-306`), backend hanya meng-emit `InstallSelected` untuk `guard.selected_install_id`, bukan `InstallDetailsUpdated` untuk `install_id` yang dicek.
3. **Race Condition di UI Desktop (`ui/src/home_stage/home_overlays.rs:753-786`):**
   - `start_check_update` langsung membaca `this.library.read(cx).installs` segera setelah `trigger_game_action(...).await` return `Ok(())`, sebelum `spawn_event_dispatcher` selesai menerapkan `LibrarySynced`. Akibatnya overlay **"Up to Date"** palsu muncul menutupi tombol.
4. **Ketergantungan Folder `manifests/` & Versi Statis (`manifests/` & `game-manifest`):**
   - File JSON di `manifests/` memuat `"version"` statis (misalnya `wuwa.json` mengunci `3.8.0` dan `packs` statis) sehingga `resolve_kuro_latest_version` hanya melakukan `HTTP HEAD` dan tidak pernah menanyakan versi *live* ke API resmi Kuro.
5. **Startup Auto-Check Lemah & Tidak Ada Periodic Refresh (`library_ops.rs` & `launch_ops.rs`):**
   - Startup check memakai timeout ketat **5 detik** untuk 8 request paralel, menelan error diam-diam (`if let Ok(...)`), hanya berjalan 1x saat startup tanpa *periodic check*, dan tidak me-rescan versi lokal di disk (`config.ini` / deteksi lokal).
   - `GameAction::Launch` (klik Play) sengaja non-blocking (hanya membaca cache in-memory `inner.latest_versions`).
   - Toggle `auto_check_updates` di Settings hanya mengatur *self-updater* aplikasi launcher, bukan game.
6. **Tidak Ada Anti-Cache HTTP & Overhead Request CDN (`game-cdn`):**
   - Request metadata/versi di `http.rs`, `sophon.rs`, `kuro.rs`, dan `perfectworld.rs` belum mengirim header `Cache-Control: no-cache, no-store, max-age=0` dan `Pragma: no-cache`.
   - HoYoverse Sophon memanggil `resolve_sophon_preflight` (2 request berurutan: `getGameBranches` -> `getBuild`) hanya untuk mengecek versi, padahal `branch.tag` sudah ada di `getGameBranches`.

---

## 2. Peta Keterhubungan & 4 Guardrail Anti-Regresi

Agar pengeditan tidak merusak fitur maupun test yang sudah ada, 4 batasan berikut **wajib** dijaga:

| Guardrail | Kode Terkait | Aturan Aman |
|---|---|---|
| **G1. Quality Packs WuWa (`SD`/`HD`/`UHD`)** | `crates/game-cdn/src/kuro.rs:219,402,505,598`, `crates/backend-linux/tests/linux_backend_e2e.rs:1578`, `crates/game-cdn/tests/kuro_resolver.rs:435-870` | **Jangan** mengosongkan `pack_index_urls` WuWa atau menghapus jalur multi-pack. Untuk versi live WuWa, isi `secondary_endpoint_url` dengan URL dinamis Kuro `index.json` (`https://prod-alicdn-gamestarter.kurogame.com/launcher/game/G153/50004_obOHXFrFanqsaIEOmuKroCcbZkQRBC7c/index.json`). Di `resolve_kuro_latest_version`, prioritaskan `secondary_endpoint_url` (jika ada) -> `endpoint_url` (jika `index.json`) -> fallback `HEAD` `pack_index_urls[0]`. Dengan begitu quality packs `SD`/`HD`/`UHD` dan test `kuro_resolver.rs:870` tetap lulus 100%. |
| **G2. `GameAction::Launch` Non-Blocking (`< 500 ms`)** | `crates/backend-linux/tests/linux_backend_e2e.rs:2292-2314` (`test_e2e_launch_fails_open_when_live_cdn_is_unreachable`) | **Jangan** menambah blocking HTTP call di dalam `GameAction::Launch`. Real-time update dicapai lewat startup check (timeout 10s), periodic background check (tiap 15 menit), dan manual `CheckUpdate`. |
| **G3. Kompatibilitas `resolve_sophon_preflight`** | `crates/game-cdn/src/sophon.rs:433`, `crates/game-cdn/tests/sophon_resolver.rs` | Tambahkan fungsi baru `pub async fn resolve_sophon_latest_version(...)` (1 request `getGameBranches`) untuk `resolve_latest_version`, tanpa mengubah perilaku `resolve_sophon_preflight` yang dipakai Download Wizard. |
| **G4. Metadata Lengkap 8 Game Tanpa `manifests/`** | `crates/game-manifest/tests/game_manifest.rs`, `crates/media-cache/tests/media_cache.rs`, `crates/backend-linux/src/state.rs` | Saat menghapus folder `manifests/` dan `include_str!`, pindahkan seluruh metadata (`title`, `description`, `overview`, `media_image_url`, `media_endpoint_url`, `minimal_components`, `version_marker_file`) ke Rust struct murni di `crates/game-manifest/src/lib.rs` dengan `latest_version: None` untuk semua 8 game. |

---


> **Keputusan Opsi C (Disetujui Pengguna):** Khusus Wuthering Waves (`wuwa`), `resolve_kuro_latest_version` selalu menembak endpoint dinamis `secondary_endpoint_url` secara live tanpa cache, lalu memilih versi lebih baru antara hasil API live dan versi pada `pack_index_urls` (`max(live_ver, pack_ver)`). Dengan demikian tidak pernah terjadi downgrade ke `3.7.1`, namun begitu API Kuro merilis versi lebih baru (> `3.8.0`), launcher langsung mendeteksinya secara otomatis.

## 3. Rincian Perubahan per File

| No | File / Direktori | Perubahan Spesifik |
|---|---|---|
| 1 | `manifests/` | **Hapus seluruh folder** beserta 8 file JSON (`genshin`, `hsr`, `zzz`, `wuwa`, `hi3`, `pgr`, `endfield`, `nte`). |
| 2 | `crates/game-manifest/src/lib.rs` | Hapus `EMBEDDED_GAME_FILES` (`include_str!`) dan ganti `builtin_game_manifests()` dengan konstruktor Rust struct murni untuk 8 game. Set `latest_version: None` pada semua game. Untuk `wuwa`, set `secondary_endpoint_url` ke endpoint dinamis Kuro `index.json` sambil mempertahankan `pack_index_urls` untuk quality packs. |
| 3 | `crates/game-manifest/tests/game_manifest.rs` | Verifikasi 8 game built-in lengkap (metadata `overview`, `provider`, `global_app_id`, `executable_rel_path`), pastikan semua memiliki `latest_version.is_none()`, dan verifikasi `wuwa.secondary_endpoint_url` mengarah ke `index.json` dinamis. |
| 4 | `crates/game-cdn/src/http.rs` | Tambahkan konstanta/header anti-cache (`Cache-Control: no-cache, no-store, max-age=0` dan `Pragma: no-cache`) pada `fetch_bytes_with_retry`. |
| 5 | `crates/game-cdn/src/sophon.rs` & `crates/game-cdn/src/lib.rs` | Tambahkan header anti-cache di `sophon::fetch_bytes_with_retry`. Tambahkan `pub async fn resolve_sophon_latest_version(http, spec)` (1 request `getGameBranches` mengambil `main.tag`) dan panggil dari `game_cdn::resolve_latest_version`. |
| 6 | `crates/game-cdn/src/kuro.rs` | Tambahkan header anti-cache di `fetch_json_maybe_gzip` dan `resolve_kuro_latest_version`. Di `resolve_kuro_latest_version`, jika `secondary_endpoint_url` terisi (atau `endpoint_url` berakhir `index.json`), fetch JSON dinamis dan kembalikan `default.version`; jika tidak, tetap gunakan perilaku fallback `pack_index_urls` (`HEAD`). |
| 7 | `crates/game-cdn/src/perfectworld.rs` | Otomatis mendapat anti-cache dari `http::fetch_bytes_with_retry`; pastikan `resolve_perfectworld_latest_version` tidak menyimpan cache lokal. |
| 8 | `crates/app-state/src/library.rs` | Di `LibraryState::update_installs()`, setelah `self.details.retain(...)`, sinkronkan `details.latest_version = Some(card.latest_version.clone())` dan `details.version = card.installed_version.clone()` untuk setiap `card` yang cocok di `self.details`. |
| 9 | `crates/backend-linux/src/ops/launch_ops.rs` | Pada `GameAction::CheckUpdate`: (a) lakukan re-scan `game_cdn::detect_local_version(Some(&spec), Path::new(&inst.install_path))` dan perbarui `inst.installed_version` jika berubah di disk; (b) fetch `live_ver` dari API; (c) update `inner.latest_versions`; (d) emit `LibrarySynced(cards)`, `InstallSelected(selected_details)`, **dan** `InstallDetailsUpdated(target_details)` jika `install_id` bukan `selected_install_id`. |
| 10 | `crates/backend-linux/src/ops/library_ops.rs` & `download_ops.rs` | Naikkan `LIVE_VERSION_CHECK_TIMEOUT` dari `5s` ke `10s`. Di background startup check (`library_ops.rs:265`), catat warning log jika gagal, emit `InstallDetailsUpdated` untuk install yang terdeteksi punya update (meski bukan `selected_install_id`), dan tambahkan loop *periodic background refresh* tiap 15 menit (berjalan saat `RunningState::Idle`). |
| 11 | `ui/src/home_stage/home_overlays.rs` | Pada observer `cx.observe(&library, ...)`, jika `up_to_date_install_id` sedang aktif tetapi install tersebut kini memiliki `is_update_available == true`, langsung clear `up_to_date_install_id` dan `up_to_date_reset_task`. Ini menutup *race condition* antara `trigger_game_action` dan `LibrarySynced`. |
| 12 | `ui/src/gamepad_mode/mod.rs` | Pada branch `GamepadCardRef::Installed`, teruskan `Some(install.latest_version.as_str())` (bukan `game.map(|g| g.latest_version.as_str())` yang kosong). |

---

## 4. Matriks Unit Test & Integration Test (Untuk Mempermudah Debug)

Setiap lapisan dilengkapi unit/integration test terisolasi agar jika ada masalah di kemudian hari, cukup jalankan satu perintah `cargo test -p <crate>` untuk langsung mengetahui lapisan mana yang bermasalah.

### A. `dolphin-game-manifest` (`crates/game-manifest`)
- **Perintah debug:** `cargo test -p dolphin-game-manifest`
- **Test yang ditambahkan / diperbarui:**
  1. `test_builtin_manifests_cover_8_global_games_without_static_versions`:
     - Memastikan ke-8 game tersedia tanpa folder `manifests/`.
     - Memastikan seluruh 8 game memiliki `spec.latest_version.is_none()` (tidak ada versi hardcoded).
     - Memastikan `wuwa` memiliki `secondary_endpoint_url` mengarah ke Kuro `index.json` dinamis **dan** `pack_index_urls` tetap terisi (menjaga quality packs).

### B. `dolphin-game-cdn` (`crates/game-cdn`)
- **Perintah debug:** `cargo test -p dolphin-game-cdn`
- **Test yang ditambahkan:**
  1. `test_sophon_latest_version_uses_single_branches_request_with_no_cache_headers` (di `tests/sophon_resolver.rs`):
     - Memastikan `resolve_latest_version` untuk HoYoverse hanya memukul `/getGameBranches` **1 kali** (0 hit ke `/getBuild`).
     - Memastikan request mengirim header `cache-control: no-cache, no-store, max-age=0` dan `pragma: no-cache`.
  2. `test_kuro_latest_version_prefers_dynamic_secondary_index_with_no_cache_headers` (di `tests/kuro_resolver.rs`):
     - Memastikan ketika `pack_index_urls` terisi **dan** `secondary_endpoint_url` menunjuk ke mock `index.json` yang mengembalikan `"3.9.0"`, `resolve_kuro_latest_version` mengembalikan `"3.9.0"` (bukan `"3.8.0"` statis) dan mengirim header anti-cache.
     - Memastikan test lama (`pack_index_urls` tanpa `secondary_endpoint_url`) tetap lulus via fallback `HEAD`.
  3. `test_http_fetch_bytes_sends_no_cache_headers` (unit test di `src/http.rs` atau `tests/gryphline_resolver.rs`):
     - Memastikan `fetch_bytes_with_retry` selalu menyertakan header `Cache-Control` dan `Pragma: no-cache` untuk Gryphline & PerfectWorld.

### C. `dolphin-app-state` (`crates/app-state`)
- **Perintah debug:** `cargo test -p dolphin-app-state`
- **Test yang ditambahkan:**
  1. `update_installs_syncs_cached_details_latest_and_installed_version` (di `crates/app-state/src/library.rs`):
     - Simulasikan kondisi bug utama: `details["zzz"]` memiliki `version: "3.3.0"`, `latest_version: Some("3.3.0")`.
     - Panggil `lib.update_installs(vec![card_zzz_with_latest_3_4_0])`.
     - Assert `lib.details.get("zzz").unwrap().latest_version.as_deref() == Some("3.4.0")` dan `is_update_available` bernilai `true`.

### D. `dolphin-backend-linux` (`crates/backend-linux`)
- **Perintah debug:** `cargo test -p dolphin-backend-linux --test linux_backend_e2e`
- **Test yang ditambahkan:**
  1. `test_e2e_check_update_emits_install_details_updated_for_non_selected_install`:
     - Siapkan 2 install (`genshin` sebagai `selected_install_id`, `zzz` di `3.3.0` dengan mock CDN mengembalikan `3.4.0`).
     - Panggil `trigger_game_action("zzz", GameAction::CheckUpdate)`.
     - Assert `BackendEvent::LibrarySynced` memuat `zzz.latest_version == "3.4.0"` **dan** `BackendEvent::InstallDetailsUpdated(d)` ter-emit dengan `d.id == "zzz"` dan `d.latest_version == Some("3.4.0")`.
  2. `test_e2e_check_update_rescans_local_disk_version_before_comparing`:
     - Siapkan install HoYoverse dengan `config.json` = `3.4.0` tetapi `config.ini` di disk = `3.3.0`, sementara mock CDN = `3.4.0`.
     - Panggil `CheckUpdate` dan pastikan backend mendeteksi versi disk `3.3.0` dan melaporkan update `3.4.0` tersedia.
  3. Verifikasi test existing `test_e2e_launch_fails_open_when_live_cdn_is_unreachable` tetap lulus `< 500 ms`.

### E. `dolphin-home-stage` & `dolphin-ui` (`crates/home-stage`, `ui`)
- **Perintah debug:** `cargo test -p dolphin-home-stage` dan `cargo test -p dolphin-ui`
- **Test yang ditambahkan:**
  1. `resolve_active_action_state_returns_update_after_library_sync_updates_details` (di `crates/home-stage/src/overlays.rs`):
     - Memastikan setelah `LibraryState::update_installs` menyinkronkan `details`, `resolve_active_action_state` langsung mengembalikan `ButtonType::Update` (bukan `ButtonType::Launch`).
  2. Verifikasi seluruh `ui/tests/*` (termasuk `gamepad_mode_ui` dan `store_and_assets`) tetap hijau.

---

## 5. Checklist Verifikasi Akhir Sebelum Selesai

1. Pastikan folder `manifests/` benar-benar tidak ada di worktree (`! test -d manifests`).
2. Jalankan test per crate secara bertahap saat implementasi untuk debug cepat:
   - `cargo test -p dolphin-game-manifest`
   - `cargo test -p dolphin-game-cdn`
   - `cargo test -p dolphin-app-state`
   - `cargo test -p dolphin-home-stage`
   - `cargo test -p dolphin-backend-linux`
   - `cargo test -p dolphin-ui`
3. Jalankan full workspace verification:
   - `cargo test --workspace`
   - `cargo clippy --workspace --all-targets -- -D warnings`
4. Pastikan branch `main` di repo utama tetap bersih (`git status` di `/home/budicuy/Dokumen/PROJEK/dolphin-launcher`).
