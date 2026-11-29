# Dynamic Island Notification, Clock, & User Profile Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Mengimplementasikan sistem notifikasi **Dynamic Island** di tengah atas jendela pada Z-layer paling depan (posisi Idle: **Avatar User Lingkaran • Jam Lokal 24-jam • Notifikasi**, mode **ActiveToasts** maks. 3 tajam + ke-4 dst kabur, panel **HistoryExpanded** dengan audit log disk `.log` & **Open Log Dir**, serta popover **ProfileExpanded** yang tersimpan lokal), sekaligus menghapus `BackgroundControls`.

**Architecture:** Menggunakan arsitektur *Frontend-Driven Dynamic Island State & UI + File Logger XDG & Profile Persistence*. `shared/domain` memperluas `BackendEvent::Toast` dengan `detail_log: Option<String>` tanpa menambah dependensi eksternal di `dolphin-domain`; `frontend/ui_kit` menyediakan `GrabScrollContainer` (wheel + grab-drag tanpa scrollbar) serta seluruh token ukuran & blur; `frontend/ui_shell` menampung `SessionFileLogger`, `UserProfileStore`, `SessionState` terpisah (`active_toasts` vs `notification_history`), dan view `NotificationIsland` di Layer 7 `RootShell`.

**Tech Stack:** Rust (Edition 2024 Workspace), GPUI (`gpui-ce = 0.3.0`), `chrono = 0.4` (`features = ["clock"]`, offline di `Cargo.lock`), `image`, `rust-embed`, `std::sync::mpsc`.

**Spec:** [2026-11-15-dynamic-island-notifications-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-11-15-dynamic-island-notifications-design.md)

## Global Constraints

- **Nol Literal CSS di Luar `tokens.rs`:** Seluruh pemanggilan `px(...)` berdiri sendiri, warna (`hsla`/`rgb`/`rgba`), radius, durasi animasi, dan jarak wajib berasal dari `DesignTokens` (`frontend/ui_kit/src/tokens.rs`) agar lolos `static_token_audit_rejects_literal_colors_and_px_outside_tokens_file` di `frontend/app/tests/cli_and_startup.rs`.
- **Cakupan & Persistensi Toast:** Semua notifikasi (error dan info/sukses) wajib tampil di `ActiveToasts` tanpa *auto-dismiss* timer, dan tetap berada di layar sampai user klik `[X]` atau `Clear All`.
- **Kapasitas Visual Toast:** Maksimal `3` toast terbaru tampil tajam (`opacity = 1.0`, `blur = 0`); indeks `>= 3` (terlama) bertumpuk di bawah kartu ke-3 menggunakan `Styled::blur(t.scale.toast_stack_blur())` (`6.0px`).
- **Scroll Tanpa Scrollbar:** Area toast panjang (`toast_card_max_height_px = 96.0`) dan daftar history (`island_history_max_height_px = 420.0`) memakai `GrabScrollContainer` (mouse wheel + grab-drag threshold `4.0px`) tanpa *scrollbar*.
- **Anti-Loop Rekursif:** Gagal menulis `.log` atau klik `Copy` **dilarang** memicu `push_toast` baru; kegagalan disk cukup dicatat ke stderr sekali, sedangkan tombol `Copy` memberi feedback inline `"Copied ✓"` selama `1.5` detik.
- **Standar Waktu & File:** UI Clock menampilkan waktu lokal perangkat 24-jam `HH:MM` via `chrono::Local` (`cx.notify()` hanya saat menit berubah); audit file `.log` memakai UTC ISO-8601 (`%Y-%m-%dT%H:%M:%SZ`) di `dolphin-YYYY-MM-DD.log` dengan rotasi `5 MiB` (`.prev.log`) dan retensi maksimal `7` file; custom avatar di-resize proporsional maksimal `256x256` PNG (`avatar-<ms>.png`) di folder profil XDG.
- **Pass-Through Layer 7:** Wrapper luar Layer 7 di `RootShell` memakai `HitboxBehavior::Normal` agar klik di luar kapsul/panel Island tembus ke layer bawahnya.
- **Kualitas Kompilasi:** `cargo test --workspace` dan `cargo clippy --workspace --all-targets -- -D warnings` harus bersih 0 warning.

## Review Focus

1. **Impor file korup / non-gambar saat `"Choose Photo..."`:** `UserProfileStore::import_custom_avatar` wajib menolak file non-gambar tanpa menimpa/merusak profil aktif, lalu UI menampilkan error notification ber-`detail_log` penyebab kegagalan — diuji di **Task 4** & **Task 5**.
2. **File avatar custom terhapus eksternal sebelum startup ulang:** `UserProfileStore::load` wajib otomatis fallback aman ke `ProfileAvatar::DefaultInitial` tanpa panic atau blank texture — diuji di **Task 4**.
3. **Burst 10+ error bersamaan atau direktori `.log` read-only / gagal ditulis:** Thread penulis latar `SessionFileLogger` tidak memblokir thread UI, rotasi & retensi berjalan aman, dan kegagalan I/O tidak memicu loop toast error rekursif — diuji di **Task 4** & **Task 5**.
4. **Konflik klik tombol (`Copy`/`[X]`) vs drag scroll & pointer lepas di luar kotak:** `GrabScrollContainer` hanya mengaktifkan `dragging` setelah melebihi `toast_drag_threshold_px` (`4.0px`), tombol aksi memanggil `cx.stop_propagation()`, dan `on_mouse_move_all`/`on_mouse_up_all` memastikan drag tidak macet jika kursor meninggalkan area kartu — diuji di **Task 3** & **Task 5**.
5. **Prioritas tombol `Esc` ketika popup/dialog terbuka di bawah Island (`HistoryExpanded` / `ProfileExpanded`):** Menekan `Esc` menutup mode expanded Dynamic Island terlebih dahulu tanpa menutup modal di bawahnya maupun menghapus toast persisten — diuji di **Task 6**.

---

### Task 1: Perluasan Kontrak `BackendEvent::Toast` & Dependensi Workspace `chrono`

**Files:**
- Modify: `Cargo.toml`
- Modify: `shared/domain/src/events.rs`
- Modify: `shared/domain/tests/domain_models.rs`
- Modify: `backend/mock/src/lib.rs`
- Modify: `backend/mock/tests/mock_scenarios.rs`
- Modify: `frontend/ui_shell/Cargo.toml`
- Modify: `frontend/ui_shell/src/state/dispatcher.rs`
- Modify: `frontend/ui_shell/tests/store_and_assets.rs`
- Modify: `frontend/ui_shell/tests/reactive_gpui.rs`

**Interfaces:**
- Produces:
  - `BackendEvent::Toast { message: String, is_error: bool, detail_log: Option<String> }`
  - `BackendEvent::info_toast(message: impl Into<String>) -> Self`
  - `BackendEvent::error_toast(message: impl Into<String>, detail_log: impl Into<String>) -> Self`
  - `chrono` tersedia sebagai workspace dependency untuk `dolphin-ui-shell` (`dolphin-domain` tetap 0 external dependencies).

- [ ] **Step 1: Tulis unit test gagal pada `shared/domain/tests/domain_models.rs`**

```rust
let info = BackendEvent::info_toast("Sync ok");
assert_eq!(
    info,
    BackendEvent::Toast {
        message: "Sync ok".into(),
        is_error: false,
        detail_log: None,
    }
);

let err = BackendEvent::error_toast("Install failed", "module=install code=E_HASH");
assert_eq!(
    err,
    BackendEvent::Toast {
        message: "Install failed".into(),
        is_error: true,
        detail_log: Some("module=install code=E_HASH".into()),
    }
);
```

- [ ] **Step 2: Jalankan test domain untuk memverifikasi kegagalan kompilasi**

Run: `cargo test -p dolphin-domain`
Expected: FAIL karena `BackendEvent::info_toast`, `error_toast`, dan field `detail_log` belum ada.

- [ ] **Step 3: Tambah `chrono` di root `Cargo.toml` & `frontend/ui_shell/Cargo.toml` serta perluas `BackendEvent::Toast` di `shared/domain/src/events.rs`**

- Di `Cargo.toml` bagian `[workspace.dependencies]`, tambahkan:
  `chrono = { version = "0.4", default-features = false, features = ["clock"] }`
- Di `frontend/ui_shell/Cargo.toml`, tambahkan `chrono = { workspace = true }`.
- Di `shared/domain/src/events.rs`, tambahkan `detail_log: Option<String>` pada `BackendEvent::Toast`, lalu implementasikan `pub fn info_toast(message: impl Into<String>) -> Self` dan `pub fn error_toast(message: impl Into<String>, detail_log: impl Into<String>) -> Self`.

- [ ] **Step 4: Perbarui konstruktor dan pencocokan `BackendEvent::Toast` di `backend/mock`, `dispatcher.rs`, dan test terkait**

- Perbarui seluruh pemanggil `BackendEvent::Toast` di `backend/mock/src/lib.rs` (gunakan `info_toast` untuk toast non-error, dan `error_toast` dengan detail konteks teknis pada jalur error mock seperti validasi URL/path/gagal hapus) dan `backend/mock/tests/mock_scenarios.rs`.
- Perbarui `frontend/ui_shell/src/state/dispatcher.rs` (sementara teruskan `message, is_error` dan `_detail_log`, hingga Task 4 memasang `push_notification`), `frontend/ui_shell/tests/store_and_assets.rs`, dan `frontend/ui_shell/tests/reactive_gpui.rs` (`detail_log: ..`).

- [ ] **Step 5: Jalankan seluruh test domain, mock, dan UI shell untuk memverifikasi kelulusan**

Run: `cargo test -p dolphin-domain -p dolphin-backend-mock -p dolphin-ui-shell`
Expected: PASS pada semua test yang sudah ada + test baru `BackendEvent::{info_toast, error_toast}`.

- [ ] **Step 6: Commit**

```bash
git add Cargo.toml shared/domain backend/mock frontend/ui_shell
git commit -m "feat(domain): add optional detail_log to BackendEvent::Toast and chrono workspace dep"
```

---

### Task 2: Aset Ikon SVG Baru & Token Desain Dynamic Island (`ui_kit/tokens.rs`)

**Files:**
- Create: `assets/icons/bell.svg`
- Create: `assets/icons/copy.svg`
- Create: `assets/icons/user.svg`
- Modify: `frontend/ui_kit/src/tokens.rs`
- Modify: `frontend/ui_shell/src/views/home_overlays.rs:1055-1059`

**Interfaces:**
- Produces:
  - Aset tertanam `"icons/bell.svg"`, `"icons/copy.svg"`, `"icons/user.svg"` (viewBox `0 0 24 24`, `stroke="currentColor"`, `stroke-width="2"`).
  - Token `ScaleTokens` pada `DesignTokens`: `island_idle_width()`, `island_pill_height()`, `island_toast_width()`, `island_expanded_width()`, `island_history_max_height()`, `toast_card_max_height()`, `toast_stack_blur()`, `island_backdrop_blur()`, `toast_stack_peek_offset()`, `toast_stack_inset_step()`, `toast_drag_threshold()`, `island_enter_offset()`, `avatar_sm()`, `avatar_preset()`, `avatar_lg()` beserta field `*_px`.
  - Penghapusan token mati `hud_top_clearance_px` & `hud_toast_bottom_offset_px`.

- [ ] **Step 1: Tulis unit test gagal di `frontend/ui_kit/src/tokens.rs`**

Tambahkan asersi di unit test `derived_scales_radii_and_motion_durations_are_consistent` (gantikan asersi `hud_top_clearance_px` dan `hud_toast_bottom_offset_px`) yang memverifikasi:
```rust
assert_eq!(t.scale.island_idle_width_px, 260.0);
assert_eq!(t.scale.island_pill_height_px, 38.0);
assert!(t.scale.island_idle_width_px < t.scale.island_toast_width_px);
assert!(t.scale.island_toast_width_px < t.scale.island_expanded_width_px);
assert_eq!(t.scale.island_history_max_height_px, 420.0);
assert_eq!(t.scale.toast_card_max_height_px, 96.0);
assert_eq!(t.scale.toast_stack_blur_px, 6.0);
assert_eq!(t.scale.island_backdrop_blur_px, 16.0);
assert_eq!(t.scale.toast_drag_threshold_px, 4.0);
assert_eq!(t.scale.avatar_sm_px, 26.0);
assert_eq!(t.scale.avatar_preset_px, 36.0);
assert_eq!(t.scale.avatar_lg_px, 64.0);
```

- [ ] **Step 2: Jalankan test `dolphin-ui-kit` untuk memastikan gagal**

Run: `cargo test -p dolphin-ui-kit tokens`
Expected: FAIL karena field-field token Dynamic Island belum didefinisikan.

- [ ] **Step 3: Buat 3 file SVG (`bell.svg`, `copy.svg`, `user.svg`) di `assets/icons/`**

Samakan struktur header SVG dengan `assets/icons/folder.svg` (`width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"`).

- [ ] **Step 4: Perbarui `ScaleTokens` di `frontend/ui_kit/src/tokens.rs` & bersihkan `hud_top_clearance` di `home_overlays.rs`**

- Tambah 15 field `*_px` (`island_idle_width_px: 260.0`, `island_pill_height_px: 38.0`, `island_toast_width_px: 420.0`, `island_expanded_width_px: 480.0`, `island_history_max_height_px: 420.0`, `toast_card_max_height_px: 96.0`, `toast_stack_blur_px: 6.0`, `island_backdrop_blur_px: 16.0`, `toast_stack_peek_offset_px: 8.0`, `toast_stack_inset_step_px: 12.0`, `toast_drag_threshold_px: 4.0`, `island_enter_offset_px: 8.0`, `avatar_sm_px: 26.0`, `avatar_preset_px: 36.0`, `avatar_lg_px: 64.0`) beserta `pub const fn <nama>(&self) -> Pixels`.
- Hapus `hud_top_clearance_px`, `hud_top_clearance()`, `hud_toast_bottom_offset_px`, dan `hud_toast_bottom_offset()`.
- Di `frontend/ui_shell/src/views/home_overlays.rs:1056-1058`, ganti `.child(div().pt(t.scale.hud_top_clearance()).child(session_status))` menjadi `.child(session_status)`.

- [ ] **Step 5: Jalankan test `ui_kit`, `ui_shell`, dan audit statis token di `cli_and_startup.rs`**

Run: `cargo test -p dolphin-ui-kit && cargo test -p dolphin-launcher --test cli_and_startup static_token_audit`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add assets/icons/bell.svg assets/icons/copy.svg assets/icons/user.svg frontend/ui_kit/src/tokens.rs frontend/ui_shell/src/views/home_overlays.rs
git commit -m "feat(ui_kit): add Dynamic Island scale tokens, bell/copy/user icons, remove stale HUD offsets"
```

---

### Task 3: Komponen `GrabScrollContainer` di `dolphin-ui-kit` (Wheel + Grab-Drag Tanpa Scrollbar)

**Files:**
- Modify: `frontend/ui_kit/Cargo.toml`
- Create: `frontend/ui_kit/src/grab_scroll.rs`
- Modify: `frontend/ui_kit/src/lib.rs`
- Create: `frontend/ui_kit/tests/grab_scroll.rs`

**Interfaces:**
- Produces:
  - `pub struct GrabDragState { pub pressed: bool, pub dragging: bool, pub anchor_y: f32, pub start_offset_y: f32 }`
  - `pub fn clamp_scroll_y(offset_y: f32, max_offset_y: f32) -> f32`
  - `pub fn exceeds_drag_threshold(delta_y: f32, threshold_px: f32) -> bool`
  - `pub struct GrabScrollContainer` dengan builder `new(id: impl Into<ElementId>, handle: ScrollHandle, drag_state: Rc<RefCell<GrabDragState>>)`, `max_height(Pixels)`, `child(impl IntoElement)`, `children(impl IntoIterator<Item = impl IntoElement>)`, serta `impl RenderOnce`.

- [ ] **Step 1: Tulis unit test & GPUI headless test gagal di `frontend/ui_kit/tests/grab_scroll.rs`**

Tulis test yang memverifikasi:
1. `clamp_scroll_y`: offset positif diklamp ke `0.0`, offset terlalu negatif diklamp ke `-max_offset_y.max(0.0)`, dan ketika `max_offset_y <= 0.0` hasil selalu `0.0`.
2. `exceeds_drag_threshold`: perpindahan `3.9` dengan threshold `4.0` bernilai `false`; `-4.0` dan `4.5` bernilai `true`.
3. GPUI headless test (`gpui_platform::headless()`): membuka window, merender `GrabScrollContainer` berisi 10 baris melebihi `max_height`, melakukan *mouse down -> move kecil `2px`* tanpa mengaktifkan `dragging` atau menggeser scroll; melakukan *mouse down -> drag vertikal `-40px` melewati batas kartu lalu `mouse up` di luar elemen* memperbarui `ScrollHandle::offset().y` secara negatif (dalam batas `[-max_offset.y, 0.0]`) dan mereset `pressed == false && dragging == false`.

- [ ] **Step 2: Jalankan test `grab_scroll` untuk memastikan gagal**

Run: `cargo test -p dolphin-ui-kit --test grab_scroll`
Expected: FAIL karena modul `grab_scroll` (dan dev-dep `gpui_platform`) belum ada.

- [ ] **Step 3: Tambah `gpui_platform = { workspace = true }` ke `[dev-dependencies]` `frontend/ui_kit/Cargo.toml`, implementasikan `GrabScrollContainer`, dan ekspor di `frontend/ui_kit/src/lib.rs`**

- Implementasikan `GrabDragState`, `clamp_scroll_y`, `exceeds_drag_threshold`, dan `GrabScrollContainer` (`#[derive(IntoElement)]` via `RenderOnce`).
- Gunakan `.id(self.id).w_full().overflow_y_scroll().track_scroll(&self.handle)` dan `.max_h(...)` bila diset.
- Pasang `on_mouse_down(MouseButton::Left, ...)` menyimpan `anchor_y` & `start_offset_y`, `on_mouse_move_all(...)` mengecek `pressed && event.pressed_button == Some(MouseButton::Left)` + `t.scale.toast_drag_threshold_px` (`t.scale.pixels(clamped)` ke `handle.set_offset(point(Pixels::ZERO, ...))`), serta `on_mouse_up_all(...)` mereset `pressed = false; dragging = false` pada `MouseButton::Left`.
- Atur cursor `CursorStyle::ClosedHand` saat `dragging`, atau `CursorStyle::OpenHand` saat `handle.max_offset().y > Pixels::ZERO`.
- Nol literal `px(...)` / warna literal; semua dari `cx.tokens()`.

- [ ] **Step 4: Jalankan test `grab_scroll` dan audit token statis**

Run: `cargo test -p dolphin-ui-kit && cargo test -p dolphin-launcher --test cli_and_startup static_token_audit`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add frontend/ui_kit/Cargo.toml frontend/ui_kit/src/grab_scroll.rs frontend/ui_kit/src/lib.rs frontend/ui_kit/tests/grab_scroll.rs
git commit -m "feat(ui_kit): add GrabScrollContainer with wheel and thresholded drag scrolling"
```

---

### Task 4: `SessionFileLogger`, `UserProfileStore`, & Pembaruan `SessionState` (`ui_shell/src/state`)

**Files:**
- Create: `frontend/ui_shell/src/state/logger.rs`
- Create: `frontend/ui_shell/src/state/profile.rs`
- Modify: `frontend/ui_shell/src/state/session.rs`
- Modify: `frontend/ui_shell/src/state/dispatcher.rs`
- Modify: `frontend/ui_shell/src/state/mod.rs`
- Modify: `frontend/ui_shell/tests/store_and_assets.rs`
- Create: `frontend/ui_shell/tests/logger_and_profile.rs`

**Interfaces:**
- Produces di `state::logger`:
  - `pub fn resolve_log_dir() -> PathBuf`
  - `pub struct SessionLogRecord { pub timestamp_epoch_secs: u64, pub is_error: bool, pub source: String, pub summary: String, pub detail_log: Option<String> }`
  - `pub struct SessionFileLogger` (`init(dir: PathBuf, backend_label: impl Into<String>) -> Self`, `log_dir(&self) -> &Path`, `current_log_file(&self) -> &Path`, `record(&self, rec: SessionLogRecord)`, `flush(&self)`)
  - `pub fn format_copyable_log(toast: &ToastNotification, log_file: Option<&Path>) -> String`
- Produces di `state::profile`:
  - `pub fn resolve_profile_dir() -> PathBuf`
  - `pub enum ProfileAvatar { DefaultInitial, EmbeddedPreset(String), CustomFile(PathBuf) }`
  - `pub struct UserProfile { pub display_name: String, pub avatar: ProfileAvatar }`
  - `pub struct UserProfileStore` (`new(dir: PathBuf)`, `load(&self) -> UserProfile`, `save(&self, profile: &UserProfile) -> Result<(), String>`, `import_custom_avatar(&self, source_path: &Path, profile: &mut UserProfile) -> Result<PathBuf, String>`, `reset_avatar(&self, profile: &mut UserProfile) -> Result<(), String>`)
- Produces di `state::session`:
  - `ToastNotification` (`id`, `message`, `detail_log`, `source`, `is_error`, `created_at`, `created_at_epoch_secs`)
  - `SessionState` (`active_toasts`, `notification_history`, `unread_count`, `user_profile`, `log_dir_path`, `with_file_logger`, `push_toast`, `push_notification`, `dismiss_active_toast`, `clear_active_toasts`, `clear_history`, `mark_all_read`, `set_user_profile`, `current_log_file() -> Option<PathBuf>`, `unread_has_error() -> bool`, `apply_bootstrap` yang tidak mereset state notifikasi/profil/logger).

- [ ] **Step 1: Tulis test gagal di `frontend/ui_shell/tests/logger_and_profile.rs` dan perbarui asersi `store_and_assets.rs`**

Di `logger_and_profile.rs`, tulis test mencakup seluruh Review Focus 1–3:
1. `session_file_logger_writes_header_records_and_flushes_to_disk`: init ke temp dir, catat record INFO + ERROR dengan `detail_log`, panggil `flush()`, verifikasi file `dolphin-YYYY-MM-DD.log` memuat Session Header (`Version`, `OS`, `Arch`, `Backend`) + baris `[ERROR]` + `Detail:`.
2. `session_file_logger_rotates_on_size_and_enforces_max_7_files`: uji rotasi ke `.prev.log` ketika batas ukuran tercapai (parameter/helper internal testable untuk threshold rotasi) dan pemangkasan jumlah file log harian `<= 7`.
3. `session_file_logger_handles_unwritable_dir_without_panic_or_loop`: arahkan ke path yang menunjuk sebuah file biasa (gagal `create_dir_all`), kirim record, `flush()`, pastikan tidak panic dan tidak mendorong toast ke `SessionState`.
4. `user_profile_store_roundtrip_import_downscale_reset_and_missing_fallback`:
   - `save` & `load` `profile.conf` mempertahankan `display_name` dan `EmbeddedPreset`.
   - `import_custom_avatar` membaca file PNG `600x400`, menghasilkan file PNG `<= 256x256` di `profile_dir`, impor kedua menghapus file `avatar-*.png` lama, `reset_avatar` membersihkan file custom & kembali ke `DefaultInitial`.
   - Impor file teks/korup (`not-an-image.txt`) mengembalikan `Err(...)` dan membiarkan `UserProfile` sebelumnya tidak berubah.
   - Hapus file custom `.png` di disk lalu `load()` -> otomatis fallback aman ke `ProfileAvatar::DefaultInitial`.
5. `session_state_separates_active_and_history_preserves_across_bootstrap_and_formats_copy`:
   - `push_notification` menyisipkan terbaru di indeks `0` untuk `active_toasts` dan `notification_history` + menaikkan `unread_count`.
   - `dismiss_active_toast` & `clear_active_toasts` menghapus `active_toasts` tetapi **mempertahankan** `notification_history`.
   - `clear_history` mengosongkan `notification_history` dan `unread_count = 0`.
   - `apply_bootstrap` tidak menghapus `active_toasts`, `notification_history`, `user_profile`, maupun logger.
   - `format_copyable_log` memuat timestamp UTC, level, source, summary, `Detail:`, dan jalur file `.log`.
- Perbarui `frontend/ui_shell/tests/store_and_assets.rs:206-218` untuk memakai `detail_log: None`, `session.active_toasts`, dan `session.notification_history`.

- [ ] **Step 2: Jalankan test untuk verifikasi kegagalan awal**

Run: `cargo test -p dolphin-ui-shell --test logger_and_profile --test store_and_assets`
Expected: FAIL karena `logger.rs`, `profile.rs`, dan field baru `SessionState` belum ada.

- [ ] **Step 3: Implementasikan `state/logger.rs` & `state/profile.rs`**

- `state/logger.rs`:
  - `resolve_log_dir`: `DOLPHIN_LOG_DIR` -> `$XDG_STATE_HOME/dolphin-launcher/logs` -> `$HOME/.local/state/dolphin-launcher/logs` -> `std::env::temp_dir().join("dolphin-launcher/logs")`.
  - Background thread (`std::sync::mpsc`) dengan kapasitas buffer/rotasi `MAX_LOG_FILE_BYTES = 5 * 1024 * 1024`, `MAX_LOG_FILES = 7`, helper `write_record` yang memakai `chrono::DateTime::from_timestamp(...)` -> `%Y-%m-%dT%H:%M:%SZ`, plus `format_copyable_log`.
- `state/profile.rs`:
  - `resolve_profile_dir`: `DOLPHIN_PROFILE_DIR` -> `$XDG_CONFIG_HOME/dolphin-launcher` -> `$HOME/.config/dolphin-launcher` -> `std::env::temp_dir().join("dolphin-launcher/profile")`.
  - Parser & penulis key-value UTF-8 aman (`profile.conf`), downscale via crate `image` (`thumbnail(256, 256)` + `save_with_format(..., ImageFormat::Png)`), sanitasi ekstensi/baca, cleanup file `avatar-*.png` lama saat ganti/reset.

- [ ] **Step 4: Perbarui `state/session.rs`, `state/dispatcher.rs`, dan `state/mod.rs`**

- Terapkan struktur `ToastNotification` dan `SessionState` baru, hubungkan `SessionFileLogger` ke `push_notification`, teruskan `detail_log` di `dispatcher.rs` dengan `source = "backend"`.
- Perbarui panggilan `dismiss_toast` bila masih ada di test/kode menjadi `dismiss_active_toast`.

- [ ] **Step 5: Jalankan test unit & clippy crate `dolphin-ui-shell`**

Run: `cargo test -p dolphin-ui-shell && cargo clippy -p dolphin-ui-shell --all-targets -- -D warnings`
Expected: PASS dengan 0 warning.

- [ ] **Step 6: Commit**

```bash
git add frontend/ui_shell/src/state frontend/ui_shell/tests/logger_and_profile.rs frontend/ui_shell/tests/store_and_assets.rs
git commit -m "feat(state): add SessionFileLogger, UserProfileStore, and active/history notification separation"
```

---

### Task 5: View `NotificationIsland` (4 Mode, Jam Lokal `HH:MM`, Copy, Open Log Dir, Blurred Stack, & Animasi)

**Files:**
- Create: `frontend/ui_shell/src/views/notification_island.rs`
- Modify: `frontend/ui_shell/src/views/mod.rs`
- Create: `frontend/ui_shell/tests/notification_island.rs`

**Interfaces:**
- Produces:
  - `pub enum IslandMode { IdlePill, ActiveToasts, HistoryExpanded, ProfileExpanded }`
  - `pub type LogDirOpener = Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>;`
  - `pub type ClipboardWriter = Arc<dyn Fn(&str, &mut App) + Send + Sync>;`
  - `pub type AvatarPathPrompt = Arc<dyn Fn(&mut App) -> async_channel::Receiver<Option<PathBuf>> + Send + Sync>;`
  - `pub fn default_open_log_dir(dir: &Path) -> Result<(), String>`
  - `pub fn default_write_clipboard(text: &str, cx: &mut App)`
  - `pub fn default_prompt_avatar_path(cx: &mut App) -> async_channel::Receiver<Option<PathBuf>>` *(membungkus `cx.prompt_for_paths`)*
  - `pub fn format_local_clock_hm(now: chrono::DateTime<chrono::Local>) -> String` dan `format_local_date_tooltip(now: chrono::DateTime<chrono::Local>) -> String`
  - `pub struct NotificationIsland`:
    - `new(session: Entity<SessionEntity>, profile_store: UserProfileStore, cx: &mut Context<Self>) -> Self`
    - `with_log_dir_opener(self, opener: LogDirOpener) -> Self`
    - `with_clipboard_writer(self, writer: ClipboardWriter) -> Self`
    - `with_avatar_prompt(self, prompt: AvatarPathPrompt) -> Self`
    - `mode(&self, cx: &App) -> IslandMode`
    - `open_history(&mut self, cx: &mut Context<Self>)`
    - `open_profile(&mut self, cx: &mut Context<Self>)`
    - `collapse_if_expanded(&mut self, cx: &mut Context<Self>) -> bool`
    - `trigger_open_log_dir(&mut self, cx: &mut Context<Self>)`
    - `copy_notification_log(&mut self, id: u64, cx: &mut Context<Self>)`
    - `choose_custom_avatar(&mut self, cx: &mut Context<Self>)`
    - `select_preset_avatar(&mut self, asset_path: &str, cx: &mut Context<Self>)`
    - `reset_profile_avatar(&mut self, cx: &mut Context<Self>)`

- [ ] **Step 1: Tulis suite test headless GPUI gagal di `frontend/ui_shell/tests/notification_island.rs` (`gpui_platform::headless()`)**

Cakup seluruh skenario kritis:
1. `idle_mode_renders_avatar_clock_and_notification_bell_without_overlap`:
   - `NotificationIsland` dimulai dalam `IslandMode::IdlePill`, menampilkan jam format `HH:MM`, avatar lingkaran, dan tombol bell.
2. `active_toasts_stack_shows_three_sharp_and_blurs_fourth_plus_with_promotion_and_copy`:
   - Dorong 5 toast (`3` info + `2` error ber-`detail_log`), verifikasi `mode == IslandMode::ActiveToasts`, tetap merender header avatar + jam, 3 kartu atas tampil normal, indeks `>= 3` terhitung di deck kabur (`"+2 older"`), klik `[X]` pada kartu teratas mempromosikan toast ke-4 ke posisi terlihat tanpa menghapus `notification_history`.
   - Klik tombol **Copy** pada error toast -> spy `ClipboardWriter` (karena clipboard headless OS bernilai stub) menerima ringkasan + `detail_log` lengkap + timestamp UTC dan **tidak** menambah jumlah toast/history.
   - Uji aksi di dalam `GrabScrollContainer` tetap dapat diklik (Review Focus 4).
3. `history_expanded_opens_log_dir_clears_active_and_clears_history`:
   - Klik tombol Bell -> masuk `HistoryExpanded` & reset `unread_count = 0`.
   - Klik `Open Log Dir` -> spy `LogDirOpener` terpanggil sekali dengan path `session.log_dir_path` yang valid.
   - Verifikasi `Clear All` menghapus `active_toasts` namun mempertahankan history; `Clear History` mengosongkan `notification_history`.
4. `profile_expanded_imports_photo_via_prompt_selects_preset_rejects_corrupt_and_resets`:
   - Klik Avatar -> masuk `ProfileExpanded`; edit nama tampilan via `TextInput`; panggil `choose_custom_avatar` menggunakan mock `AvatarPathPrompt` yang mengirimkan PNG nyata -> `user_profile.avatar` berubah menjadi `ProfileAvatar::CustomFile(...)`.
   - Suplai file korup lewat mock `AvatarPathPrompt` -> memunculkan error toast dengan `detail_log`, avatar valid tidak rusak (Review Focus 1).
   - Pilih preset (`game_icons/genshin.png`) lalu klik Reset -> kembali ke `ProfileAvatar::DefaultInitial`.

- [ ] **Step 2: Jalankan test `notification_island` untuk memastikan gagal**

Run: `cargo test -p dolphin-ui-shell --test notification_island`
Expected: FAIL karena `views/notification_island.rs` belum ada.

- [ ] **Step 3: Implementasikan `NotificationIsland` di `frontend/ui_shell/src/views/notification_island.rs` & ekspor di `views/mod.rs`**

- **Clock Timer & Tooltip:** Task ringan `cx.spawn` berloop `Duration::from_secs(1)` yang memanggil `cx.notify()` hanya bila `(hour, minute)` berbeda dari nilai terakhir; teks jam dibungkus `Entity<TooltipWrapper>` (`TooltipPlacement::Bottom`) yang diperbarui tanggalnya lewat `set_text`.
- **Avatar Renderer Helper (Single Shared Path):** Satu helper `render_avatar_circle(profile: &UserProfile, size: Pixels, border_color: Hsla, t: &DesignTokens)` dipakai konsisten di `IdlePill`, header `ActiveToasts`, `ProfileExpanded` preview (`avatar_lg`), dan preset (`avatar_preset`).
- **Toast Stack & Deck Blur + Animasi:**
  - Header konsisten (`Avatar` + `HH:MM` di kiri, `Bell + badge` & `Clear All` di kanan).
  - Indeks `0..3` dalam kartu tajam dengan `GrabScrollContainer` berbatas `toast_card_max_height()`, tombol `Copy` pada `is_error`, tombol `[X]` dengan `cx.stop_propagation()`.
  - Indeks `3..5` (maks 2 layer) dalam tumpukan deck kabur memakai `.blur(t.scale.toast_stack_blur())`, inset simetris (`toast_stack_inset_step()`), `toast_stack_peek_offset()`, opacity menurun, dan chip `"+N older"`.
  - Lacak `previous_slot_by_id` + `promoted_toasts` + `mode_transition_id` untuk menganimasikan transisi mode dan promosi kartu ke-4 (`blur -> 0px`, `opacity -> 1.0`, slide ke atas) memakai `with_animation(..., ease_out_quint)`.
- **Profile Popover:**
  - `TextInput` nama tampilan disinkronkan via `on_change` / blur ke `SessionEntity` & `UserProfileStore`.
  - `"Choose Photo..."` memanggil `(self.avatar_prompt)(cx)` (default memanggil `cx.prompt_for_paths`) lalu `profile_store.import_custom_avatar(...)`; bila gagal, dorong `push_notification("ui::profile", "Failed to load profile photo", Some(err), true)`.
  - Preset bawaan (`Default` + `assets/game_icons/{genshin,hsr,zzz,wuwa,endfield}.png`) dan `"Reset Default"`.
- **Overlay Hygiene:** Kontainer aktif memakai `.occlude()` dan `.on_mouse_down_out(...)` untuk menutup `HistoryExpanded` / `ProfileExpanded` saat user mengklik di luar Island. Seluruh nilai piksel & warna memakai `DesignTokens` (`t.scale.*`, `t.radius.*`, `t.colors.*`).

- [ ] **Step 4: Jalankan test `notification_island`, seluruh `ui_shell`, dan audit statis token**

Run: `cargo test -p dolphin-ui-shell && cargo test -p dolphin-launcher --test cli_and_startup static_token_audit`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add frontend/ui_shell/src/views/notification_island.rs frontend/ui_shell/src/views/mod.rs frontend/ui_shell/tests/notification_island.rs
git commit -m "feat(ui_shell): implement NotificationIsland with clock, profile editor, blurred toast stack, and history"
```

---

### Task 6: Integrasi `RootShell` Layer 7, Penghapusan `BackgroundControls`, & Startup Wiring (`frontend/app`)

**Files:**
- Delete: `frontend/ui_shell/src/views/background_controls.rs`
- Modify: `frontend/ui_shell/src/views/mod.rs`
- Modify: `frontend/ui_shell/src/views/root_shell.rs`
- Modify: `frontend/app/src/lib.rs`
- Modify: `frontend/app/src/main.rs`
- Modify: `frontend/ui_shell/tests/reactive_gpui.rs`
- Modify: `frontend/app/tests/cli_and_startup.rs`

**Interfaces:**
- Produces:
  - `RootShell::notification_island(&self) -> &Entity<NotificationIsland>`
  - `RootShell::new_with_profile_store(backend: Arc<dyn LauncherBackend>, navigation: Entity<NavigationEntity>, library: Entity<LibraryEntity>, queue: Entity<QueueUiEntity>, runners: Entity<RunnersEntity>, session: Entity<SessionEntity>, background_cache: Arc<Mutex<BackgroundCache>>, profile_store: UserProfileStore, cx: &mut Context<Self>) -> Self` *(sementara `RootShell::new(...)` tetap mempertahankan tanda tangan eksisting dan mendelegasikan ke `UserProfileStore::new(resolve_profile_dir())`)*
  - `dolphin_app::create_configured_session_state(log_dir: PathBuf, profile_dir: PathBuf, backend_label: &str) -> SessionState` di `frontend/app/src/lib.rs`

- [ ] **Step 1: Tulis test integrasi gagal di `frontend/ui_shell/tests/reactive_gpui.rs` & `frontend/app/tests/cli_and_startup.rs`**

- Di `reactive_gpui.rs`:
  - Tambahkan verifikasi bahwa `RootShell` memiliki `notification_island()`, menerima event `BackendEvent::Toast { message, is_error: true, detail_log: Some(...) }`, dan menampilkannya di Island.
  - Uji **Review Focus 5 (Prioritas `Esc`)**: buka `ActivePopup::Settings` (`PopupModalHost`) DAN expand `NotificationIsland` (`open_history`), kirim `escape` keystroke pada `RootShell` -> Island menutup panel history kembali normal, SEMENTARA `navigation.read(cx).popup` **tetap** `ActivePopup::Settings` (tidak ikut tertutup!). Kirim `escape` kedua kali -> barulah `ActivePopup::Settings` tertutup, dan toast aktif tetap ada (persisten).
- Di `cli_and_startup.rs`:
  - Tambahkan test verifikasi fungsi helper inisialisasi sesi startup di `dolphin_app` membuat `SessionState` dengan `log_dir_path` sesuai `DOLPHIN_LOG_DIR` / argumen path dan menulis header file `.log` ke disk, serta memuat `UserProfileStore` dari direktori profil target.

- [ ] **Step 2: Jalankan test target untuk memastikan gagal sebelum modifikasi `RootShell`/`app`**

Run: `cargo test -p dolphin-ui-shell --test reactive_gpui && cargo test -p dolphin-launcher --test cli_and_startup`
Expected: FAIL karena `RootShell::notification_island` dan helper startup baru belum ada.

- [ ] **Step 3: Hapus `BackgroundControls` & pasang `NotificationIsland` di Layer 7 `RootShell`**

- Hapus `frontend/ui_shell/src/views/background_controls.rs` dan ekspornya di `views/mod.rs`.
- Di `frontend/ui_shell/src/views/root_shell.rs`:
  - Hapus field `background_controls`, observer `bg_controls_for_lib`, dan rendering `background_controls_anchor`.
  - Tambah field `notification_island: Entity<NotificationIsland>` dan accessor `pub fn notification_island(&self) -> &Entity<NotificationIsland>`.
  - Pasang Layer 7 di urutan anak **terakhir** `root_shell_root` (tepat setelah `DialogOverlay`): container `absolute().top(t.scale.space_md()).left_0().right_0().flex().flex_col().items_center()` (tanpa `.bg(...)` dan tanpa `.occlude()`) berisi `.child(self.notification_island.clone())`.
  - Di action handler `escape`: jalankan `if this.notification_island.update(cx, |island, cx| island.collapse_if_expanded(cx)) { return; }` sebelum memanggil `this.navigation.update(cx, |nav, cx| { if nav.dismiss_top_layer() { cx.notify(); } })`.

- [ ] **Step 4: Wiring `SessionFileLogger` & `UserProfileStore` di `frontend/app/src/{lib.rs,main.rs}`**

- Buat helper pub di `frontend/app/src/lib.rs`: `pub fn create_configured_session_state(log_dir: PathBuf, profile_dir: PathBuf, backend_label: &str) -> SessionState` yang menginisialisasi `SessionFileLogger`, memuat `UserProfileStore::new(profile_dir).load()`, dan menempelkannya ke `SessionState`.
- Gunakan helper tersebut dari `frontend/app/src/main.rs` dengan `resolve_log_dir()` & `resolve_profile_dir()`.
- Pastikan pesan error bootstrap/select di `frontend/app/src/lib.rs` (baris ~161, ~203, ~212) meneruskan `detail_log` lengkap lewat `push_notification("app::bootstrap", ..., Some(err.to_string()), true)`.

- [ ] **Step 5: Jalankan seluruh test `ui_shell` & `dolphin-launcher`**

Run: `cargo test -p dolphin-ui-shell && cargo test -p dolphin-launcher`
Expected: PASS pada semua test.

- [ ] **Step 6: Commit**

```bash
git add -A frontend/ui_shell frontend/app
git commit -m "feat(app,shell): mount NotificationIsland at Layer 7, remove BackgroundControls, wire disk logs & profile"
```

---

### Task 7: Verifikasi Menyeluruh, Audit Kebersihan Kode, & Clippy Gate

**Files:**
- Verify: Seluruh workspace (`/home/budicuy/Dokumen/PROJEK/dolphin-launcher`)

- [ ] **Step 1: Jalankan seluruh test suite workspace tanpa filter atau skip**

Run: `cargo test --workspace`
Expected: `0 failed, 0 ignored` di semua crate (`dolphin-domain`, `dolphin-backend-mock`, `dolphin-ui-kit`, `dolphin-ui-shell`, `dolphin-launcher`).

- [ ] **Step 2: Jalankan Clippy ketat & cek format di seluruh workspace**

Run: `cargo clippy --workspace --all-targets -- -D warnings && cargo fmt --all --check`
Expected: 0 error & 0 warning (jika `cargo fmt` melaporkan selisih minor, jalankan `cargo fmt --all`, re-test, dan commit rapi).

- [ ] **Step 3: Audit manual kebersihan kode & sisa simbol mati**

Run: `rg -n "BackgroundControls|background_controls|hud_top_clearance|hud_toast_bottom_offset|dismiss_toast\b" /home/budicuy/Dokumen/PROJEK/dolphin-launcher/shared /home/budicuy/Dokumen/PROJEK/dolphin-launcher/backend /home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend`
Expected: Tidak ada output tersisa di seluruh kode sumber & test.

- [ ] **Step 4: Commit perbaikan akhir bila ada pembersihan formatting**

```bash
git status --short
```
Expected: Working tree bersih.
