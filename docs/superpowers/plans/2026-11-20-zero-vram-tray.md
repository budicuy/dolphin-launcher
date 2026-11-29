# Zero-VRAM System Tray (Supervisor + UI Child) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Menurunkan pemakaian resource launcher saat game berjalan dalam mode System Tray menjadi **0.0% CPU**, **0% GPU load**, **0 MiB VRAM GPU**, dan **RAM minimal (~15–30 MiB)** lewat arsitektur Supervisor + UI Child Process.

**Architecture:** Proses utama bertindak sebagai supervisor ringan tanpa GPUI/Vulkan (hanya memegang `ksni` System Tray saat tray aktif dan memantau `active-session.json`), sementara jendela GPUI berjalan sebagai child process (`DOLPHIN_UI_CHILD=1`). Saat masuk mode `SystemTray` ketika game `Running`, UI child keluar dengan exit code `42` sehingga OS melepas Vulkan `/dev/nvidia0` sepenuhnya, dan supervisor me-respawn UI child saat game selesai atau saat `Show Launcher` diklik.

**Tech Stack:** Rust, GPUI, `ksni`, `libc` (`PR_SET_PDEATHSIG`), `dolphin-backend-linux`, `dolphin-app`.

**Spec:** `docs/superpowers/specs/2026-11-20-zero-vram-tray-design.md`

## Global Constraints

- Proses Supervisor **tidak boleh** menginisialisasi GPUI/Wayland/`wgpu`/Vulkan agar tetap **0 MiB VRAM** saat tray aktif.
- UI Child hanya memicu exit handoff (`42`) pada `RunningState::Running` (setelah `active-session.json` tertulis) dengan `AfterLaunchAction::SystemTray`.
- Tidak boleh terjadi `SIGPIPE` pada proses game ketika UI child keluar saat handoff ke supervisor.
- Tombol `X` manual tetap keluar penuh dari supervisor dan aplikasi (`exit code != 42`).
- `make clippy`, `make test`, dan `make build` harus lulus.

## Review Focus

- `SIGPIPE` prevention: game spawned in `SystemTray` mode must not die when the UI child process exits (`Stdio::null()` / log file instead of broken pipe).
- Token guard: clicking `Show Launcher` mid-game respawns UI child with `DOLPHIN_SKIP_TRAY_SESSION_TOKEN` so UI stays open until user closes or a new game launches.
- Orphan prevention: UI child configures `PR_SET_PDEATHSIG` = `SIGTERM` so `watchexec` / parent termination never leaves zombie UI windows.
- `active-session.json` + `RunningState::Running` recovery: when UI reopens mid-game via `Show Launcher`, `LinuxBackend::new()` keeps `RunningState::Running` cleanly and re-emits `Idle` when the game exits.
- Normal close (`X`) returns exit code `0` so supervisor terminates cleanly instead of respawning or lingering.

---

### Task 1: Anti-SIGPIPE Game Logging/Stdio & Session Token API di `backend/linux`

**Files:**
- Modify: `backend/linux/src/launcher.rs`
- Modify: `backend/linux/src/ops/launch_ops.rs`
- Modify: `backend/linux/tests/launch_engine.rs`

- [ ] **Step 1: Perbarui `LaunchPlan` & `spawn_and_track_game` untuk mendukung mode pipe-safe (redirect ke file log atau `Stdio::null()` saat `SystemTray`)**
- [ ] **Step 2: Pastikan `PersistedSessionInfo` dan `is_session_alive` / `terminate_session_processes` tetap diekspor publik untuk dikonsumsi `dolphin-app` supervisor**
- [ ] **Step 3: Tambahkan unit test memverifikasi game process bertahan tanpa `SIGPIPE` ketika parent reader selesai/handoff (`cargo test -p dolphin-backend-linux`)**

---

### Task 2: Supervisor Ringan + UI Child Handoff (`EXIT_HIDE_TO_TRAY = 42`) di `frontend/app`

**Files:**
- Modify: `Cargo.toml` / `frontend/app/Cargo.toml` (pastikan `libc` tersedia untuk `PR_SET_PDEATHSIG` pada child)
- Modify: `frontend/app/src/after_launch.rs`
- Modify: `frontend/app/src/main.rs`
- Modify: `frontend/app/tests/cli_and_startup.rs`

- [ ] **Step 1: Perbarui `AfterLaunchController` untuk transisi `HideToTray` di `RunningState::Running` dengan dukungan `skip_tray_for_active_session` (untuk `Show Launcher` mid-game) serta tambah unit test di `cli_and_startup.rs`**
- [ ] **Step 2: Implementasikan `run_tray_supervisor()` (spawning UI child `DOLPHIN_UI_CHILD=1`, menangani exit code `42`, tray `ksni` `Show Launcher`/`Stop Game`/`Quit`, polling ringan `is_session_alive`) di `frontend/app/src/after_launch.rs`**
- [ ] **Step 3: Sambungkan dispatch mode Supervisor vs UI Child di `frontend/app/src/main.rs` (`std::process::exit(EXIT_HIDE_TO_TRAY)` pada handoff UI child)**
- [ ] **Step 4: Verifikasi penuh `make clippy && make test && make build` dan commit di `feat/zero-vram-tray`**
