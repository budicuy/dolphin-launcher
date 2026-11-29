# Desain Zero-VRAM System Tray (Supervisor + UI Child Process)

**Tanggal:** 2026-11-20
**Status:** Menunggu Persetujuan

## Akar Masalah & Tujuan
Pengukuran pada arsitektur single-process menunjukkan `gpui_ce_linux` menahan `WgpuContext` (`/dev/nvidia0` / `libnvidia-glcore`) sepanjang hidup proses meski `window.remove_window()` sudah dipanggil (`0.0%` CPU & `0%` GPU load, tetapi masih memakai **140 MiB VRAM** dan **~336 MiB RAM**).

Untuk mencapai **0.0% CPU**, **0% GPU load**, **0 MiB GPU VRAM**, serta **RAM minimal (~15–30 MiB)** saat mode **System Tray** aktif selama bermain:
- Memisahkan proses menjadi **Supervisor Tray** (proses ringan tanpa GPUI/Vulkan/GPU context) + **UI Child Process** (GPUI).
- Ketika game masuk `RunningState::Running` dengan `AfterLaunchAction::SystemTray`, UI child keluar dengan kode exit khusus (`42`), sehingga OS melepas `/dev/nvidia0`, Vulkan, GPUI, dan seluruh RAM/VRAM-nya hingga **0 MiB VRAM**.

## Arsitektur

1. **Sinkronisasi State Game & Anti-SIGPIPE (`backend/linux/src/launcher.rs` & `lib.rs`)**
   - Pastikan game proses yang berjalan dengan `Stdio::piped()` tidak mati oleh `SIGPIPE` saat UI child keluar: untuk sesi yang berpotensi *handoff* (`SystemTray`), stdout/stderr game dialihkan ke file log sesi `<cache_dir>/game-session.log` (atau tetap mencatat tail log error bila gagal) alih-alih pipe yang terputus saat UI exit.
   - `LinuxBackend::new()` sudah otomatis memulihkan `active-session.json` ke `RunningState::Running` + `attach_persisted_session(...)` saat UI child dibuka kembali di tengah sesi game.
   - Menambahkan helper `dolphin_backend_linux::launcher::is_session_alive` / `PersistedSessionInfo` yang dikonsumsi supervisor untuk memantau berakhirnya sesi game tanpa menyentuh GPUI.

2. **Koordinator Two-Process di `frontend/app/src/after_launch.rs` & `main.rs`**
   - **Konstanta & Env Internal:** `DOLPHIN_UI_CHILD=1`, `DOLPHIN_RESUME_SESSION_TOKEN` (agar UI yang dibuka manual lewat tray *Show Launcher* tidak langsung menutup dirinya lagi untuk token sesi yang sama), dan exit code `42` (`EXIT_HIDE_TO_TRAY`).
   - **Supervisor (parent process, nol GPUI, nol GPU/Vulkan):**
     - Me-spawn child binary yang sama dengan `DOLPHIN_UI_CHILD=1` (dengan `PR_SET_PDEATHSIG` = `SIGTERM` agar tidak meninggalkan orphan process saat `watchexec` restart).
     - Saat child exit dengan kode != `42` (mis. user klik `X` atau mode `ExitLauncher`), supervisor ikut keluar dengan kode exit yang sama.
     - Saat child exit dengan kode `42` (*Hide to Tray*):
       - Memulai layanan tray `ksni` (`Show Launcher`, `Stop Game`, `Quit`).
       - Memantau `active-session.json` + `is_session_alive(&info)` secara ringan (`0.0%` CPU, `0 MiB` VRAM, RAM ~15–25 MiB).
       - Ketika game selesai (`!is_session_alive` atau session file hilang): matikan tray dan respawn UI child (`DOLPHIN_UI_CHILD=1`).
       - Ketika user klik `Show Launcher` di tray saat game berjalan: matikan tray dan respawn UI child dengan `DOLPHIN_SKIP_TRAY_SESSION_TOKEN=<token>` agar jendela terbuka menampilkan status `Running`.
       - Ketika user klik `Stop Game` di tray: panggil `terminate_session_processes(&info)`, hapus `active-session.json`, matikan tray, dan respawn UI child.
       - Ketika user klik `Quit` di tray: matikan proses game terlampir (`terminate_session_processes`), hapus `active-session.json`, matikan tray, dan keluar.
   - **UI Child (`DOLPHIN_UI_CHILD=1`):**
     - `AfterLaunchController` memicu `AfterLaunchEffect::HideToTray` saat memasuki `RunningState::Running` dengan `AfterLaunchAction::SystemTray` (kecuali `session_token` cocok dengan `DOLPHIN_SKIP_TRAY_SESSION_TOKEN`).
     - Saat `HideToTray`, keluar dengan `std::process::exit(42)` agar kernel langsung melepas seluruh memori Vulkan/`wgpu`/GPUI (`0 MiB VRAM`).
     - Saat tombol `X` diklik manual, memanggil `cx.quit()` (exit normal -> supervisor ikut keluar).
