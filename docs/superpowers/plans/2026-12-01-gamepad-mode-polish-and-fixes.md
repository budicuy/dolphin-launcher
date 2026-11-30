# Gamepad Mode 9-Item Polish & Bugfix Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Gunakan workflow Swarm-driven (`gemini-4-hydrogen-medium` implementer paralel per wave + verifier akhir) atau `superpowers:subagent-driven-development` / `superpowers:executing-plans` untuk mengeksekusi rencana ini task demi task. Setiap step memakai format checkbox (`- [ ]`).

**Goal:** Memperbaiki seluruh 9 bug dan permintaan polish Gamepad Mode (background bebas jitter, morph wide card → detail mulus, focus ring tanpa glow, circular progress ring di ikon download kanan atas, sinkronisasi background saat reopen, urutan wide card berdasarkan terakhir dimainkan, animasi zoom+blur logo kiri atas, hilangkan glitch geser wide card saat keluar detail, hilangkan kedipan judul/ikon/deskripsi wide card) serta mencatatnya di `CHANGELOG.md`.

**Architecture:** Perubahan dibagi menjadi 2 wave paralel tanpa file overlap: Wave 1 menambahkan `last_played_at: Option<u64>` pada `domain`/`storage`/`backend-linux` (Item 6) sekaligus menghilangkan wobble 24s di `BackgroundStage` (Item 1) dan glow fokus di `components` (Item 3). Wave 2 menyatukan pohon elemen + crossfade morph di `detail_morph.rs` (Item 2, 3, 9) secara paralel dengan pembaruan `top_bar.rs`, `home_carousel.rs`, dan `gamepad_mode/mod.rs` (Item 3, 4, 5, 6, 7, 8, 9).

**Tech Stack:** Rust 2024 workspace (`dolphin-domain`, `dolphin-storage`, `dolphin-backend-linux`, `dolphin-components`, `dolphin-ui`), `gpui-ce 0.3.0`, `serde`.

**Spec:** [2026-12-01-gamepad-mode-polish-and-fixes-design.md](file:///home/budicuy/Dokumen/PROJEK/dolphin-launcher/docs/superpowers/specs/2026-12-01-gamepad-mode-polish-and-fixes-design.md)

## Global Constraints

- `config.json` lama tanpa field `last_played_at` wajib tetap ter-deserialize bersih sebagai `None` (`#[serde(default)]`, tanpa bump `schema_version`).
- Urutan Desktop/Classic Sidebar (`sort_order`) tidak boleh berubah — pengurutan `last_played_at` descending hanya berlaku pada `build_card_refs` di Gamepad Mode.
- Jangan menaruh `.opacity(...)` langsung pada node yang memiliki `.backdrop_blur(...)` (aturan GPUI di `drawers.rs:30`: blur overlay harus terpisah atau memakai alpha warna).
- Jangan menghapus drop shadow non-glow (`card_shadow_idle` dengan `bg_overlay_dim`); hanya hapus glow `accent_glow` / `focus_glow_shadow`.
- Seluruh unit test & integration test workspace wajib lulus dan `cargo clippy --workspace --all-targets -- -D warnings` wajib 0 warnings.

## Review Focus

1. **Backward compatibility `config.json` lama tanpa `last_played_at`:** Deserialisasi JSON `PersistedInstall` lama tanpa field `last_played_at` harus menghasilkan `None` dan tetap bisa disimpan ulang (dipin di Task 1).
2. **Stabilisasi fokus saat `last_played_at` menggeser kartu ke index 0 pada `LibrarySynced`:** Saat game di index > 0 diluncurkan lalu `LibrarySynced` memindahkannya ke index 0, `sync_focused_index_from_library` wajib memindahkan `focused_index` & `prev_focused_index` ke index 0 agar fokus & background tidak melompat ke game lain (dipin di Task 4).
3. **Nol remount / re-trigger animasi saat transisi `Open → Collapsing → Closed`:** Wrapper `gp-home-detail-fade` tidak boleh dibungkus/dilepas secara kondisional, dan `track_should_slide` / `gp-hero-caption-fade` wajib nonaktif saat `morph_phase != Closed` (dipin di Task 4).
4. **Animasi logo kiri atas memakai overlay blur aman GPUI:** Node `.backdrop_blur(...)` tidak boleh memiliki `.opacity(...)` langsung; saat `Closed` logo normal, saat `Open` tersembunyi, saat `Expanding`/`Collapsing` beranimasi berlawanan arah (dipin di Task 4).
5. **Crossfade wide card → detail tidak menimpa poster terlalu cepat:** `hero_crossfade_alpha(0.20)` harus masih rendah (`<= 0.15`) agar `poster_layer` terlihat mengembang sebelum `layer_b` masuk penuh di akhir morph (dipin di Task 3).

## Pembagian Wave Eksekusi (Swarm)

- **Wave 1 (Paralel, 0 file overlap):** Task 1 (`gp-w1-last-played`), Task 2 (`gp-w1-focus-bg`)
- **Wave 2 (Paralel setelah Wave 1 selesai, 0 file overlap):** Task 3 (`gp-w2-detail-morph`), Task 4 (`gp-w2-shell-carousel-topbar`)

---

### Task 1: `last_played_at` Timestamp di Domain, Storage, & Launch Backend (Item 6)

**Files:**
- Modify: `crates/domain/src/library.rs:42-75`
- Modify: `crates/storage/src/store.rs:295-345, 548, 739`
- Modify: `crates/backend-linux/src/ops/library_ops.rs:525, 1053`
- Modify: `crates/backend-linux/src/ops/launch_ops.rs:415-455`
- Modify (struct literal `last_played_at: None` saja):
  - `crates/app-state/src/library.rs:149`
  - `crates/app-state/src/dispatcher.rs:156, 407`
  - `crates/home-stage/src/overlays.rs:510, 725`
  - `crates/home-stage/src/sidebar.rs:98, 110, 122`
  - `crates/local-game/tests/local_game.rs:572, 584, 663, 675, 687`
  - `crates/wine-prefix/tests/prefix_ops.rs:128, 146, 164`
  - `crates/backend-linux/tests/download_lifecycle_bugs.rs:257, 332, 460, 539`
  - `crates/backend-linux/tests/linux_backend_e2e.rs:850, 925, 1025, 1391, 2170, 2247, 2337`
  - `ui/src/dynamic_island/panels/downloads_panel.rs:1098`
  - `ui/src/home_stage/home_overlays.rs:896, 998, 1041`
  - `ui/src/gamepad_mode/mod.rs:70` (HANYA tambah `last_played_at: None` di `catalog_synthetic_card`)
  - `ui/src/gamepad_mode/settings_panel.rs:3435`
  - `ui/tests/common/mod.rs:88, 100`
  - `ui/tests/gamepad_mode_ui.rs:1941`
  - `ui/tests/store_and_assets.rs:79, 257`
  - `app/src/lib.rs:200`

**Interfaces:**
- Consumes: (tidak ada)
- Produces:
  - `InstallCard.last_played_at: Option<u64>` (`#[serde(default)]`)
  - `PersistedInstall.last_played_at: Option<u64>` (`#[serde(default)]`, diteruskan di `PersistedInstall::to_card`)
  - `launch_ops.rs`: mencatat `inst.last_played_at = Some(now_unix_ms)` + `save_atomic` + `emit(BackendEvent::LibrarySynced(cards))` saat `spawn_and_track_game_to_log` sukses.

- [ ] **Step 1: Tulis unit test gagal di `crates/storage/src/store.rs`**
  - Test `persisted_install_last_played_at_roundtrip_and_legacy_default`:
    - Deserialisasi JSON `PersistedInstall` lama tanpa kunci `last_played_at` → `inst.last_played_at == None`.
    - Set `inst.last_played_at = Some(1_796_000_000_000)` → roundtrip JSON & `to_card("1.0.0").last_played_at == Some(1_796_000_000_000)`.
- [ ] **Step 2: Jalankan test untuk melihat gagal**
  - Run: `cargo test -p dolphin-storage persisted_install_last_played_at_roundtrip_and_legacy_default`
  - Expected: FAIL (`no field last_played_at`).
- [ ] **Step 3: Implementasikan `last_played_at` di `domain`, `storage`, `library_ops.rs`, `launch_ops.rs`, dan perbarui seluruh struct literal**
  - Di `crates/backend-linux/src/ops/launch_ops.rs` setelah `spawn_and_track_game_to_log(...)` sukses (sekitar baris 444):
    - Ambil `now_ms = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)`.
    - Lock `inner.schema`, cari `inst.id == install_id`, set `inst.last_played_at = Some(now_ms)`, panggil `inner.store.save_atomic(&guard)` (abaikan error jika non-fatal / log), bangun `cards` lewat `inner.sync_cards_and_selected_details(&guard)`, dan emit `BackendEvent::LibrarySynced(cards)`.
- [ ] **Step 4: Jalankan test & clippy**
  - Run: `cargo test -p dolphin-domain -p dolphin-storage -p dolphin-backend-linux --no-fail-fast`
  - Run: `cargo check --workspace --all-targets`
  - Expected: PASS (0 errors).

---

### Task 2: Hapus Background Jitter 24s & Focus Glow Global (Item 1 & Item 3 Shared)

**Files:**
- Modify: `ui/src/home_stage/background_stage.rs:357-386`
- Modify: `components/src/tokens.rs:1191-1208`
- Modify: `components/src/select_dropdown.rs:370-400`

**Interfaces:**
- Consumes: (tidak ada)
- Produces:
  - `BackgroundStage`: `ambient_layer` merender `ambient_base.inset_0()` secara statis (nol Ken Burns 24s jitter, `bg_detail_zoom_anim` 480ms & `bg_crossfade` 480ms tetap aktif).
  - `dolphin_components::focus_glow_shadow(_t: &DesignTokens) -> Vec<BoxShadow>` mengembalikan `Vec::new()`.
  - `SelectDropdown`: item ter-highlight tidak memakai `BoxShadow` `accent_glow`.

- [ ] **Step 1: Tulis unit test di `components/src/tokens.rs`**
  - Test `focus_glow_shadow_returns_empty_without_outer_glow`:
    - `let t = DesignTokens::dark(); assert!(focus_glow_shadow(&t).is_empty());`
- [ ] **Step 2: Jalankan test untuk melihat gagal**
  - Run: `cargo test -p dolphin-components focus_glow_shadow_returns_empty_without_outer_glow`
  - Expected: FAIL (`focus_glow_shadow` masih mengembalikan 2 `BoxShadow`).
- [ ] **Step 3: Implementasikan perbaikan di `components/src/tokens.rs`, `components/src/select_dropdown.rs`, dan `ui/src/home_stage/background_stage.rs`**
  - Di `components/src/tokens.rs:1191-1208`: ubah body `focus_glow_shadow(_t: &DesignTokens) -> Vec<BoxShadow>` menjadi `Vec::new()`.
  - Di `components/src/select_dropdown.rs:370-400`: hapus `row_shadow` berbasis `t.colors.accent_glow` pada item `is_highlighted` (pertahankan border/fill highlight yang bersih).
  - Di `ui/src/home_stage/background_stage.rs:357-386`: ganti blok `if !self.detail_focus_active && !self.ambient_motion_paused { ... bg_ambient_ken_burns_anim ... } else { ... }` menjadi langsung `ambient_base.inset_0().into_any_element()` (bersihkan import/variabel tak terpakai agar clippy 0 warnings; pertahankan API `set_ambient_motion_paused` agar caller eksisting tidak rusak).
- [ ] **Step 4: Jalankan test & clippy**
  - Run: `cargo test -p dolphin-components --no-fail-fast && cargo clippy -p dolphin-components --all-targets -- -D warnings`
  - Expected: PASS (0 warnings).

---

### Task 3: Detail Morph Hero Animation, Unifikasi DOM, Hapus Glow Detail, & `CHANGELOG.md` (Item 2, 3, 9)

**Files:**
- Modify: `ui/src/gamepad_mode/detail_morph.rs`
- Modify: `CHANGELOG.md`

**Interfaces:**
- Consumes: `DetailMorphProps`, `DetailMorphPhase`, `focus_glow_shadow` (Task 2)
- Produces:
  - `hero_crossfade_alpha(p: f32) -> f32`: kurva crossfade tunda & mulus (`((p - 0.20) / 0.65).clamp(0.0, 1.0)`), sehingga `hero_crossfade_alpha(0.0) == 0.0`, `hero_crossfade_alpha(0.20) == 0.0`, dan `hero_crossfade_alpha(1.0) == 1.0` — poster wide card terlihat mengembang dulu sebelum full hero masuk penuh.
  - Satu struktur elemen konsisten untuk gambar hero, `hero_brand`, dan `sheet_el` lintas `Expanding`, `Open`, dan `Collapsing` (tidak remount saat `!is_animating`).
  - Animasi overscan/zoom kontinu dari wide card menuju full hero banner (`overscan` bergerak mulus dari `-0.05` ke `0.0` saat `Expanding`, terbalik saat `Collapsing`).
  - Hapus inline `cta_glow` (`accent_glow`) dan `glow_color` (`accent_glow`) pada tombol CTA & morph container.
  - `CHANGELOG.md`: entri di bawah `## [Unreleased]` merangkum seluruh 9 perbaikan Gamepad Mode dalam Bahasa Inggris, bebas AI slop, sesuai Keep a Changelog 1.1.0.

- [ ] **Step 1: Tulis/perbarui unit test di `ui/src/gamepad_mode/detail_morph.rs`**
  - Test `hero_crossfade_alpha_delays_blend_for_visible_card_morph`:
    - Assert `hero_crossfade_alpha(0.0) == 0.0`, `hero_crossfade_alpha(0.20) <= 0.01`, `hero_crossfade_alpha(0.55) > 0.4`, `hero_crossfade_alpha(0.55) < 0.7`, `hero_crossfade_alpha(1.0) == 1.0`.
  - Pastikan test lama di `ui/tests/gamepad_mode_ui.rs` (`hero_crossfade_alpha_starts_at_zero_and_ends_at_one`) tetap cocok (masih `0.0` di `0.0` dan `1.0` di `1.0`!).
- [ ] **Step 2: Jalankan test untuk melihat gagal**
  - Run: `cargo test -p dolphin-ui hero_crossfade_alpha_delays_blend_for_visible_card_morph`
  - Expected: FAIL (`hero_crossfade_alpha(0.20)` terlalu tinggi).
- [ ] **Step 3: Implementasikan perbaikan di `ui/src/gamepad_mode/detail_morph.rs` dan perbarui `CHANGELOG.md`**
  - Perbarui `hero_crossfade_alpha(p)` menjadi `((p - 0.20) / 0.65).clamp(0.0, 1.0)`.
  - Satukan pohon elemen gambar hero (selalu `.absolute().inset_0().overflow_hidden()` dengan `poster_layer` + `layer_b`, overscan interpolasi `-0.05 * (1.0 - p)` saat morph dan `0.0` saat `Open`), `hero_brand`, dan `sheet_el` agar tidak ganti pohon elemen saat `is_animating` berubah.
  - Hapus `cta_glow` (`accent_glow`) dan `glow_color` (`accent_glow`) di `detail_morph.rs`.
  - Tambahkan catatan perubahan 9 item Gamepad Mode di `CHANGELOG.md` di bawah `## [Unreleased]`.
- [ ] **Step 4: Jalankan test & clippy**
  - Run: `cargo test -p dolphin-ui --lib detail_morph --no-fail-fast`
  - Expected: PASS.

---

### Task 4: Gamepad Shell Sync, Last-Played Sorting, Top Bar Ring & Logo Zoom+Blur, & Carousel Anti-Glitch/Blink (Item 3, 4, 5, 6, 7, 8, 9)

**Files:**
- Modify: `ui/src/gamepad_mode/top_bar.rs`
- Modify: `ui/src/gamepad_mode/home_carousel.rs`
- Modify: `ui/src/gamepad_mode/mod.rs`

**Interfaces:**
- Consumes:
  - `InstallCard.last_played_at: Option<u64>` (Task 1)
  - `dolphin_components::CircularProgressRing`
  - `DetailMorphPhase`
- Produces:
  - `build_card_refs(lib: &LibraryEntity) -> Vec<GamepadCardRef>`: mengurutkan kartu terinstal descending berdasarkan `last_played_at` (`Some(ts)` lebih dulu dari `None`), tie-breaker `sort_order` asc → `display_name` asc; kartu katalog tetap di kanan.
  - `GamepadShell::sync_focused_index_from_library(&mut self, lib: &LibraryEntity)`: menyelaraskan `controller.focused_index` & `prev_focused_index` dengan `lib.active_install_id` / `lib.selected_catalog_game_id` pada `new`, `reset_overlays`, dan observer `&library`.
  - `render_top_bar(...)`: menerima `download_progress: Option<f32>`, `morph_phase: DetailMorphPhase`, dan `morph_gen: u64`; merender `CircularProgressRing` pada ikon download kanan atas saat `download_progress.is_some()`, serta menganimasikan logo horizontal kiri atas (`480ms ease_out_quint()`, zoom `1.0 + 0.06 * p`, `opacity(1.0 - p)`, overlay `backdrop_blur` terpisah tanpa `.opacity()` pada node blur) saat `Expanding`/`Collapsing`.
  - `home_carousel.rs`: menghapus `focus_shadow` (`accent_glow`), mempertahankan satu wrapper root stabil (tanpa wrap/unwrap kondisional `gp-home-detail-fade`), menonaktifkan `track_should_slide` & `gp-hero-caption-fade` saat `detail_morph_phase != Closed`, dan menghaluskan fade kartu terfokus tanpa hard-cut berkedip.

- [ ] **Step 1: Tulis unit test gagal di `ui/src/gamepad_mode/mod.rs`**
  - Test `build_card_refs_sorts_installed_by_last_played_descending_then_sort_order`:
    - 3 install: A (`last_played_at: None`, `sort_order: 0`), B (`last_played_at: Some(1000)`, `sort_order: 2`), C (`last_played_at: Some(2000)`, `sort_order: 1`), plus 1 catalog D.
    - Assert urutan hasil `build_card_refs`: `[Installed(C), Installed(B), Installed(A), Catalog(D)]`.
  - Test `resolve_focused_index_for_library_matches_active_install_and_catalog`:
    - Assert helper pencari indeks untuk `active_install_id = Some("B")` mengembalikan `Some(1)` (bukan `0`), dan untuk `selected_catalog_game_id = Some("D")` mengembalikan `Some(3)`.
  - Test `compute_download_ring_progress_returns_live_progress_when_running_or_queued`:
    - Idle → `None`; queued saja → `Some(0.0)`; running dengan `progress = 0.42` → `Some(0.42)`.
- [ ] **Step 2: Jalankan test untuk melihat gagal**
  - Run: `cargo test -p dolphin-ui build_card_refs_sorts_installed_by_last_played_descending_then_sort_order`
  - Expected: FAIL.
- [ ] **Step 3: Implementasikan perubahan di `top_bar.rs`, `home_carousel.rs`, dan `mod.rs`**
  - Di `ui/src/gamepad_mode/top_bar.rs`:
    - Tambah parameter `download_progress: Option<f32>`, `morph_phase: DetailMorphPhase`, `morph_gen: u64` pada `render_top_bar`.
    - Pada `render_top_icon_chip` (atau `render_download_icon_chip`): jika `Some(progress)`, render `CircularProgressRing::new(progress.clamp(0.0, 1.0)).size(ring_size).track_color(t.colors.ring_track).fill_color(t.colors.ring_fill)` dengan ikon SVG di tengah (`.absolute().inset_0().flex().items_center().justify_center()`) + badge angka di pojok kanan atas.
    - Pada logo horizontal kiri atas: saat `DetailMorphPhase::Closed` render normal; saat `DetailMorphPhase::Open` tidak dirender; saat `Expanding | Collapsing`, bungkus container logo dengan `with_animation(("gamepad-top-brand-logo", morph_gen), Animation::new(t.motion.card_morph()).with_easing(ease_out_quint()), ...)` yang menaikkan ukuran logo `1.0 + 0.06 * p` (`p = if collapsing { 1.0 - delta } else { delta }`), `opacity(1.0 - p)`, dan overlay blur terpisah (`backdrop_blur(px(12.0 * p))` tanpa `.opacity()` pada node blur!).
  - Di `ui/src/gamepad_mode/home_carousel.rs`:
    - Hapus `focus_shadow` (`accent_glow`) pada kartu terfokus (pertahankan `border_2().border_color(border_gamepad_card_focus)` dan `card_shadow_idle`).
    - Nonaktifkan `track_should_slide` dan `should_animate` pada kartu ketika `detail_morph_phase != DetailMorphPhase::Closed`.
    - Nonaktifkan animasi `gp-hero-caption-fade` ketika `detail_morph_phase != DetailMorphPhase::Closed` agar teks/ikon tidak re-trigger `0 -> 1` saat masuk/keluar detail.
    - Ganti conditional wrap/unwrap `gp-home-detail-fade` (`L317-334`) dengan satu container wrapper yang selalu terpasang (saat `Closed` langsung `opacity(1.0)`, saat `Open` `opacity(0.0)`, saat `Expanding`/`Collapsing` animasi `opacity` pada wrapper yang sama) sehingga pohon ancestor anak tidak pernah berubah dan `gp-carousel-track` tidak melompat!
  - Di `ui/src/gamepad_mode/mod.rs`:
    - Perbarui `build_card_refs` dengan sort `last_played_at` descending → `sort_order` asc → `display_name` asc (katalog tetap di kanan).
    - Tambah `sync_focused_index_from_library` dan panggil di `GamepadShell::new`, `reset_overlays`, dan observer `&library` (saat `active_install_id` / `selected_catalog_game_id` / daftar kartu berubah).
    - Sebelum `open_detail`, set `self.prev_focused_index = self.controller.focused_index();` agar tidak ada sisa animasi slide track saat keluar detail.
    - Hitung `download_progress` dari `queue` dan kirim bersama `morph_phase` & `morph_gen` ke `render_top_bar`.
- [ ] **Step 4: Jalankan test & clippy**
  - Run: `cargo test -p dolphin-ui --no-fail-fast && cargo clippy -p dolphin-ui --all-targets -- -D warnings`
  - Expected: PASS (0 warnings).

---

## Verifikasi Akhir

Setelah Wave 1 dan Wave 2 selesai:
- Jalankan audit review + verifikasi segar penuh:
  - `cargo test --workspace --no-fail-fast`
  - `cargo clippy --workspace --all-targets -- -D warnings`
- *(Catatan kuota: `gemini-4-neon-high` tersisa ~3%; cek `swarm{action:"models"}` sebelum spawn verifier — bila habis, beri tahu pengguna terlebih dahulu sebelum mengganti model verifier.)*
