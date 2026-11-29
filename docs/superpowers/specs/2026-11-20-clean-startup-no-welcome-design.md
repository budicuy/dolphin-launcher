# Desain Penghapusan Kartu Warisan Welcome & Pre-Hidrasi Startup Sinkron

**Tanggal:** 2026-11-20
**Status:** Disetujui Pengguna
**Worktree / Branch:** `.worktrees/clean-startup` (`feat/clean-startup`)

## Masalah & Tujuan

1. Saat startup (`launch_application` di `frontend/app/src/main.rs`), jendela GPUI dibuka terlebih dahulu sebelum `spawn_bootstrap_sync` asinkron selesai membaca state lokal dari `LinuxBackend`.
2. Akibatnya pada frame ke-1, `LibraryState` masih kosong (`installs: []`, `active_catalog_entry: None`), sehingga `HomeOverlaysView::render` merender kartu warisan [`render_empty_library`](../../frontend/ui_shell/src/views/home_overlays/mod.rs) bertuliskan **"Welcome to Dolphin"** selama sepersekian milidetik.
3. Kartu `"Welcome to Dolphin"` sendiri adalah kode warisan: setelah bootstrap selesai, `LibraryState::apply_bootstrap` otomatis memilih entri katalog pertama saat `installs` kosong, sehingga kartu tersebut praktis tidak pernah dipakai lagi selain sebagai kedipan visual. Sementara itu, [`SetupScreen`](../../frontend/ui_shell/src/views/setup_screen.rs) (`setup_completed == false` pada install baru pertama kali) tetap dipertahankan karena memang fitur aktif.

## Pendekatan yang Dipilih

- **Hapus `render_empty_library` (`"Welcome to Dolphin"`) + pre-hidrasi sinkron sebelum `open_launcher_window` (Dipilih):**
  - Menambahkan `LinuxBackend::bootstrap_initial_snapshot_blocking` yang menjalankan `bootstrap_impl` dan `select_install_impl` secara sinkron di runtime Tokio backend (~1–5ms I/O disk lokal, sambil tetap menjadwalkan post-render background sync seperti semula).
  - Menghapus jalur startup asinkron lama `spawn_bootstrap_sync` dan menggantinya dengan `hydrate_initial_bootstrap_blocking` sebelum `init_after_launch_coordinator`, agar hanya ada satu jalur hidrasi startup yang bersih dan tanpa jeda frame kosong.
  - Menghapus `render_empty_library()` dan blok `if installs_empty` di `HomeOverlaysView::render`.
- **Alasan opsi lain ditolak:** Sekadar menghapus kartu `"Welcome to Dolphin"` tanpa pre-hidrasi tetap menyisakan frame kosong (tanpa sidebar & latar game) sebelum loncat ke tampilan penuh beberapa milidetik kemudian.

## Batasan & Non-Goals

- `SetupScreen` (`setup_completed == false`) tetap berfungsi seperti biasa; karena pre-hidrasi mengisi `SessionEntity` dan `RunnersEntity` sebelum window dibuka, install baru langsung menampilkan `SetupScreen` lengkap pada Frame 1 tanpa kedip halaman utama terlebih dahulu.
- Tidak mengubah behavior post-render background sync (`POST_RENDER_SYNC_DELAY`), media cache, maupun supervisor tray (`EXIT_HIDE_TO_TRAY = 42`).
