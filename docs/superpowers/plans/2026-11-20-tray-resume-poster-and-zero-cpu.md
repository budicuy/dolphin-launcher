# Poster Statis Mid-Game, Tombol Hide to Tray, & Polling CPU 0.0% Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Menampilkan background poster statis 1-frame saat launcher dibuka ulang mid-game, menambahkan satu tombol `Hide to Tray` di sebelah `End Session` pada HUD kanan bawah, dan menurunkan pemakaian CPU supervisor tray menjadi `0.0%`.

**Architecture:** `BackgroundStage` men-decode tepat 1 frame pertama saat `paused == true` jika poster belum ada di memori (sekaligus menjaga transisi order-independent ketika `set_paused(true)` dipanggil segera setelah `set_background_video`). `HomeOverlaysView` menampilkan satu tombol `Hide to Tray` (`Button::secondary`, `ButtonSize::Lg`) di samping `End Session` khusus saat `RunningState::Running` & `AfterLaunchAction::SystemTray`, memicu sinyal `SessionState` menuju `AfterLaunchController::request_manual_hide_to_tray` -> `EXIT_HIDE_TO_TRAY` (`42`), sementara `backend/linux` + supervisor tray memantau satu PID aktif dengan interval `1000ms` tanpa scan `/proc/*/environ` berulang.

**Tech Stack:** Rust, GPUI, `ffmpeg` sidecar (`FfmpegSidecarDecoder`), `ksni`, `dolphin-backend-linux`, `dolphin-ui-shell`, `dolphin-launcher`.

**Spec:** `docs/superpowers/specs/2026-11-20-tray-resume-poster-and-zero-cpu-design.md`

## Global Constraints

- Background ketika `GameFocus` aktif (`paused == true`) menggunakan **Opsi B**: 1 frame poster statis (decode 1 frame pertama lalu matikan `ffmpeg`), bukan video loop penuh.
- Kontrol kembali ke tray menggunakan **Opsi 1 terbatas**: hanya **satu** tombol `Hide to Tray` di sebelah tombol `End Session` pada `#action_bar_buttons_row`; **tidak** ditambahkan ke Notification Island.
- Layout bottom row di lebar minimum `1280px` tetap aman tanpa overflow (`sidebar = 64px`, `game_info max_w = 540px`, tinggi seragam `control_height_lg = 44px`).
- Dilarang menulis literal warna (`hsla(`, `rgb(`, `rgba(`) atau panggilan standalone `px(...)` di luar `frontend/ui_kit/src/tokens.rs`.
- `make clippy`, `make test`, dan `make build` wajib lulus sebelum selesai.

## Review Focus

- Race condition order-dependency di `RootShell`: jika `LibraryEntity` memanggil `set_background_video` sebelum `SessionEntity` memanggil `set_paused(true)`, generasi yang dinaikkan oleh `set_paused(true)` membatalkan task loop sebelum frame pertama tiba; `set_paused(true)` harus memastikan fetch poster 1-frame dipicu bila `video_frame` masih `None`.
- Klik `Hide to Tray` berulang pada sesi game yang sama saat `DOLPHIN_SKIP_TRAY_SESSION_TOKEN` aktif: `request_manual_hide_to_tray` wajib memicu `HideToTray` meski token sesi aktif termasuk daftar skip, sementara transisi normal tetap menghormati skip token.
- Tombol `Hide to Tray` tidak boleh muncul di `Idle`, `Preparing`, `Launching`, mode `KeepOpen`, atau mode `ExitLauncher`.
- Proses wrapper game keluar sementara game utama masih hidup (atau sebaliknya): cache PID di supervisor harus rescan lewat `find_primary_session_pid` saat `is_pid_alive_non_zombie` gagal, bukan menganggap sesi selesai sebelum seluruh turunan `pgid`/session benar-benar berakhir.
- `ffmpeg` sidecar setelah mengambil 1 frame poster wajib langsung berhenti (`Drop` membunuh child) sehingga 0 proses `ffmpeg` tertinggal saat paused.

---

### Task 1: Optimasi O(1) Session Polling (`0.0%` CPU) di `backend/linux` dan Supervisor

**Files:**
- Modify: `backend/linux/src/launcher.rs`
- Modify: `backend/linux/tests/launch_engine.rs`
- Modify: `frontend/app/src/after_launch.rs`

**Interfaces:**
- Produces (di `dolphin_backend_linux` / `backend/linux/src/launcher.rs`):
  - `pub fn is_pid_alive_non_zombie(pid: u32) -> bool`
  - `pub fn find_primary_session_pid(info: &PersistedSessionInfo) -> Option<u32>`
  - Dioptimalkan: `pub fn is_session_alive(info: &PersistedSessionInfo) -> bool`
- Consumes (di `frontend/app/src/after_launch.rs`):
  - `dolphin_backend_linux::{find_primary_session_pid, is_pid_alive_non_zombie}` di `wait_in_tray_until_restore`.

- [ ] **Step 1: Tulis unit test untuk `is_pid_alive_non_zombie` dan `find_primary_session_pid` (termasuk pgid hidup tanpa rely pada `/environ`) di `backend/linux/tests/launch_engine.rs`**

Tambahkan test `test_primary_session_pid_and_o1_alive_check` yang mem-spawn proses dummy singkat, memverifikasi `find_primary_session_pid(&info)` mengembalikan `Some(pid)`, `is_pid_alive_non_zombie(pid)` bernilai `true` saat hidup lalu `false` setelah di-terminate, dan `is_session_alive(&info)` tetap akurat tanpa memindai `/environ` saat descendant `pgid` masih ada.

- [ ] **Step 2: Jalankan test untuk memverifikasi gagal sebelum implementasi**

Run: `cargo test -p dolphin-backend-linux --test launch_engine test_primary_session_pid_and_o1_alive_check`
Expected: FAIL (fungsi `is_pid_alive_non_zombie` / `find_primary_session_pid` belum ada).

- [ ] **Step 3: Implementasikan `is_pid_alive_non_zombie`, `find_primary_session_pid`, dan short-circuit `is_session_alive` di `backend/linux/src/launcher.rs`**

Ekstrak helper `read_live_ppid(pid: u32) -> Option<u32>` yang membaca `/proc/<pid>/status` dan mengembalikan `Some(ppid)` hanya jika `State:` bukan `'Z'`. `is_session_alive` melakukan cek O(1) pada `pgid` dulu, lalu cek turunan `pgid` via `read_live_ppid` tanpa menyentuh `/proc/*/environ` sebelum jatuh ke scan penuh. `find_primary_session_pid` memilih `.into_iter().max()` dari `find_session_pids(info)`.

- [ ] **Step 4: Perbarui `wait_in_tray_until_restore` di `frontend/app/src/after_launch.rs`**

Ubah `poll_interval` menjadi `Duration::from_millis(1000)`, cache `tracked_pid = find_primary_session_pid(&initial_info)`, cek `session_file.exists() && tracked_pid.is_some_and(is_pid_alive_non_zombie)` di setiap tick, dan hanya lakukan reload `PersistedSessionInfo` + `find_primary_session_pid` ulang ketika `tracked_pid` tersebut keluar.

- [ ] **Step 5: Verifikasi test `backend/linux`**

Run: `cargo test -p dolphin-backend-linux --test launch_engine`
Expected: PASS seluruh test `launch_engine`.

---

### Task 2: Background Poster Statis 1-Frame Saat Paused (`Opsi B`) di `frontend/ui_shell`

**Files:**
- Modify: `frontend/ui_shell/src/views/background_stage.rs`
- Modify: `frontend/ui_shell/tests/background_stage.rs`

**Interfaces:**
- Modifies `BackgroundStage` (`set_background_video`, `set_paused`, refactor `start_video_loop(..., poster_only: bool, ...)` tanpa duplikasi logika `ffmpeg`/cache poster).

- [ ] **Step 1: Tulis failing test `background_stage_decodes_single_static_poster_when_paused_and_uncached` di `frontend/ui_shell/tests/background_stage.rs`**

Gunakan `ensure_embedded_ffmpeg` untuk membuat video `.mp4` mini (`color=c=blue:s=32x32:d=0.5`), jalankan GPUI headless `BackgroundStage`:
1) Kasus normal reopen: `set_paused(true, cx)` lalu `set_background_video(Some(video), cx)` -> tunggu async sampai `has_video_frame()` menjadi `true` sementara `is_paused()` tetap `true` dan `transition_id()` bertambah.
2) Kasus race `RootShell` observer: `set_background_video(Some(video2), cx)` lalu langsung `set_paused(true, cx)` di tick yang sama -> frame poster tetap hadir (`has_video_frame() == true`).

- [ ] **Step 2: Jalankan test untuk memastikan gagal sebelum implementasi**

Run: `cargo test -p dolphin-ui-shell --test background_stage`
Expected: FAIL karena `has_video_frame()` tetap `false` saat `self.paused == true` dan `video_poster_cache` kosong.

- [ ] **Step 3: Implementasikan 1-frame poster decode terpadu di `frontend/ui_shell/src/views/background_stage.rs`**

- Tambahkan helper `spawn_poster_or_loop(&mut self, vp: String, cx: &mut Context<Self>)` atau parameter `poster_only: bool` pada `start_video_loop`.
- Di `set_background_video`: bila path valid dan `video_poster_cache` tidak punya poster: jika `!self.paused` jalankan `poster_only = false`, jika `self.paused` jalankan `poster_only = true`.
- Di `set_paused(true, cx)`: setelah menaikkan `video_generation`, bila `self.video_frame.is_none()` dan `self.video_path` menunjuk ke file valid: pakai cache poster jika ada, atau panggil `start_video_loop(vp, self.video_generation, true, cx)`.
- Di dalam `start_video_loop`: cek `this.video_generation == generation && (poster_only || !this.paused)` dan setelah menyimpan frame pertama (jika `poster_only`), langsung `break;` agar `FfmpegSidecarDecoder` di-drop dan `ffmpeg` mati seketika.

- [ ] **Step 4: Jalankan test `background_stage`**

Run: `cargo test -p dolphin-ui-shell --test background_stage`
Expected: PASS semua test `background_stage`.

---

### Task 3: Satu Tombol `Hide to Tray` di Sebelah `End Session` (`Opsi 1`) & Handoff Ulang ke Tray

**Files:**
- Create: `assets/icons/tray.svg`
- Modify: `frontend/ui_shell/src/state/session.rs`
- Modify: `frontend/ui_shell/src/views/home_overlays/presentation.rs`
- Modify: `frontend/ui_shell/src/views/home_overlays/mod.rs`
- Modify: `frontend/ui_shell/tests/home_overlays_format.rs`
- Modify: `frontend/app/src/after_launch.rs`
- Modify: `frontend/app/tests/cli_and_startup.rs`

**Interfaces:**
- Produces (di `dolphin_ui_shell`):
  - `SessionState::manual_tray_hide_nonce: u64` & `pub fn request_hide_to_tray(&mut self)`
  - `pub fn should_show_hide_to_tray_button(button_type: ButtonType, running_state: RunningState, after_launch: AfterLaunchAction) -> bool`
- Produces (di `dolphin_app::after_launch`):
  - `AfterLaunchController::request_manual_hide_to_tray(&mut self, running_state: RunningState, action: AfterLaunchAction) -> AfterLaunchEffect`
- Consumes (`frontend/app/src/after_launch.rs`): `sess.manual_tray_hide_nonce` pada `cx.observe(&deps.session, ...)`.

- [ ] **Step 1: Tulis failing tests di `frontend/ui_shell/tests/home_overlays_format.rs` dan `frontend/app/tests/cli_and_startup.rs`**

- Di `home_overlays_format.rs`: uji `should_show_hide_to_tray_button` mengembalikan `true` hanya ketika `(ButtonType::Launch, RunningState::Running, AfterLaunchAction::SystemTray)` dan `false` pada `Idle`, `Preparing`, `Launching`, `KeepOpen`, `ExitLauncher`, maupun `Download`/`Update`.
- Di `cli_and_startup.rs`: uji `AfterLaunchController::request_manual_hide_to_tray(RunningState::Running, AfterLaunchAction::SystemTray)` mengembalikan `AfterLaunchEffect::HideToTray` meskipun `skip_tray_session_token` sudah terisi (`Some("hx-session-2")`), dan mengembalikan `AfterLaunchEffect::None` bila `Idle` atau `KeepOpen`/`ExitLauncher`.

- [ ] **Step 2: Jalankan kedua test untuk verifikasi gagal sebelum implementasi**

Run: `cargo test -p dolphin-ui-shell --test home_overlays_format && cargo test -p dolphin-launcher --test cli_and_startup`
Expected: FAIL (`should_show_hide_to_tray_button` dan `request_manual_hide_to_tray` belum terdefinisi).

- [ ] **Step 3: Tambahkan ikon `assets/icons/tray.svg` serta field/helper UI di `session.rs`, `home_overlays/presentation.rs`, dan `home_overlays/mod.rs`**

- Buat `assets/icons/tray.svg` dengan stroke 2px viewBox 24×24 selaras `download.svg`.
- Tambah `pub manual_tray_hide_nonce: u64` (`Default = 0`) dan `pub fn request_hide_to_tray(&mut self)` di `SessionState`.
- Tambah `pub fn should_show_hide_to_tray_button(button_type: ButtonType, running_state: RunningState, after_launch: AfterLaunchAction) -> bool` di `home_overlays/presentation.rs`.
- Di `HomeOverlaysView::render_action_bar` (terima parameter tambahan `after_launch: AfterLaunchAction`), jika `should_show_hide_to_tray_button(action_state.button_type, running_state, after_launch)` bernilai `true`, render **satu** `Button::secondary("Hide to Tray").id("action_bar_hide_tray_btn").size(ButtonSize::Lg)` dengan ikon `icons/tray.svg` tepat sebelum `primary_btn` (`End Session`) di dalam `buttons_row`. Jangan sentuh `NotificationIsland`.

- [ ] **Step 4: Sambungkan observer `manual_tray_hide_nonce` dan `request_manual_hide_to_tray` di `frontend/app/src/after_launch.rs`**

- Tambah `AfterLaunchController::request_manual_hide_to_tray`.
- Di `init_after_launch_coordinator`, simpan `last_manual_hide_nonce: u64`; bila `sess.manual_tray_hide_nonce != last_manual_hide_nonce`, perbarui nonce lalu panggil `request_manual_hide_to_tray`, dan bila `AfterLaunchEffect::HideToTray`, tutup jendela dan `std::process::exit(EXIT_HIDE_TO_TRAY)`.

- [ ] **Step 5: Verifikasi penuh seluruh workspace (`make clippy && make test && make build`) dan commit di `.worktrees/zero-vram-tray`**

Run: `cd /home/budicuy/Dokumen/PROJEK/dolphin-launcher/.worktrees/zero-vram-tray && make clippy && make test && make build`
Expected: exit code `0`, seluruh unit test, token audit test, dan clippy bersih tanpa warning. Lalu commit perubahan ke `feat/zero-vram-tray`.
