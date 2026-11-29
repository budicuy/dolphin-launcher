# Desain Dukungan Gamepad & Handheld (`crates/gamepad`)

**Tanggal:** 2026-11-27  
**Status:** Siap Persetujuan Desain (Lolos Builder Check)  
**Target Workspace:** `dolphin-launcher` (Arch Linux / Wayland / Hyprland / SteamOS / Bazzite / CachyOS)

---

## 1. Maksud & Alasan (*Intent & Why*)

Dolphin Launcher saat ini optimal digunakan dengan mouse dan keyboard, namun pengguna perangkat gaming handheld Linux (Lenovo Legion Go, ASUS ROG Ally, Steam Deck, serta pengguna PC dengan controller Xbox/XPad) membutuhkan navigasi penuh tanpa harus menyentuh layar sentuh atau menghubungkan mouse/keyboard eksternal.

Fitur ini menambahkan crate baru **`crates/gamepad`** (`dolphin-gamepad`) beserta integrasi UI menyeluruh pada seluruh permukaan launcher, menggunakan standar **layout ABXY dalam mode XPad** sebagai bahasa interaksi utama, sehingga seluruh alur dari onboarding pertama kali, berpindah game, mengunduh/mengimpor, mengatur kompatibilitas, membuka Dynamic Island, hingga meluncurkan game dapat dioperasikan 100% dengan gamepad secara responsif, aman, dan bebas input bocor (*input leak*).

---

## 2. Tujuan, Non-Tujuan, dan Anti-Tujuan

### Tujuan (*Goals*)
1. **Crate baru headless `crates/gamepad` (`dolphin-gamepad`):**
   - Menangani pembacaan input controller Linux secara real-time + hotplug (cabut/colok controller, wake from sleep handheld, switch mode controller).
   - Menyediakan state machine *pure Rust* yang deterministik untuk mapping ABXY XPad, axial deadzone dengan hysteresis, key-repeat, dan scroll-repeat.
   - Menyediakan *Focus Gate* berbasis atomic agar input berhenti total saat game aktif berjalan atau jendela launcher tidak fokus.
2. **Integrasi penuh lintas semua permukaan UI (`Full Handheld Experience`):**
   - Home Stage + Sidebar (ganti game, primary CTA, Game Settings, Check Update, Context Menu).
   - Game Settings Modal (4 tab, in-modal confirmation overlay, radio graphics quality, per-pack Install/Repair/Remove, toggle, scroll).
   - Download Wizard Modal (toggle mode download/import, optional packs, retry preflight, submit/cancel, scroll).
   - Dynamic Island (`LB`/`RB` buka dan pindah tab `Downloads` ↔ `Settings`, navigasi kontrol panel, scroll, `B` collapse).
   - Dialog Overlay & Install Context Menu (navigasi item/tombol, confirm/cancel).
   - First-Run Setup Screen (navigasi form, pilih avatar preset, scroll, submit).
3. **Mode Input Otomatis (`Gamepad` ↔ `Pointer`) & ABXY Hint Bar:**
   - Menampilkan fokus visual yang jelas dan *bottom ABXY button prompt bar* kontekstual saat gamepad aktif digunakan, dan otomatis menghilang saat mouse bergerak nyata (`>= 8px`) atau diklik.

### Non-Tujuan (*Non-Goals*)
- Tidak menyediakan UI *custom button remapping* (layout tetap ABXY XPad).
- Tidak menyediakan *force-feedback* / rumble, kontrol gyro/IMU, atau emulasi kursor mouse dengan analog stick.
- Tidak menyediakan *on-screen virtual keyboard* (OSK) bawaan launcher; kolom teks tetap bisa difokuskan dengan `A` untuk memakai OSK sistem/touchscreen/keyboard fisik.
- Tidak menargetkan backend input Windows (XInput) atau macOS pada tahap ini.

### Anti-Tujuan (*Anti-Goals*)
- **Dilarang ada *input leak* ke launcher saat bermain game atau window tidak aktif:** Saat `running_state != RunningState::Idle` (Game Focus aktif) atau `!window.is_window_active()`, seluruh input gamepad wajib diabaikan dan state tombol tertahan wajib di-reset.
- **Dilarang ada CPU burn saat idle:** Tidak boleh ada *busy-wait loop* 100% CPU atau polling ketat saat controller diam.
- **Dilarang ada `unsafe` di kode milik launcher:** `crates/gamepad` wajib memakai `#![forbid(unsafe_code)]`.
- **Dilarang crash jika hardware/permission tidak tersedia:** Jika tidak ada gamepad, `/dev/input` dibatasi, atau `libudev` gagal di lingkungan headless/CI, service wajib terdegradasi aman (*no-op*) tanpa panic.
- **Dilarang melanggar `static_token_audit`:** Nol literal warna (`hsla(`, `rgb(`, `rgba(`) atau `px(` mandiri di luar `components/src/tokens.rs`.
- **Dilarang tombol `B` di Home Stage menutup/keluar dari aplikasi launcher secara tidak sengaja.**

---

## 3. Batasan & Keamanan Memori (*Constraints & Memory Safety*)

### Batasan Workspace
- Rust edition `2024`; seluruh dependency eksternal dideklarasikan di root `Cargo.toml` (`[workspace.dependencies]`).
- `crates/gamepad` wajib 100% **headless** (tidak bergantung pada `gpui`, `dolphin-components`, atau `dolphin-ui`).
- Seluruh teks UI (termasuk label pada `GamepadHintBar`) wajib menggunakan Bahasa Inggris yang ringkas dan profesional.
- Pengujian wajib lulus `cargo clippy --workspace --all-targets -- -D warnings` dan `cargo test --workspace` (termasuk `static_token_audit_has_no_literal_colors_or_standalone_px_outside_tokens`).

### Jaminan Keamanan Memori & Resource (*Memory Safety*)
Karena Pendekatan A memakai `gilrs` (yang di Linux memanggil `libudev` & `libc` `evdev` lewat FFI di dalam `gilrs-core`), batasan keamanan dirancang ketat:
1. **`#![forbid(unsafe_code)]` pada `crates/gamepad`:** Tidak ada `unsafe` block atau raw pointer di kode launcher sendiri; batas FFI sepenuhnya terisolasi di crate `gilrs`/`gilrs-core`.
2. **Tanpa Force-Feedback:** Tidak menggunakan API rumble/force-feedback `gilrs` (dan mematikan fitur FF bila tersedia secara opsional di versi `gilrs` yang dipilih) agar permukaan `ioctl` ke kernel tetap minimal.
3. **Bounded Channel & Backpressure (`async_channel::bounded(64)`):** Worker thread mengirim event dengan `try_send`. Jika thread UI sedang sibuk/terblokir, event berlebih di-drop daripada menumpuk RAM tanpa batas (nol risiko unbounded queue growth / OOM akibat jitter stick).
4. **Zero Heap Allocation di Hot-Path:** Tipe `GamepadCommand`, `GamepadButton`, `GamepadAxis`, `Direction`, `GamepadServiceEvent`, dan output repeat menggunakan tipe `Copy` berukuran tetap (`[Option<GamepadCommand>; 2]`), tanpa alokasi `String`/`Vec` per polling tick.
5. **Deterministic Shutdown (Zero Orphan Thread / FD Leak):** `GamepadServiceHandle` memegang `Arc<AtomicBool>` (`stop_flag`) dan `Option<std::thread::JoinHandle<()>>`. Implementasi `Drop` menyetel `stop_flag = true` dan memanggil `join()` pada thread worker sehingga `Gilrs` ter-drop bersih dan seluruh file descriptor `evdev`/`udev` tertutup rapi.
6. **Kompatibel dengan Tray Handoff (`EXIT_HIDE_TO_TRAY`):** `GamepadServiceHandle` diinisialisasi sekali di `app/src/main.rs` saat `launch_application` berjalan. Karena mekanisme Hide-to-Tray keluar penuh dari proses UI child (`std::process::exit(EXIT_HIDE_TO_TRAY)`) dan supervisor meluncurkan proses UI child baru saat dibuka kembali, tidak terjadi double-spawn thread gamepad dalam satu proses.

---

## 4. Pendekatan yang Dipertimbangkan (*Approaches*)

| Pendekatan | Ringkasan | Trade-off | Status |
|---|---|---|---|
| **A. `gilrs` (Linux `evdev` + SDL GameControllerDB + `libudev`) → `async-channel` → `RootShell` Dispatcher** | Thread worker `gilrs` ringan dengan `next_event_blocking` + state machine pure Rust di `crates/gamepad`, mengalirkan semantic `GamepadCommand` via bounded `async-channel` ke `RootShell`. | **Plus:** SDL GameControllerDB bawaan (Legion Go, ROG Ally, Steam Deck, Xbox, 8BitDo, DualSense konsisten otomatis); hotplug `libudev` matang (sudah tersedia `libudev 262` di Arch); memfilter sensor gyro/touchpad/power button handheld secara otomatis. **Minus:** Menambah dependency `gilrs` dan link sistem `libudev`. | **Dipilih** |
| **B. Pure Rust Direct Linux `evdev` + `inotify`** | Baca `/dev/input/event*` langsung dan pantau hotplug via `inotify` tanpa `libudev`. | **Plus:** Zero C library `libudev`, binary lebih kecil. **Minus:** Tidak ada GameControllerDB untuk controller pihak ketiga non-standar; perlu merawat sendiri filter kapabilitas device agar gyro/touchpad handheld tidak terbaca sebagai stick. | Ditolak |
| **C. Synthetic OS Keyboard Injection (`uinput`)** | Menerjemahkan input gamepad ke keystroke OS (`Arrow`, `Tab`, `Enter`, `Esc`). | **Minus:** Bocor lintas aplikasi di Wayland/Hyprland, butuh izin `/dev/uinput`, tidak mendukung shortcut kontekstual (`X` Settings, `Y` Check Update, `LB/RB` Island), rawan input leak ke game. | Ditolak |

**Keputusan Pengguna:** Pengguna memilih **Pendekatan A** karena dukungan ekosistem handheld Linux (hotplug, sleep/resume, filter sensor, kompatibilitas luas) paling matang dan aman dengan arsitektur isolasi thread + bounded channel di atas.

---

## 5. Desain Arsitektur `crates/gamepad` (`dolphin-gamepad`)

### Struktur Modul
```text
crates/gamepad/
├── Cargo.toml
└── src/
    ├── lib.rs            # Public exports, GamepadService, GamepadServiceHandle, GamepadFocusGate
    ├── types.rs          # GamepadButton, GamepadAxis, Direction, GamepadCommand, GamepadServiceEvent, InputMode
    ├── config.rs         # GamepadConfig (deadzone, hysteresis, repeat timings, poll timeout)
    ├── state_machine.rs  # Pure-Rust GamepadStateMachine (deadzone, hysteresis, key/scroll repeat, mapping)
    └── gilrs_worker.rs   # Linux gilrs blocking event loop + hotplug + mapping ke state machine
```

### Kontrak Tipe Publik (`types.rs`)
```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamepadButton {
    South,        // A
    East,         // B
    West,         // X
    North,        // Y
    LeftBumper,   // LB
    RightBumper,  // RB
    Select,       // View / Back
    Start,        // Menu / Start
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamepadAxis {
    LeftStickX,
    LeftStickY,
    RightStickY,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamepadCommand {
    Navigate(Direction),
    Confirm,          // A
    Back,             // B
    OpenSettings,     // X
    CheckUpdate,      // Y
    PrevTab,          // LB
    NextTab,          // RB
    OpenContextMenu,  // View / Select
    Submit,           // Menu / Start
    ScrollY(i8),      // Right Stick Y: -1 (scroll up), +1 (scroll down)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamepadServiceEvent {
    Command(GamepadCommand),
    Connected { count: usize },
    Disconnected { count: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InputMode {
    #[default]
    Pointer,
    Gamepad,
}
```

### Konfigurasi Default (`config.rs`)
- `stick_trigger_threshold`: `0.40` (sumbu Left Stick harus `|val| >= 0.40` untuk memicu arah)
- `stick_release_threshold`: `0.20` (sumbu harus kembali ke `|val| < 0.20` untuk melepas arah — mencegah *chatter* di sekitar threshold)
- `scroll_trigger_threshold`: `0.35` (sumbu Right Stick Y `|val| >= 0.35`)
- `scroll_release_threshold`: `0.15`
- `repeat_initial_delay`: `400ms` (delay awal sebelum auto-repeat navigasi D-Pad / Left Stick)
- `repeat_interval`: `120ms` (interval auto-repeat navigasi)
- `scroll_repeat_interval`: `60ms` (interval auto-repeat scroll Right Stick Y agar halus)
- `idle_wait_timeout`: `250ms` (timeout `gilrs::next_event_blocking` saat tidak ada tombol/stick ditahan sehingga thread tertidur di kernel dan hanya memeriksa `stop_flag` 4x/detik ≈ 0.0% CPU)

### Aturan State Machine (`state_machine.rs`)
1. **Axial Dominance untuk Left Stick:** Jika kedua sumbu X dan Y melewati threshold bersamaan, hanya arah dengan magnitudo absolut lebih besar yang aktif (mengurangi salah arah diagonal saat menavigasi menu vertikal/horizontal).
2. **Normalisasi Sumbu Y `gilrs`:** Pada `gilrs`, nilai positif `LeftStickY` / `RightStickY` berarti mendorong stick **ke atas** (`+1.0`), dan negatif berarti **ke bawah** (`-1.0`). State machine memetakan:
   - `LeftStickY >= +0.40` → `Direction::Up`
   - `LeftStickY <= -0.40` → `Direction::Down`
   - `RightStickY >= +0.35` → `ScrollY(-1)` (scroll ke atas)
   - `RightStickY <= -0.35` → `ScrollY(1)` (scroll ke bawah)
3. **Prioritas D-Pad vs Left Stick:** D-Pad dan Left Stick berbagi satu slot `held_nav_direction` (input terbaru menang; melepas salah satu hanya membersihkan repeat jika tidak ada sumber arah lain yang masih aktif).
4. **Reset Saat Gate Tertutup / Disconnect:** Saat `GamepadFocusGate` berpindah menjadi `blocked` atau controller aktif terputus, `reset_held_inputs()` dipanggil agar tidak ada repeat yang macet saat launcher kembali aktif.

### Focus Gate (`GamepadFocusGate`)
```rust
pub struct GamepadFocusGate {
    window_active: AtomicBool,
    game_focus_active: AtomicBool,
}
```
- `set_window_active(active: bool)` — disinkronkan dari GPUI `window.is_window_active()` + `cx.observe_window_activation(...)`.
- `set_game_focus_active(active: bool)` — disinkronkan dari `GameFocusController` (`is_game_focus_active(running_state)` / `running_state != RunningState::Idle`).
- `is_input_allowed() -> bool` — hanya bernilai `true` jika `window_active && !game_focus_active`.
- Gate diperiksa di **kedua sisi**:
  1. Di worker thread `crates/gamepad` (menghindari pengiriman event percuma saat game sedang berjalan / window tidak aktif, sekaligus men-drain event `gilrs` agar antrean OS tidak menumpuk lalu meledak sekaligus saat kembali fokus!).
  2. Di `RootShell` sebelum dispatch (sebagai pertahanan lapis kedua jika ada 1 event in-flight tepat di milidetik transisi).

---

## 6. Desain Integrasi UI & Routing `RootShell`

### Aliran Data Runtime
1. `app/src/main.rs` memanggil `GamepadService::start(GamepadConfig::default())`, memperoleh `(GamepadServiceHandle, async_channel::Receiver<GamepadServiceEvent>, Arc<GamepadFocusGate>)`.
   - `GamepadServiceHandle` disimpan tetap hidup selama siklus hidup `App` (misal di-attach pada closure lifecycle / `LauncherWindowDeps` atau global GPUI `Global` agar ter-drop rapi saat `cx.quit()`).
2. `LauncherWindowDeps` meneruskan `gamepad_rx: Option<async_channel::Receiver<GamepadServiceEvent>>` dan `gamepad_gate: Arc<GamepadFocusGate>` ke `RootShell`.
   - Konstruktor lama `RootShell::new(...)` tetap dipertahankan dengan default `gamepad_rx = None` agar seluruh test UI eksisting tetap lulus tanpa perubahan yang mematahkan kompatibilitas.
3. `RootShell` menjalankan 1 task async ringan (`cx.spawn`) yang `await` pada `gamepad_rx.recv()`. Setiap `GamepadServiceEvent::Command(cmd)`:
   - Cek `gamepad_gate.is_input_allowed()` dan `window.is_window_active()`.
   - Pindah `InputMode` ke `InputMode::Gamepad` (memicu `cx.notify()` jika berubah).
   - Dispatch `cmd` ke layer aktif berdasarkan prioritas Z-stack.
4. `RootShell` melacak pointer mouse pada root container (`on_mouse_move` dan `on_mouse_down`):
   - `on_mouse_down` langsung mengubah `InputMode` ke `InputMode::Pointer`.
   - `on_mouse_move` hanya mengubah `InputMode` ke `InputMode::Pointer` jika jarak Manhattan/Euclidean dari posisi pointer terakhir saat masuk `Gamepad` mode mencapai `>= 8.0` pixel (mencegah getaran kecil touchpad/mouse membuyarkan hint bar).

### Matriks Mapping ABXY per Permukaan UI (Urutan Prioritas)

| Prioritas | Permukaan Aktif | `D-Pad / L-Stick` | `A` (`Confirm`) | `B` (`Back`) | `X` (`OpenSettings`) | `Y` (`CheckUpdate`) | `LB / RB` (`PrevTab/NextTab`) | `View` (`OpenContextMenu`) | `Menu` (`Submit`) | `R-Stick Y` (`ScrollY`) |
|---|---|---|---|---|---|---|---|---|---|---|
| **1** | **Setup Screen** (`!setup_completed`) | Pindah fokus antar kontrol form (`name_input`, avatar presets, custom/reset avatar, `PathInput` text + `Browse`, `Complete Setup`) | Aktivasi kontrol fokus (masuk mode edit pada `TextInput`, buka file picker pada `Browse`, pilih avatar, atau submit) | Jika sedang *editing text*, keluar ke mode navigasi; selain itu no-op | — | — | — | — | `submit_setup()` | Scroll body Setup Screen |
| **2** | **Dynamic Island Expanded** | Pindah fokus seluruh item/aksi interaktif di panel aktif (`Downloads`, `Settings`, `History`, `Profile`) | Aktivasi kontrol/aksi terfokus (masuk mode edit pada `TextInput`, buka picker pada `Browse`, eksekusi aksi tombol/toggle/confirm) | Rantai prioritas: (1) Keluar mode edit teks → (2) Batalkan inline confirmation `Prefix Management` (`confirm_delete_prefix` / `confirm_delete_game_in_prefix`) → (3) Tutup dropdown aktif → (4) Collapse Island & pulihkan fokus layer bawah | — | — | Siklus 4 panel Dynamic Island: `Downloads` ↔ `Settings` ↔ `History` ↔ `Profile` | — | — | Scroll `menu_scroll` / `history_scroll` |
| **3** | **Dialog Overlay** (`!dialog_queue.is_empty()`) | Pindah fokus `Cancel` ↔ `Confirm`/`OK` | Eksekusi tombol terfokus | `cancel()` | — | — | — | — | — | — |
| **4a** | **Game Settings — In-Modal Confirm Overlay** (`pending_quality_download` / `pending_pack_removal`) | Pindah fokus `Cancel` ↔ `Confirm` | Eksekusi tombol terfokus | Batal overlay | — | — | — | — | — | — |
| **4b** | **Game Settings Modal** | `Up/Down`: cycle kontrol di tab aktif; `Left/Right`: pindah tab saat di tab bar atau pindah antar tombol sebaris (`Repair`↔`Remove`, `Text`↔`Browse`, `Close`↔`Save`) | Aktivasi kontrol fokus (toggle switch, pilih radio WuWa quality, klik tombol Install/Repair/Remove/Browse/Open Folder/Save/Close, atau masuk mode edit pada `TextInput`) | Jika sedang *editing text*, keluar ke mode navigasi dulu; selain itu tutup modal (discard unsaved) | — | — | Switch tab siklik (`Launch` ↔ `Compatibility` ↔ `Manage` ↔ `Uninstall`) | — | `save_settings()` | Scroll body tab aktif |
| **4c** | **Download Wizard Modal** | Cycle fokus antar toggle, `PathInput` (text + `Browse`), optional pack checkboxes, Retry (jika error), Cancel, Submit | Aktivasi kontrol fokus (toggle switch / toggle optional pack / `Browse` / masuk mode edit `TextInput` / Retry / Cancel / Submit) | Jika sedang *editing text*, keluar ke mode navigasi dulu; selain itu tutup modal | — | — | — | — | `submit()` | Scroll body modal |
| **5** | **Install Context Menu** (`context_menu_open`) | `Up/Down`: pindah item menu (`Launch Game`, `Game Settings`, `Move Up`, `Move Down`, `Uninstall`) | Jalankan item menu & tutup | Tutup menu | — | — | — | Tutup menu | — | — |
| **6** | **Home Stage + Sidebar** (Default) | `Up/Down`: ganti game aktif di Sidebar (wrap-around mengikuti urutan visual installed + catalog) | Eksekusi Primary CTA (`Play`/`Update`/`Download`/`Resume`/`Pause`) | Dismiss download peek (jika aktif); **tidak** quit app | Buka Game Settings (`Launch`) untuk game terinstal aktif | Trigger `Check Update` untuk game terinstal aktif | `LB`: buka Dynamic Island (`Downloads`), `RB`: buka Dynamic Island (`Settings`) | Buka `InstallContextMenu` untuk game terinstal aktif | — | — |

### Model Dua Tahap untuk `TextInput` & `PathInput` (Anti-OSK Bocor & Anti-Discard)
- **Navigasi vs. Edit Teks (`editing_text`):** Saat `InputMode::Gamepad` aktif, navigasi `D-Pad`/`L-Stick` di `SetupScreen`, `GameSettingsModal`, `DownloadGameModal`, `IslandSettingsPanel`, dan `ProfileExpanded` memindahkan sorotan fokus gamepad antar kontrol **tanpa** langsung mengaktifkan fokus ketik `TextInput` (mencegah on-screen keyboard SteamOS/Wayland muncul otomatis hanya karena melewati field).
- Menekan **`A` (`Confirm`)** pada `TextInput` masuk ke mode edit teks (`editing_text = true` + `TextInput::focus_handle().focus(window, cx)`).
- Saat `editing_text == true`, menekan **`B` (`Back`)** keluar dari mode edit teks terlebih dahulu (`editing_text = false` + blur kembali ke focus handle kontainer/modal) — **bukan** langsung menutup modal atau membuang perubahan yang belum disimpan! Menekan `B` sekali lagi (saat `editing_text == false`) baru menutup modal / collapse panel.
- **`PathInput` (`components/src/text_input/path_input.rs`):** Diperluas agar tombol **`Browse`** memiliki `FocusHandle` / target fokus sendiri dan metode `trigger_browse(window, cx)` yang dapat diaktivasi langsung dengan tombol **`A`** (sehingga pengguna handheld tanpa keyboard bisa langsung menekan `Browse` untuk membuka file/folder picker sistem).

### Detail Navigasi Kontrol di Dalam Modal & Panel
- **Game Settings Modal (`ui/src/popups/game_settings/`):**
  - Tambahkan `ScrollHandle` pada kontainer konten tab agar `ScrollY` dapat menggeser posisi scroll (`set_offset`) secara deterministik.
  - Perluas daftar kontrol fokus per tab sehingga seluruh kontrol interaktif bisa diakses tanpa mouse:
    - `Launch`: `executable_path_input` (text + `Browse`), `launch_args_input`, `env_vars_input`, WuWa `Graphics Quality` radio items (SD/HD/UHD jika game WuWa), `Close`, `Save Settings`.
    - `Compatibility`: `mangohud_toggle`, `gamemode_toggle`, `gamescope_toggle`, `gamescope_args_input`, `Close`, `Save Settings`.
    - `Manage`: `Repair Game Files Only`, `Repair Game + Audio/Quality`, tombol aksi setiap Optional Pack (`Install` atau `Repair` + `Remove`), tombol `Retry` (bila preflight error), `Open Folder` (install dir), `Open Folder` (prefix dir), `Close`, `Save Settings`.
    - `Uninstall`: `delete_game_files_toggle`, `delete_prefix_toggle`, `ack_toggle`, `Confirm Uninstall`, `Close`, `Save Settings`.
  - Indeks fokus untuk elemen dinamis (seperti daftar optional pack dan radio WuWa) dikelola menggunakan indeks terstruktur (mis. enum `SettingsFocusTarget`) yang disinkronkan saat preflight/tab berubah, dan elemen terfokus selalu menampilkan focus ring jelas berbasis `t.colors.border_focus`.
- **Download Wizard Modal (`ui/src/popups/download_wizard/`):**
  - Tambahkan `ScrollHandle` pada body modal.
  - Perluas fokus ke seluruh kontrol termasuk tombol `Browse` pada `PathInput` (`install_dir_input`, `executable_path_input` bila tampil, `prefix_dir_input`), semua checkbox Optional Packs, tombol `Retry` preflight, `Cancel`, dan `Submit`.
- **Dynamic Island (`ui/src/dynamic_island/`):**
  - Sudah memiliki `menu_scroll` dan `history_scroll` (`ScrollHandle`) yang langsung digerakkan oleh `ScrollY`.
  - Saat Dynamic Island terbuka, `LB`/`RB` mensiklus 4 panel penuh: `Menu(Downloads)` ↔ `Menu(Settings)` ↔ `History` ↔ `Profile`.
  - Cakupan penuh kontrol interaktif di setiap panel:
    - **`IslandDownloadsPanel`**: Running job (`Pause`, `Cancel`), Queued job (`Move Up`, `Move Down`, `Start Now`, `Pause`, `Cancel`), Paused job (`Resume`, `Cancel`), Completed section (`Clear History`, per-job `Remove`).
    - **`IslandSettingsPanel`**: Seluruh seksi interaktif — `Appearance` (theme/accent swatches), `After Launch` options, `Popup Notif` (`On`/`Off`), `Downloads` (`Workers`, `Speed Limit`, `Save`, `Download while playing` toggle), `Paths & Storage` (2× `PathInput` text + `Browse`, `Save Paths`), `Dolphin Proton` (install/update/reinstall/verify actions), dan `Prefix Management` (per-prefix `Delete`, per-game `Delete Data`, serta **inline destructive confirmation banners** `confirm_delete_prefix` & `confirm_delete_game_in_prefix` yang dibatalkan oleh `B` sebelum collapse Island).
    - **`HistoryExpanded`**: `Open Log Dir`, `Clear All`, serta tombol `Copy` pada setiap item riwayat notifikasi.
    - **`ProfileExpanded`**: `profile_name_input` (dengan mode dua tahap `A` edit / `B` keluar edit), avatar presets, `Choose Photo`, dan `Reset Avatar`.
- **Install Context Menu (`ui/src/home_stage/install_context_menu.rs`):**
  - Tambahkan state `selected_idx: usize` yang disorot visual saat `InputMode::Gamepad` aktif (dan di-reset ke `0` saat menu dibuka). `Up/Down` menggeser `selected_idx` secara siklik; `A` menjalankan aksi item terpilih.
- **Sidebar (`ui/src/home_stage/sidebar.rs`):**
  - Tambahkan metode `select_adjacent_game(delta: isize, cx)` yang mengikuti urutan visual persis seperti yang dirender di sidebar (semua `installs` berurutan, dilanjutkan `catalog` yang belum terinstal) dengan *wrap-around*.

---

## 7. Desain Komponen `GamepadHintBar` (`components/src/gamepad_hint_bar.rs`)

### Tampilan & Penempatan
```text
┌──────────────────────────────────────────────────────────────────────────────┐
│ [D-Pad] Switch Game   (A) Play   (X) Settings   (Y) Update   [LB/RB] Island │
└──────────────────────────────────────────────────────────────────────────────┘
```
- Hanya dirender ketika `input_mode == InputMode::Gamepad`.
- Posisi: Layer overlay bawah (`bottom-center`), non-interaktif terhadap pointer, dengan `bg(t.colors.bg_hud_pill)`, border tipis `t.colors.border_subtle`, sudut `t.radius.full` / `t.radius.lg`, dan padding berbasis `DesignTokens`.
- Posisi vertikal aman terhadap `HomeOverlaysView` bottom row: ditempatkan di tepi bawah tengah layar (atau dengan ruang bawah cukup di `1280×800`, `1920×1080`, `2560×1600`) dan menggunakan `flex_wrap` / layout compact sehingga tidak menabrak GameInfo (kiri bawah) maupun ActionBar (kanan bawah).
- **Badge Glyph Semantik (100% `DesignTokens`):**
  - `GamepadGlyph::ButtonA` → lingkaran/pill teks `"A"`, aksen warna `t.colors.success` / `t.colors.success_soft`
  - `GamepadGlyph::ButtonB` → `"B"`, aksen warna `t.colors.danger` / `t.colors.danger_soft`
  - `GamepadGlyph::ButtonX` → `"X"`, aksen warna `t.colors.info` / `t.colors.info_soft`
  - `GamepadGlyph::ButtonY` → `"Y"`, aksen warna `t.colors.warning` / `t.colors.warning_soft`
  - `GamepadGlyph::Bumpers` (`"LB/RB"`), `GamepadGlyph::DPad` (`"D-Pad"`), `GamepadGlyph::RightStick` (`"R-Stick"`), `GamepadGlyph::View` (`"View"`), `GamepadGlyph::Menu` (`"Menu"`) → pill netral `t.colors.bg_surface_elevated` + `t.colors.border_subtle` + `t.colors.text_primary`.
- Seluruh ukuran (badge height, min width, font size, gap, bottom offset, scroll step px) didefinisikan sebagai token di `components/src/tokens.rs` — **nol literal `px(...)` atau warna di file lain**.

---

## 8. Strategi Pengujian (*Testing Strategy*)

1. **Unit Test Headless `crates/gamepad` (tanpa hardware fisik):**
   - Axial deadzone & hysteresis: input `0.39` tidak trigger; `0.40` trigger sekali; tetap `0.25` tidak trigger ulang (sebelum repeat delay) dan tidak release; turun ke `0.19` release lalu naik lagi ke `0.45` trigger lagi.
   - Axial dominance: diagonal `(0.8, 0.45)` hanya menghasilkan arah horizontal.
   - Normalisasi Y-axis: `+0.6` → `Direction::Up` / `ScrollY(-1)`; `-0.6` → `Direction::Down` / `ScrollY(1)`.
   - Key-repeat & scroll-repeat: menggunakan `Instant` deterministik (`+399ms` belum repeat, `+400ms` repeat pertama, `+520ms` repeat kedua; scroll repeat setiap `60ms`).
   - `GamepadFocusGate`: memblokir saat `game_focus_active = true` atau `window_active = false`, mengizinkan saat `window_active = true && !game_focus_active`, dan membersihkan held inputs saat gate berubah ke blocked.
   - Pemetaan seluruh tombol ABXY XPad ke `GamepadCommand`.
   - Lifecycle: `Drop` pada `GamepadServiceHandle` berhenti bersih tanpa hang; backpressure `bounded(64)` aman saat penuh.
2. **Audit Token & Komponen (`components` & `app/tests/cli_and_startup.rs`):**
   - `static_token_audit_has_no_literal_colors_or_standalone_px_outside_tokens` lulus 100%.
   - Unit test penyusunan daftar hint kontekstual `GamepadHint` untuk tiap surface UI.
3. **Integration Test UI Routing (`ui/` / `app/tests/`):**
   - Routing `GamepadCommand` di `RootShell` untuk: pindah game di sidebar (wrap-around), buka/tutup Dynamic Island (`LB`/`RB`/`B`), buka/tutup `GameSettingsModal` (`X`/`B`) & pindah tab (`LB`/`RB`), buka/tutup `InstallContextMenu` (`View`/`B`), konfirmasi/batal `DialogOverlay`, pemblokiran saat `running_state == RunningState::Running`, dan transisi `InputMode::Gamepad` ↔ `InputMode::Pointer` (dengan ambang gerak mouse `8px`).

---

## 9. Hal yang Diserahkan ke Builder (*Left to the Builder*)

- Versi minor/patch terbaru crate `gilrs` yang kompatibel dengan Rust edition 2024 dan `libudev 262` pada environment ini, serta pengecekan feature flags `gilrs` agar force-feedback tidak diaktifkan/digunakan.
- Penamaan persis helper internal untuk fokus kontrol dinamis (misalnya enum `SettingsFocusTarget`, `DownloadFocusTarget`, `IslandFocusTarget`) selama seluruh kontrol interaktif pada matriks Bagian 6 dapat dinavigasi dan diaktivasi penuh dengan gamepad.
- Detail besaran piksel scroll step per `ScrollY(±1)` (disarankan sekitar `48.0..64.0` px didefinisikan di `ScaleTokens`) dan detail styling halus focus ring / hint bar selama tetap 100% menggunakan `DesignTokens`.
