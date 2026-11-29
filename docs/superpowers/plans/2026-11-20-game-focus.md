# Game Focus Mode Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Menambahkan modul baru `frontend/ui_shell/src/game_focus.rs` untuk menghemat CPU/RAM/VRAM saat game berjalan, menghentikan sidecar `ffmpeg` dan tick UI saat bermain, serta mem-pause download secara default dengan toggle `"Download while playing"` di Settings.

**Architecture:** `RunningState != Idle` memicu `GameFocus` di frontend (`BackgroundStage` berhenti decode & drop `ffmpeg`, `NotificationIsland` pause tick jam) dan mem-pause job antrean di backend saat `launch_game` apabila `allow_downloads_while_playing == false`.

**Tech Stack:** Rust, GPUI, `dolphin-domain`, `dolphin-backend-linux`, `dolphin-ui-shell`.

**Spec:** `docs/superpowers/specs/2026-11-20-game-focus-design.md`

## Global Constraints

- Resolusi video background tetap `1920x1080` (`VIDEO_FRAME_WIDTH` x `VIDEO_FRAME_HEIGHT`) dengan **frame rate asli** video (`-re`, tanpa filter `fps=...`).
- `allow_downloads_while_playing` bernilai `false` secara default.
- Pekerjaan yang otomatis di-pause saat game dimulai tetap berada di `paused_jobs` setelah game selesai.
- Saat Game Focus aktif, tidak ada proses background aktif kecuali pemantauan proses game yang sedang berjalan.
- `make clippy`, `make test`, dan `make build` harus lulus setelah seluruh task selesai.

## Review Focus

- `BackgroundStage::set_paused(true)` menghentikan loop decoder dan men-drop `FfmpegSidecarDecoder` (mematikan `ffmpeg`) bahkan bila dipanggil sebelum frame pertama selesai, lalu memulihkan video saat `set_paused(false)`.
- `DownloadQueue::pause_all_active_and_queued` mem-pause job `active_jobs` dan `queued` secara atomik tanpa mem-pause job yang sudah `Paused` atau `Completed`.
- `launch_ops` tidak mem-pause download jika `allow_downloads_while_playing == true`.
- `GlobalSettingsSchema` di `config.json` lama (tanpa field `allow_downloads_while_playing`) tetap terbaca dengan default `false` via `#[serde(default)]`.
- Settings UI toggle `allow_downloads_while_playing` sinkron dua arah dengan `GlobalSettings` backend.

---

### Task 1: Domain & Backend Settings + Auto-Pause Queue Saat Launch

**Files:**
- Modify: `shared/domain/src/settings.rs`
- Modify: `shared/domain/tests/domain_models.rs`
- Modify: `backend/linux/src/store.rs`
- Modify: `backend/linux/src/ops/runner_prefix_ops.rs`
- Modify: `backend/linux/src/queue.rs`
- Modify: `backend/linux/src/ops/launch_ops.rs`
- Modify: `backend/linux/tests/linux_backend_e2e.rs`

- [ ] **Step 1: Tambahkan `allow_downloads_while_playing: bool` (default `false`) di `GlobalSettings` & `GlobalSettingsPatch` (`shared/domain`)**
- [ ] **Step 2: Persistenkan `allow_downloads_while_playing` di `backend/linux/src/store.rs` & `runner_prefix_ops.rs`**
- [ ] **Step 3: Implementasikan `DownloadQueue::pause_all_active_and_queued` di `queue.rs` & panggil di `launch_ops.rs` ketika `!allow_downloads_while_playing`**
- [ ] **Step 4: Tambahkan test domain & backend E2E (memastikan default `false` mem-pause job aktif/queued saat launch, dan `true` membiarkannya tetap berjalan), lalu jalankan `cargo test -p dolphin-domain -p dolphin-backend-linux`**

---

### Task 2: Modul `game_focus.rs`, Pause Video/Tick UI, & Toggle Settings

**Files:**
- Create: `frontend/ui_shell/src/game_focus.rs`
- Modify: `frontend/ui_shell/src/lib.rs`
- Modify: `frontend/ui_shell/src/views/background_stage.rs`
- Modify: `frontend/ui_shell/src/views/root_shell.rs`
- Modify: `frontend/ui_shell/src/views/notification_island/mod.rs`
- Modify: `frontend/ui_shell/src/state/settings_helpers.rs`
- Modify: `frontend/ui_shell/src/views/island_panels/settings_panel/mod.rs`
- Modify: `frontend/ui_shell/src/views/island_panels/settings_panel/sections.rs`
- Modify: `frontend/ui_shell/tests/background_stage.rs`
- Modify: `frontend/ui_shell/tests/pages_state.rs`
- Modify: `frontend/ui_shell/tests/island_panels.rs`

- [ ] **Step 1: Buat `frontend/ui_shell/src/game_focus.rs` dan ekspor di `frontend/ui_shell/src/lib.rs`**
- [ ] **Step 2: Tambahkan `set_paused`, frame rate asli (`-re`, tanpa filter `fps=`), & cleanup VRAM/frame pada `BackgroundStage` / `video_decoder.rs`, serta sambungkan ke `RootShell` dan `NotificationIsland::clock_task`**
- [ ] **Step 3: Tambahkan toggle `"Download while playing"` di Settings Panel (`settings_helpers.rs`, `settings_panel/mod.rs`, `sections.rs`)**
- [ ] **Step 4: Tambahkan/perbarui test di `background_stage.rs`, `pages_state.rs`, dan `island_panels.rs`, lalu jalankan `make clippy && make test && make build`**
