# Desain Perbaikan & Polish Gamepad Mode (9 Item)

Tanggal: 2026-12-01  
Status: Siap Review Pengguna (`<HARD-GATE>`)  
Repositori: `budicuy/dolphin-launcher`  

---

## 1. Ringkasan Audit & Akar Masalah (9 Item)

Seluruh 9 item telah diaudit secara *read-only* oleh 3 auditor paralel (`gp-audit-motion`, `gp-audit-focus-ui`, `gp-audit-state-order`) dan diverifikasi langsung hingga ke sumber mesin `gpui-ce 0.3.0`:

| # | Isu / Permintaan | Akar Masalah Terverifikasi (`file:line`) |
|---|---|---|
| **1** | Background Home jitter / tidak smooth | `ui/src/home_stage/background_stage.rs:363-385` menjalankan `bg_ambient_ken_burns_anim` (siklus 24s, ~1.5 px/dtk, capped `30 fps`) yang menggeser 4 sisi layout; ditambah `gpui-ce-0.3.0/src/window.rs:6515-6518` membulatkan `AtlasTile` UV sub-rect ke integer `DevicePixels(i32)` (`round() as i32`), sehingga gerakan lambat selalu patah/bergetar 1px di setiap sisi pada frame berbeda. |
| **2** | Gambar Wide Card tiba-tiba berpindah saat masuk detail | `ui/src/gamepad_mode/detail_morph.rs:30-32, 315-387`: `hero_crossfade_alpha(p)` menerima `p` yang sudah di-easing `ease_out_quint()` sehingga pada ~120ms `layer_b` sudah 100% menimpa `poster_layer`; overscan `breath` hanya 1.5% lalu balik ke 0; cabang `!is_animating` me-remount pohon elemen saat `Open`. |
| **3** | Fokus keyboard & gamepad tidak perlu bercahaya (glow) | `components/src/tokens.rs:1191-1208` (`focus_glow_shadow(t)`) menambah 2 layer `BoxShadow` (`border_focus` + `accent_glow`) pada semua ring fokus, plus `BoxShadow` `accent_glow` inline di `home_carousel.rs`, `detail_morph.rs`, `select_dropdown.rs`. Padahal semua elemen sudah memiliki `.border_2().border_color(...)` yang tegas. |
| **4** | Ikon Download kanan atas di Gamepad Mode belum ada circular progress ring | `ui/src/gamepad_mode/top_bar.rs:74-80, 101-150` hanya merender `icons/download.svg` + badge angka; belum memakai `dolphin_components::CircularProgressRing` seperti Classic Mode (`ui/src/dynamic_island/mod.rs:963-988`) dan belum menerima `download_progress: Option<f32>`. |
| **5** | Background salah setelah pindah game → close → buka lagi di Gamepad Mode | `ui/src/gamepad_mode/mod.rs:191-241, 275, 354` menginisialisasi `GamepadUiController::new()` dengan `focused_index = 0` tanpa menyelaraskan ke `lib.active_install_id` / `lib.selected_catalog_game_id` hasil restore `config.json`, sementara `BackgroundStage` merender `lib.active_install()`. |
| **6** | Urutan wide card berdasarkan game terakhir dimainkan (kiri = terbaru) | `PersistedInstall` (`crates/storage/src/store.rs:295`) dan `InstallCard` (`crates/domain/src/library.rs:42`) belum punya `last_played_at`; `launch_ops.rs` belum mencatat timestamp saat launch; `build_card_refs` (`ui/src/gamepad_mode/mod.rs:90-114`) masih mengikuti urutan `sort_order`. |
| **7** | Logo horizontal kiri atas zoom + blur saat buka/tutup detail | `ui/src/gamepad_mode/mod.rs:1765-1766` memakai boolean keras `show_home_brand_logo = !is_detail_underlying && morph_phase == Closed` sehingga logo langsung unmount/mount mendadak di `top_bar.rs:60`. |
| **8** | Glitch wide card bergeser sepersekian detik saat kembali dari detail ke Home | `ui/src/gamepad_mode/home_carousel.rs:110-111, 258, 317-334` + `mod.rs:376-381`: `prev_focused_index` tidak pernah disamakan ke `focused_index` sebelum masuk detail, dan wrapper `gp-home-detail-fade` dibungkus/dilepas secara kondisional saat fase `Open → Collapsing → Closed`, memicu evaluasi ulang animasi `gp-carousel-track` sehingga track melompat sebentar ke posisi lama. |
| **9** | Judul, icon, dan deskripsi wide card berkedip saat masuk/keluar detail | Akibat re-parenting wrapper `gp-home-detail-fade` (`home_carousel.rs:317-334`), `gp-hero-caption-fade` (`L409-424`) re-trigger dari `opacity(0.0) -> 1.0` di tiap pergantian fase; wide card juga hard-cut `opacity(0.0)` di `L161`, dan `hero_brand`/`sheet_el` di `detail_morph.rs` mengganti struktur pohon saat `!is_animating`. |

---

## 2. Goals, Non-Goals, & Constraints

### Goals
1. **Item 1 — Background Home stabil & bebas jitter:** Hentikan animasi Ken Burns lambat 24s (`bg_ambient_ken_burns_anim`) yang terkuantisasi 1px oleh `gpui-ce 0.3.0`; background Home tetap tajam statis `inset_0()` (0% jitter, 0% beban GPU idle), sementara transisi cepat 480ms (crossfade ganti game & zoom+blur detail) tetap halus di refresh rate native.
2. **Item 2 — Morph gambar wide card ke detail mulus:** Pertahankan satu struktur elemen hero di `detail_morph.rs` (tanpa remount saat `Expanding` → `Open`), animasikan ekspansi & overscan halus dari `origin_rect` wide card menuju hero penuh, dan pakai kurva crossfade `poster_layer` → `layer_b` yang tidak langsung menimpa dalam 120ms pertama.
3. **Item 3 — Fokus keyboard & gamepad bersih tanpa cahaya (glow):** Hilangkan efek glow/shadow pada seluruh focus ring (`focus_glow_shadow(t)` mengembalikan `Vec::new()` + hapus `BoxShadow` `accent_glow` fokus di `home_carousel.rs`, `detail_morph.rs`, `select_dropdown.rs`), mempertahankan border fokus tegas (`.border_2().border_color(...)`) yang mudah dibaca.
4. **Item 4 — Circular progress ring di ikon Download kanan atas Gamepad Mode:** Tampilkan `dolphin_components::CircularProgressRing` mengelilingi ikon download di `top_bar.rs` saat ada unduhan aktif/berjalan (konsisten dengan Classic Mode `dynamic_island`), tetap mempertahankan badge angka total unduhan.
5. **Item 5 — Sinkronisasi background & fokus kartu saat startup/reopen/toggle mode:** Tambahkan helper `sync_focused_index_from_library` di `GamepadShell` yang menyelaraskan `focused_index` & `prev_focused_index` ke `lib.active_install_id` / `lib.selected_catalog_game_id` saat `new`, `reset_overlays`, dan observer `&library`.
6. **Item 6 — Urutan wide card berdasarkan terakhir dimainkan:** Tambahkan `#[serde(default)] pub last_played_at: Option<u64>` (Unix ms, 100% backward-compatible dengan `config.json` lama) pada `PersistedInstall` & `InstallCard`; catat timestamp di `launch_ops.rs` saat game berhasil diluncurkan + emit `LibrarySynced`; urutkan kartu terinstal di `build_card_refs` Gamepad Mode secara descending `last_played_at` (tie-breaker `sort_order` asc → `display_name` asc), katalog tetap di kanan. Desktop Sidebar `sort_order` tetap tidak berubah.
7. **Item 7 — Logo horizontal kiri atas animasi zoom + blur saat buka/tutup detail:** Teruskan `morph_phase` & `morph_gen` ke `render_top_bar`; animasikan logo dengan durasi `card_morph()` (`480ms`, `ease_out_quint()`), `opacity(1.0 - p)`, zoom `1.0 + 0.06 * p`, serta overlay `backdrop_blur` terpisah (tanpa `.opacity()` langsung pada node `backdrop_blur`) — maju saat `Expanding`, mundur saat `Collapsing`.
8. **Item 8 — Hilangkan glitch wide card bergeser saat keluar detail:** Reset `prev_focused_index = focused_index` saat masuk detail (nonaktifkan `track_should_slide` selama `morph_phase != Closed`) dan stabilkan pohon wrapper `gp-home-detail-fade` di `home_carousel.rs` (selalu terpasang, tanpa wrap/unwrap kondisional) sehingga animasi track/card tidak pernah re-trigger saat `Collapsing → Closed`.
9. **Item 9 — Hilangkan kedipan judul, ikon, dan deskripsi wide card saat masuk/keluar detail:** Dengan wrapper `content` stabil (Item 8) + menonaktifkan `gp-hero-caption-fade` selama transisi detail (serta menyelaraskan `focus_anim_gen` / flag settle sebelum morph) dan menyatukan struktur elemen `hero_brand` + `sheet_el` di `detail_morph.rs`, teks/ikon/deskripsi bertransisi mulus tanpa berkedip.

### Non-Goals
- Tidak mengubah urutan sidebar Classic/Desktop Mode (tetap memakai `sort_order`).
- Tidak mengganti versi crate `gpui-ce` atau menulis custom WGSL shader.
- Tidak mengubah perilaku drop shadow non-glow (`card_shadow_idle` memakai `bg_overlay_dim` tetap untuk kedalaman kartu).

---

## 3. Rancangan Teknis Ringkas per Area

### 3.1 Domain, Storage, & Backend (`last_played_at` — Item 6)
- `crates/domain/src/library.rs`: tambah `#[serde(default)] pub last_played_at: Option<u64>` pada `InstallCard` (default `None` di `InstallCard::test_stub`).
- `crates/storage/src/store.rs`: tambah `#[serde(default)] pub last_played_at: Option<u64>` pada `PersistedInstall`; teruskan di `PersistedInstall::to_card`.
- `crates/backend-linux/src/ops/library_ops.rs`: inisialisasi `last_played_at: None` saat membuat `PersistedInstall` baru.
- `crates/backend-linux/src/ops/launch_ops.rs`: setelah `spawn_and_track_game_to_log` sukses, set `inst.last_played_at = Some(now_unix_ms)` pada `inner.schema`, `save_atomic`, dan emit `BackendEvent::LibrarySynced(cards)`.

### 3.2 Focus Ring Tanpa Glow (`components` & `ui` — Item 3)
- `components/src/tokens.rs`: ubah `focus_glow_shadow(_t)` agar mengembalikan `Vec::new()` (nol outer glow secara global untuk seluruh focus ring keyboard & gamepad, sambil mempertahankan border fokus).
- `components/src/select_dropdown.rs`: hapus `row_shadow` berbasis `accent_glow` pada item ter-highlight.
- `ui/src/gamepad_mode/home_carousel.rs`: hapus `focus_shadow` (`accent_glow`) pada kartu terfokus (tetap pertahankan `border_2().border_color(t.colors.border_gamepad_card_focus)`).
- `ui/src/gamepad_mode/detail_morph.rs`: hapus `cta_glow` (`accent_glow`) dan `glow_color` (`accent_glow`) pada tombol CTA & morph container.

### 3.3 Background Stage & Top Bar (`background_stage.rs` & `top_bar.rs` — Item 1, 4, 7)
- `ui/src/home_stage/background_stage.rs`: hapus `bg_ambient_ken_burns_anim` (render `ambient_base.inset_0()` langsung, menjaga `bg_detail_zoom_anim` 480ms dan `bg_crossfade` 480ms tetap mulus di FPS native).
- `ui/src/gamepad_mode/top_bar.rs`:
  - Terima `download_progress: Option<f32>`, `morph_phase: DetailMorphPhase`, dan `morph_gen: u64`.
  - Pada chip download kanan atas: ketika `download_progress` adalah `Some(progress)`, bungkus ikon dengan `CircularProgressRing::new(progress).size(ring_size).track_color(t.colors.ring_track).fill_color(t.colors.ring_fill)` (selaras dengan `ui/src/dynamic_island/mod.rs:963-988`).
  - Pada logo horizontal kiri atas: selama `Closed` tampil normal; saat `Expanding | Collapsing` animasikan via `with_animation(("gamepad-top-brand-logo", morph_gen), Animation::new(t.motion.card_morph()).with_easing(ease_out_quint()), ...)` dengan `p = if collapsing { 1.0 - delta } else { delta }`, zoom `1.0 + 0.06 * p`, `opacity(1.0 - p)`, dan overlay blur terpisah; saat `Open` sembunyikan bersih.

### 3.4 Gamepad Shell, Carousel, & Detail Morph (`mod.rs`, `home_carousel.rs`, `detail_morph.rs` — Item 2, 5, 6, 8, 9)
- `ui/src/gamepad_mode/mod.rs`:
  - `build_card_refs`: urutkan kartu terinstal descending berdasarkan `last_played_at` (`Some(ts)` > `None`), tie-breaker `sort_order` asc → `display_name` asc; kartu katalog tetap di kanan.
  - `sync_focused_index_from_library`: selaraskan `controller.focused_index` & `prev_focused_index` dengan `lib.active_install_id` / `lib.selected_catalog_game_id` di `GamepadShell::new`, `reset_overlays`, dan observer `&library`.
  - Sebelum memicu `open_detail`, set `prev_focused_index = focused_index` (dan tandai `caption_anim_enabled = false` selama morph) agar tidak ada animasi track/caption tertinggal saat keluar detail.
  - Kirim `download_progress: Option<f32>` (dari `queue.snapshot.running` via `queue.live_progress_for`, atau `Some(0.0)` saat hanya `queued`), `morph_phase`, dan `morph_gen` ke `render_top_bar`.
- `ui/src/gamepad_mode/home_carousel.rs`:
  - Hapus wrap/unwrap kondisional `gp-home-detail-fade` — gunakan satu struktur root `content` yang stabil lintas seluruh fase (`Closed`, `Expanding`, `Open`, `Collapsing`).
  - Nonaktifkan `track_should_slide` dan `gp-hero-caption-fade` ketika `detail_morph_phase != Closed`.
  - Ganti hard-cut `opacity(0.0)` kartu terfokus saat morph menjadi fade halus tersinkronisasi agar teks/ikon kartu tidak berkedip.
- `ui/src/gamepad_mode/detail_morph.rs`:
  - Satukan pohon elemen gambar hero, `hero_brand`, dan `sheet_el` antara fase animasi dan `Open` (hilangkan percabangan remount `!is_animating`).
  - Perbaiki `hero_crossfade_alpha` menggunakan kurva progres linear/tunda (mis. mulai crossfade di `0.25..0.85` dari durasi) plus interpolasi scale/overscan mulus dari crop wide card menuju full hero sehingga perpindahan gambar wide card → detail terlihat mengalir nyata.

### 3.5 Changelog
- Tambahkan entri perubahan lengkap pada `CHANGELOG.md` di bawah `## [Unreleased]` (gaya Keep a Changelog 1.1.0, Bahasa Inggris, bebas AI slop).
