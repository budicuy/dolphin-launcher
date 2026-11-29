# Desain Sistem Notifikasi, Jam, & Profil Dynamic Island Terpadu

**Tanggal:** 2026-11-15
**Status:** Disetujui (Masuk Tahap `superpowers:writing-plans`)
**Pendekatan Terpilih:** Pendekatan A + Kontrak Audit Log Terstruktur (*Frontend-Driven Dynamic Island State & UI + File Logger XDG & Profile Persistence*)

---

## 1. Ringkasan & Tujuan

Menggantikan pola notifikasi lama dan kontrol artwork multi-gambar di layar utama dengan **Dynamic Island** multifungsi di **tengah atas jendela aplikasi** pada **Z-layer terdepan**:

1. **Komposisi Posisi *Idle* Dynamic Island:**
   - **Kiri:** Gambar **profil user berbentuk lingkaran** yang dapat dikustomisasi (klik membuka *Profile Popover* pada Island untuk pilih foto via file picker OS, pilih preset, ubah nama tampilan opsional, atau reset default, tersimpan permanen secara lokal).
   - **Tengah:** **Jam lokal OS** format 24-jam (`HH:MM`) dengan *tooltip* hari & tanggal lengkap saat *hover*.
   - **Kanan:** Tombol **Notifikasi (Bell)** + badge jumlah belum dibaca untuk membuka *History Notif*.
2. **Transisi Halus ke Mode Toast Aktif & Popover:**
   - Ketika notifikasi masuk, Dynamic Island memekarkan daftar **toast persisten** tepat di bawah header Island (yang tetap mempertahankan **Avatar + Jam** di sisi kiri/tengah bersama tombol **Bell** dan **Clear All** di kanan).
   - Berlaku untuk **seluruh notifikasi** (error & info/sukses) di semua route, menu, popup, dan dialog.
3. **Toast Persisten dengan Tumpukan Kabur (Maks. 3 + Deck Blur):**
   - Tidak ada *auto-dismiss* berdasar waktu; toast tetap tampil sampai ditutup satu per satu (`[X]`) atau sekaligus (`Clear All`).
   - Maksimal **3 toast terbaru** tampil penuh dan tajam; toast **ke-4 dst (paling lama)** bertumpuk di bawah kartu ke-3 dalam kondisi **kabur (*blurred*)**.
   - Ketika salah satu dari 3 toast teratas ditutup, toast kabur teratas di tumpukan bawah naik ke slot ke-3 secara halus (*smooth*).
4. **Scroll Tanpa Scrollbar & Audit Log Siap Open-Source:**
   - Konten toast panjang maupun daftar *History Notif* dapat di-*scroll* via **mouse wheel** maupun **mouse grab-drag**, tanpa *scrollbar* terlihat.
   - Error menampilkan ringkasan singkat di UI, sedangkan tombol **Copy** menyalin **log error lengkap** ke clipboard dan `SessionFileLogger` menulis file `.log` nyata secara lokal sehingga **Open Log Dir** langsung membuka folder `.log` asli.
5. **Pembersihan HUD Home:** Menghapus kontrol switcher 5 artwork (`BackgroundControls`) beserta token mati (`hud_top_clearance_px` dan `hud_toast_bottom_offset_px`) karena setiap game memakai satu background artwork.

---

## 2. Pembersihan Kontrol Artwork Lama & Posisi Global Dynamic Island

### 2.1 Penghapusan `BackgroundControls`
- Menghapus file [background_controls.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/views/background_controls.rs) dan ekspornya di [views/mod.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/views/mod.rs).
- Menghapus field `background_controls`, observer `bg_controls_for_lib`, dan rendering `background_controls_anchor` dari [root_shell.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/views/root_shell.rs).
- Tetap mempertahankan fungsi [resolve_background_asset_path](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/views/mod.rs#L128-L143) sebagai pemetaan satu artwork default per game saat `banner_url` kosong.
- Menghapus pembungkus `div().pt(t.scale.hud_top_clearance())` pada `SessionStatusOverlay` di [home_overlays.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/views/home_overlays.rs#L1056-L1058) agar baris HUD atas (`LimitedBanner` kiri & `SessionStatusOverlay` kanan) sejajar simetris.
- Menghapus token mati `hud_top_clearance_px` dan `hud_toast_bottom_offset_px` dari [tokens.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_kit/src/tokens.rs) serta memperbarui unit test terkait.

### 2.2 Penempatan & Urutan Z-Layer di `RootShell`
`NotificationIsland` dipasang sebagai **Layer 7 (paling depan)** pada container utama [RootShell](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/ui_shell/src/views/root_shell.rs):

```text
+-----------------------------------------------------------------------------+
| [Sidebar]                [ Dynamic Island (Layer 7) ]                       |
|  64px                    Centered Horizontal of Window                      |
|            (Selalu di atas Route, Sidebar, Drawer, Modal & Dialog)          |
+-----------------------------------------------------------------------------+
```

- **Acuan Posisi Horizontal:** Rata tengah terhadap **lebar penuh jendela aplikasi (`RootShell`)** pada jarak `t.scale.space_md()` dari tepi atas jendela. Pada ukuran jendela minimal `1280px` dan lebar maksimum Island `480px`, posisi tengah selalu menyisakan minimal `400px` di sisi kiri sehingga bebas tabrakan dengan `Sidebar` (`64px`).
- **Pointer Hit-Testing (*Pass-Through* di Luar Island):**
  - Pembungkus terluar Layer 7 (`absolute().top(t.scale.space_md()).left_0().right_0().flex().flex_col().items_center()`) tidak memakai `.bg(...)` dan tidak memakai `.occlude()` (`HitboxBehavior::Normal`) sehingga klik di luar area Island langsung menembus ke route/modal/dialog di bawahnya.
  - Kontainer kapsul/kartu `NotificationIsland` memakai `.occlude()` (`HitboxBehavior::BlockMouse`) agar klik di dalam Island tidak bocor ke elemen belakang.
- **Prioritas `Esc` & Klik Luar:**
  - Ketika Island berada di mode `HistoryExpanded` atau `ProfileExpanded`, klik di luar Island (`on_mouse_down_out`) atau menekan `Esc` menutup mode expanded terlebih dahulu (kembali ke `ActiveToasts` bila masih ada toast aktif, atau ke `IdlePill` bila kosong) tanpa menutup popup/dialog di bawahnya.
  - Pada mode `IdlePill` atau `ActiveToasts`, `Esc` diteruskan ke `navigation.dismiss_top_layer()` dan tidak menghilangkan toast aktif.

---

## 3. Skema Visual & State Machine `NotificationIsland`

### 3.1 Empat Mode Utama

```text
                       Notifikasi baru masuk
  +--------------------------------------------------------------+
  |                                                              v
[ 1. IdlePill ] <----- clear semua toast --------> [ 2. ActiveToasts ]
  |   ^   \                                         /    |         ^
  |   |    \ klik Avatar               klik Avatar /     |         |
  |   |     '------> [ 4. ProfileExpanded ] <-----'      |         |
  |   |                (Esc / out / [X])                 | klik    | collapse /
  |   |                                                  | Bell    | Esc / out
  |   '------- collapse (active kosong) -----[ 3. HistoryExpanded ]
```

#### Mode 1: `IdlePill` (Ringkas: Avatar Kiri • Jam Tengah • Notif Kanan)
Ditampilkan ketika `active_toasts.is_empty()` dan tidak ada panel expanded (`HistoryExpanded` / `ProfileExpanded`) yang terbuka.

```text
        .-------------------------------------------.
        |  (Avatar)   |    09:01    |   [Bell 3]    |
        '-------------------------------------------'
```

- Kapsul *frosted glass* horizontal kompak dengan lebar `t.scale.island_idle_width()` (`260.0px`) dan tinggi `t.scale.island_pill_height()` (`38.0px`), `backdrop_blur(t.scale.island_backdrop_blur())`, latar `t.colors.bg_hud_pill`, border `t.colors.border_subtle`, sudut `t.radius.full`.
- **Bagian Kiri (Avatar Lingkaran):**
  - Foto/avatar lingkaran berukuran `t.scale.avatar_sm()` (`26.0px`), `rounded(t.radius.full)`, `overflow_hidden()`, dengan `object_fit(ObjectFit::Cover)` jika berupa gambar, atau monogram inisial + ikon `icons/user.svg` pada mode default.
  - Hover menampilkan border aksen halus + tooltip nama profil & petunjuk ubah foto; klik memicu transisi ke **`ProfileExpanded`**.
- **Bagian Tengah (Jam Lokal OS 24-Jam):**
  - Teks jam `HH:MM` menggunakan zona waktu lokal perangkat (`chrono::Local::now().format("%H:%M")`) dengan bobot huruf terbaca (`font_sans` / `tabular` spacing rapi).
  - Hover menampilkan `TooltipWrapper` dengan tanggal & hari lengkap lokal (mis. `"Minggu, 15 Nov 2026"` atau format tanggal lengkap OS lokal).
- **Bagian Kanan (Tombol Notifikasi):**
  - Tombol ikon `icons/bell.svg` beserta badge angka `unread_count` ketika `unread_count > 0` (aksen `t.colors.danger` bila ada error yang belum dibaca di sesi ini, atau `t.colors.accent_primary` bila hanya info).
  - Klik bagian notif memicu transisi ke **`HistoryExpanded`** dan mereset `unread_count = 0`.

#### Mode 2: `ActiveToasts` (Header Konsisten + Tumpukan Maks 3 Jelas + Deck Kabur)
Otomatis aktif saat `!active_toasts.is_empty()` dan tidak sedang berada di `HistoryExpanded` atau `ProfileExpanded`.

```text
        .---------------------------------------------------.
        |  (Avatar)   09:01         [Bell 4]   [Clear All]  |  <- Header konsisten
        '---------------------------------------------------'
        .---------------------------------------------------.
        | [!] Failed to install game            [Copy] [X]  |  <- Slot 0 (Tajam)
        '---------------------------------------------------'
        .---------------------------------------------------.
        | [i] Runner Proton-GE-9-20 installed          [X]  |  <- Slot 1 (Tajam)
        '---------------------------------------------------'
        .---------------------------------------------------.
        | [!] Network timeout syncing manifest  [Copy] [X]  |  <- Slot 2 (Tajam)
        '---------------------------------------------------'
          .-----------------------------------------------.
           `---------( +2 older blurred deck )-----------'     <- Slot >= 3 (Blurred)
```

- **Header Island:** Tetap menampilkan `(Avatar)` di kiri (klik membuka `ProfileExpanded`) + jam `HH:MM` di sebelahnya (tooltip tanggal tetap aktif), serta kontrol notifikasi `[Bell badge]` (klik buka `HistoryExpanded`) dan tombol `[Clear All]` di kanan. Hal ini menjaga transisi bentuk dari `IdlePill` terasa mulus tanpa elemen menghilang tiba-tiba.
- **Aturan 3 Toast Jelas + Tumpukan Kabur (*Blurred Deck*):**
  - `active_toasts` diurutkan **terbaru di atas** (`indeks 0` paling baru).
  - **Indeks `0, 1, 2` (3 terbaru):** Tampil tajam (`opacity = 1.0`, `blur = 0px`), berjarak vertikal `t.scale.space_xs()`.
  - **Indeks `>= 3` (toast ke-4 dan lebih lama):** Ditumpuk ringkas tepat di bawah kartu ke-3 (*stacked deck*):
    - Merender hingga 2 lapisan deck teratas (`indeks 3` dan `4`, sesuai sisa antrean) dengan tinggi ringkas, lebar menyempit simetris (`t.scale.toast_stack_inset_step()`), *peek offset* vertikal (`t.scale.toast_stack_peek_offset()`), opacity menurun (`0.65`, `0.42`), dan **blur nyata** melalui `Styled::blur(t.scale.toast_stack_blur())`.
    - Lapisan deck teratas menampilkan badge kecil `"+N older"` dan menonaktifkan aksi klik di kartu kabur sampai kartu tersebut naik ke posisi jelas.
    - Saat satu toast di indeks `0..=2` ditutup via `[X]`, toast di indeks `3` naik ke posisi ke-2 secara mulus sambil menganimasikan hilangnya blur.
- **Kartu Toast Individual (`idx < 3`):**
  - Strip aksen kiri berwarna (`t.colors.danger` untuk error, `t.colors.info` untuk info).
  - Isi teks memakai `GrabScrollContainer` berbatas tinggi `t.scale.toast_card_max_height()` (`96.0px`): pesan pendek tampil ringkas sesuai ukuran konten; pesan panjang bisa di-scroll wheel maupun grab-drag tanpa scrollbar.
  - Khusus error: kartu UI hanya menampilkan `toast.message` (ringkas), tanpa membanjiri kartu dengan stack `detail_log`.
  - Tombol aksi di kanan kartu:
    - **Copy** (`icons/copy.svg`): tampil pada toast error (`toast.is_error == true`). Klik menyalin `format_copyable_log(&toast, log_file)` (ringkasan + `detail_log` lengkap) dan mengubah feedback tombol menjadi `"Copied ✓"` selama `1.5` detik **tanpa** memicu toast baru.
    - **Close** (`icons/x.svg`): menutup satu toast aktif ini (`dismiss_active_toast(toast.id)`).

#### Mode 3: `HistoryExpanded` (History Notifikasi Penuh)
```text
    .---------------------------------------------------------------.
    | [Bell] Notification History (12)   [Open Log Dir] [Clear] [X] |
    |---------------------------------------------------------------|
    | Local audit logs are preserved on disk (.log)                 |
    |---------------------------------------------------------------|
    |  (Grab & Wheel Scrollable Area - No Visible Scrollbar)        |
    |  +---------------------------------------------------------+  |
    |  | ERROR • backend::install • 00:36:12 UTC          [Copy] |  |
    |  | Failed to install game: Checksum mismatch               |  |
    |  +---------------------------------------------------------+  |
    '---------------------------------------------------------------'
```
- Mengembang mulus ke lebar `t.scale.island_expanded_width()` (`480.0px`) dan tinggi maksimal `t.scale.island_history_max_height()` (`420.0px`).
- **Header Kontrol:** Ikon Bell + judul + jumlah entri, tombol **Open Log Dir** (`icons/folder.svg`), **Clear Active** *(bila masih ada toast aktif)*, **Clear History** (`icons/trash.svg`, mengosongkan list sesi in-memory tanpa menghapus `.log` disk), dan tombol **Close** (`icons/x.svg`).
- **Body:** `GrabScrollContainer` (wheel + grab-drag, nol scrollbar) berisi seluruh riwayat terbaru di atas dengan badge level, sumber (`source`), timestamp UTC, pesan ringkas, dan tombol **Copy** per baris. Empty state menampilkan petunjuk dan shortcut ke **Open Log Dir**.

#### Mode 4: `ProfileExpanded` (Editor Profil & Avatar Custom)
```text
    .-------------------------------------------------------.
    |  [User] User Profile                             [X]  |
    |-------------------------------------------------------|
    |   .------.   Display Name                             |
    |  ( Avatar )  [ Player                             ]   |
    |   '------'   [Choose Photo...]       [Reset Default]  |
    |-------------------------------------------------------|
    |  Presets:   (Def)  (G1)  (G2)  (G3)  (G4)  (G5)       |
    '-------------------------------------------------------'
```
- Mengembang mulus ke lebar `t.scale.island_expanded_width()` (`480.0px`) atau lebar konsisten Island expanded.
- **Kontrol di Dalam Panel:**
  1. **Preview Avatar Lingkaran Besar:** Ukuran `t.scale.avatar_lg()` (`64.0px`), lingkaran penuh berbingkai border kuat.
  2. **Input Nama Tampilan Opsional:** Menggunakan komponen `TextInput` dari `dolphin-ui-kit` (default `"Player"`, otomatis disinkronkan/disimpan ketika pengguna mengetik atau selesai edit). Nama ini dipakai untuk inisial monogram default dan tooltip avatar.
  3. **Tombol `"Choose Photo..."`:** Membuka native file picker OS via `cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Select Profile Photo".into()) })`:
     - Memvalidasi file dapat dibaca dan didekode oleh crate `image` (`png`, `jpg`, `jpeg`, `webp`). Jika gagal/bukan gambar valid, menampilkan error notification dengan `detail_log` penyebab kegagalannya.
     - Memperkecil proporsional maksimal `256x256` piksel dan menyimpan salinannya sebagai PNG mandiri di direktori profil lokal (`avatar-<epoch_ms>.png` sambil menghapus `avatar-*.png` lama), sehingga:
       - Gambar tidak pernah rusak meski file asli di folder Downloads user dipindah/dihapus.
       - Memori tekstur tetap ringan dan pergantian path file baru otomatis melewati cache tekstur GPUI `img(PathBuf)` tanpa gambar lama menempel (*stale cache*).
  4. **Quick Presets & `"Reset Default"`:** Barisan avatar preset lingkaran bawaan yang sudah tertanam di aset (`Default / Inisial User` + `assets/game_icons/{genshin,hsr,zzz,wuwa,endfield}.png` berbingkai lingkaran `t.scale.avatar_preset()`) agar user bisa gonta-ganti cepat dalam 1 klik, serta tombol **"Reset Default"** yang mengembalikan ke avatar awal dan menghapus file avatar custom yang tak terpakai.

---

## 4. Kontrak Data, Audit Log, & Persistensi Lokal

### 4.1 Perubahan Domain (`shared/domain/src/events.rs`)
Perluas `BackendEvent::Toast`:
```rust
BackendEvent::Toast {
    message: String,
    is_error: bool,
    detail_log: Option<String>,
}
```
Tambahkan konstruktor pembantu `BackendEvent::info_toast(...)` dan `BackendEvent::error_toast(...)`. `dispatcher.rs` di `frontend/ui_shell` meneruskan `message`, `is_error`, dan `detail_log` dengan `source = "backend"`. Error di `MockBackend` turut mengisi `detail_log` informatif agar alur Copy Log dan disk `.log` teruji menyeluruh.

### 4.2 `SessionState` (`frontend/ui_shell/src/state/session.rs`)
- `ToastNotification`: `id: u64`, `message: String`, `detail_log: Option<String>`, `source: String`, `is_error: bool`, `created_at: Instant`, `created_at_epoch_secs: u64`.
- Pemisahan penuh `active_toasts: Vec<ToastNotification>` (`MAX_ACTIVE_TOASTS = 64`) dan `notification_history: Vec<ToastNotification>` (`MAX_SESSION_HISTORY = 256`), `unread_count: usize`, `log_dir_path: PathBuf`, serta `file_logger: Option<Arc<SessionFileLogger>>`.
- Hapus field `toasts` dan method `dismiss_toast` usang menjadi `active_toasts`, `notification_history`, dan `dismiss_active_toast` (perbarui `store_and_assets.rs`).
- `apply_bootstrap` hanya memperbarui `connectivity`, `running_state`, dan `global_settings` tanpa menghapus state notifikasi atau logger yang sudah terpasang.
- Menambahkan field profil ringan pada `SessionState` (atau `UserProfileState` di dalam `SessionState` + sinkron lewat `SessionEntity` agar seluruh entity dapat mengamati perubahan profil):
  ```rust
  #[derive(Debug, Clone, PartialEq, Eq)]
  pub enum ProfileAvatar {
      DefaultInitial,
      EmbeddedPreset(String),
      CustomFile(PathBuf),
  }

  #[derive(Debug, Clone, PartialEq, Eq)]
  pub struct UserProfile {
      pub display_name: String,
      pub avatar: ProfileAvatar,
  }
  ```
- Fungsi murni `format_copyable_log(toast, log_file)` menghasilkan payload lengkap siap tempel ke GitHub Issue (`[TIMESTAMP] [LEVEL] [source] summary` + `Detail:\n...` + `Log Dir / File`).

### 4.3 `SessionFileLogger`: Penulisan `.log` Nyata (Opsi 1)
- **Direktori Log:** `DOLPHIN_LOG_DIR` -> `$XDG_STATE_HOME/dolphin-launcher/logs` -> `$HOME/.local/state/dolphin-launcher/logs` -> fallback `temp_dir/dolphin-launcher/logs`.
- **Format & Waktu:** Menggunakan crate `chrono` (yang sudah ada di `Cargo.lock` proyek sebagai `0.4.45`) untuk timestamp UTC ISO-8601 (`%Y-%m-%dT%H:%M:%SZ`) pada file `.log` dan `chrono::Local` (`%H:%M`) untuk jam lokal UI Dynamic Island.
- **File Harian & Retensi:** `dolphin-YYYY-MM-DD.log`, rotasi ukuran pada `5 MiB` ke `.prev.log`, retensi maks `7` file log harian terbaru, penulisan *non-blocking* lewat background worker thread `std::sync::mpsc` dengan `flush()` untuk sinkronisasi test. Kegagalan tulis disk dicatat ke stderr satu kali tanpa memicu loop toast rekursif.

### 4.4 `UserProfileStore`: Persistensi Profil Lokal
- **Direktori Konfigurasi (`resolve_profile_dir`):**
  1. `DOLPHIN_PROFILE_DIR` (env override untuk testing/portabel)
  2. `$XDG_CONFIG_HOME/dolphin-launcher`
  3. `$HOME/.config/dolphin-launcher`
  4. Fallback `std::env::temp_dir().join("dolphin-launcher/profile")`
- **File `profile.conf`:** Format key-value UTF-8 sederhana bebas dependensi parser baru (`display_name=...`, `avatar_kind=default|preset|custom`, `avatar_value=...`).
- **Keamanan & Ketahanan:**
  - Ketika aplikasi startup, `UserProfileStore::load()` membaca `profile.conf`. Jika `avatar_kind=custom` namun file PNG-nya tidak lagi ada di disk atau rusak, otomatis fallback aman ke `ProfileAvatar::DefaultInitial` tanpa crash.
  - Saat user mengimpor gambar baru melalui `"Choose Photo..."`, utilitas `import_custom_avatar(source_path, profile_dir)`:
    1. Membaca dan mendekode lewat `image::load_from_memory`, resize proporsional agar sisi terbesar `<= 256px`.
    2. Menulis `avatar-<epoch_millis>.png` secara atomik/bersih di `profile_dir` lalu menghapus file `avatar-*.png` lama yang berbeda nama.
    3. Menyimpan ulang `profile.conf` dan mengembalikan `ProfileAvatar::CustomFile(new_path)`.

### 4.5 `Open Log Dir` dengan `LogDirOpener`
- Tombol **Open Log Dir** pada `NotificationIsland` memakai abstraksi `LogDirOpener` (`Arc<dyn Fn(&Path) -> Result<(), String> + Send + Sync>`):
  - Produksi: `create_dir_all` lalu spawn `xdg-open` secara detached tanpa memicu toast mock. Bila spawn gagal, dorong notifikasi error dengan detail error OS.
  - Testing: spy `LogDirOpener` memastikan path folder log valid tanpa membuka GUI file manager selama `cargo test`.

---

## 5. Komponen UI Baru, Animasi, Dependensi, & Token

### 5.1 `GrabScrollContainer` (`frontend/ui_kit/src/grab_scroll.rs`)
- Diekspor dari `dolphin-ui-kit` untuk kartu toast panjang (`ActiveToasts`) maupun daftar riwayat (`HistoryExpanded`).
- Menggunakan `.overflow_y_scroll().track_scroll(scroll_handle)` dari GPUI (wheel/trackpad scroll mulus tanpa *scrollbar*).
- Mendukung *grab-to-scroll* berbasis `GrabDragState` (`Rc<RefCell<...>>`) lewat `on_mouse_down(MouseButton::Left)`, `on_mouse_move_all` (tetap mulus meski kursor keluar sedikit dari container selama drag), dan `on_mouse_up_all` (reset bersih di mana pun pointer dilepas).
- Mengaktifkan *dragging* hanya setelah perpindahan vertikal `>= t.scale.toast_drag_threshold_px` (`4.0px`) agar klik tombol di dalamnya (`Copy`, `[X]`) tidak terganggu, ditambah `cx.stop_propagation()` pada tiap tombol aksi.

### 5.2 Jam Lokal & Animasi Dynamic Island (`NotificationIsland`)
- **Sinkronisasi Jam Ringan:** Saat view `NotificationIsland` dibuat, task latar ringan mengecek `chrono::Local::now()` tiap `1` detik dan **hanya** memanggil `cx.notify()` ketika `(hour, minute)` berubah (atau saat `IslandMode` berubah), sehingga hemat CPU dan tidak memicu redraw sia-sia tiap detik.
- **Animasi GPUI (`with_animation` + `ease_out_quint` + `t.motion` + `t.scale.pixels(...)`):**
  1. **Morph Transisi Mode (`IdlePill` <-> `ActiveToasts` <-> `HistoryExpanded` <-> `ProfileExpanded`):** Pergantian mode menaikkan `mode_transition_id` dan menganimasikan lebar target kontainer + fade/slide konten masuk selama `t.motion.normal()` (`250ms`).
  2. **Entry Toast Baru:** Kartu baru di indeks `0` masuk dengan slide vertikal + fade-in (`t.motion.fast()` `150ms`).
  3. **Promosi Halus Toast ke-4 (`blur -> tajam`):** `NotificationIsland` melacak indeks sebelumnya per ID toast (`previous_slot_by_id`). Saat toast di indeks `>= 3` promosi ke indeks `< 3` karena toast di atasnya dihapus, kartu tersebut menganimasikan transisi `toast_stack_blur` -> `0px`, opacity `0.65 -> 1.0`, dan pergeseran ke atas selama `t.motion.normal()` (`250ms`).

### 5.3 Dependensi, Aset SVG, & Token Baru
- **Dependensi (`Cargo.toml` & `frontend/ui_shell/Cargo.toml`):**
  - Tambahkan `chrono = { version = "0.4", default-features = false, features = ["clock"] }` di `[workspace.dependencies]` (versi `0.4.45` beserta `iana-time-zone` sudah tersedia di `Cargo.lock`).
- **Aset SVG Baru (`assets/icons/`):**
  - `assets/icons/bell.svg`
  - `assets/icons/copy.svg`
  - `assets/icons/user.svg`
- **Penambahan Token di `frontend/ui_kit/src/tokens.rs`:**
  - `ScaleTokens`:
    - `island_idle_width_px` (`260.0`)
    - `island_pill_height_px` (`38.0`)
    - `island_toast_width_px` (`420.0`)
    - `island_expanded_width_px` (`480.0`)
    - `island_history_max_height_px` (`420.0`)
    - `toast_card_max_height_px` (`96.0`)
    - `toast_stack_blur_px` (`6.0`)
    - `island_backdrop_blur_px` (`16.0`)
    - `toast_stack_peek_offset_px` (`8.0`)
    - `toast_stack_inset_step_px` (`12.0`)
    - `toast_drag_threshold_px` (`4.0`)
    - `island_enter_offset_px` (`8.0`)
    - `avatar_sm_px` (`26.0`)
    - `avatar_preset_px` (`36.0`)
    - `avatar_lg_px` (`64.0`)
  - Tidak ada literal `px(...)` maupun warna `hsla(...)`/`rgb(...)` di luar `tokens.rs`, lolos tes audit statis di [cli_and_startup.rs](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/frontend/app/tests/cli_and_startup.rs).

---

## 6. Strategi Pengujian

1. **Domain (`shared/domain`)**: Konstruktor dan pencocokan `BackendEvent::Toast { message, is_error, detail_log }`.
2. **State, Logger, & Profile Persistence (`frontend/ui_shell`)**:
   - `SessionState`: pemisahan `active_toasts` vs `notification_history`, `dismiss_active_toast`, `clear_active_toasts`, `clear_history`, `apply_bootstrap` tidak mereset toast/profile/logger, serta `format_copyable_log`.
   - `SessionFileLogger`: penulisan session header & record notifikasi ke temp dir, `flush()`, rotasi ukuran & retensi max file.
   - `UserProfileStore`: simpan & muat ulang `profile.conf`, impor gambar PNG nyata + downscale `<= 256px` + hapus file avatar lama, reset default, serta fallback aman bila path custom hilang.
3. **UI & GPUI Integration Tests (`frontend/ui_shell/tests/`)**:
   - Memverifikasi `BackgroundControls` terhapus dari `RootShell`.
   - Memverifikasi tampilan `IdlePill` memiliki avatar lingkaran di kiri, jam lokal `HH:MM` di tengah, dan tombol bell notifikasi di kanan.
   - Simulasi klik avatar -> `ProfileExpanded` -> pilih gambar melalui mock `prompt_for_paths` -> avatar terbarui dan tersimpan -> klik Reset -> kembali ke default.
   - Simulasi 5 toast aktif -> 3 teratas tampil jelas, ke-4+ dalam deck kabur, dismiss toast atas mempromosikan toast ke-4 ke slot terlihat; klik Copy menyalin `detail_log` lengkap tanpa memicu toast baru.
   - Simulasi `HistoryExpanded` -> **Open Log Dir** memanggil spy opener dengan `log_dir` valid, **Clear All**, **Clear History**, dan scroll `GrabScrollContainer`.
   - Lolos penuh `cargo test --workspace` dan `cargo clippy --workspace --all-targets`.
