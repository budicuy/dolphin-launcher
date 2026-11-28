# Desain: Video Showcase Demo SaaS "Dolphin Launcher" (2 Menit, Web Promo)

**Tanggal:** 2026-11-29  
**Proyek `motlab`:** `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/`  
**Format:** Landscape 16:9 (`1920×1080`), `30 fps`, durasi total **`120.0s` (`2:00`)**  
**Status:** Draft (Menunggu Persetujuan Desain)

---

## 1. Tujuan, Target, & Nuansa (*Intent & Why*)

Membangun video promosi *product demo* bergaya SaaS modern (seperti video peluncuran Linear / Raycast / Arc) berdurasi **2 menit** untuk ditaruh di halaman web resmi **Dolphin Launcher**.

- **Target Penonton:** Gamer Linux yang ingin bermain game populer (Genshin Impact, Wuthering Waves, Honkai: Star Rail, Zenless Zone Zero, dll.) secara **instan tanpa repot setup** Wine, Proton, prefix, atau skrip manual — semuanya sudah tersedia dalam satu aplikasi.
- **Nuansa (*Tone*):** Menyenangkan, hidup, tajam, dan modern — memakai **teks kinetik Bahasa Inggris** (menjangkau gamer Linux global) + **musik instrumental elektronik/synth-pop upbeat** + efek gerak SaaS halus (tanpa *voiceover* sehingga tetap komunikatif bahkan saat *autoplay muted* di halaman web).
- **Nama Brand & Istilah Konsisten:**
  - Nama aplikasi di seluruh video, intro, teks kinetik, dan endcard adalah **`Dolphin Launcher`** (dengan huruf `h`, menggunakan emblem Twin Dolphin asli + tipografi vektor tajam `Dolphin Launcher` beserta hati pink di atas huruf `i`).
  - Sisa tulisan `"HyperX Gaming Launcher"` pada area screenshot (mis. titlebar) dipotong atau disamarkan rapi menjadi **`Dolphin Launcher`**.
  - Nama runner di seluruh teks promosi ditulis **`Proton`** (bukan `"HyperX-Proton"`).
- **Tema Panggung (*Stage Polarity*):** **Dark SaaS Stage** bergaya Linear / Raycast (`#070911` obsidian gelap + pendaran gradien `#F33CE9` magenta / `#7C3AED` violet / `#60EFFF` cyan + tipografi putih bersih + badge resmi Flathub varian gelap), sehingga transisi dari intro, UI gelap launcher, dan video mode switch menyatu 100% mulus.

---

## 2. Target, Batasan, & Anti-Target

### Goals
1. **Mempertahankan desain UI asli 100%:** Menggunakan screenshot resolusi tinggi asli dari `/usr/local/bin/hyperx-launcher`, dipotong (*cropped*) rapi menjadi layer-layer UI yang dapat digerakkan secara independen (window, sidebar, Dynamic Island, modal, kartu game, settings split-pane) dan dianimasikan di atas panggung 2.5D di `motlab` — **tanpa menggambar ulang atau mengubah bentuk desain UI asli aplikasi**.
2. **Pembukaan memakai animasi startup kita dengan ejaan `Dolphin Launcher`:** Scene pertama menjalankan koreografi animasi startup 60fps kita (busur orbital → emblem Twin Dolphin lock + shockwave → luncur ke kiri → *reveal* wordmark + hati pink + kilau diagonal) yang telah disesuaikan ejaannya menjadi **`Dolphin Launcher`** agar 100% konsisten dengan seluruh video; dan video transisi mode `dolpin-transition-1080p60.mp4` (bebas teks) dipakai langsung saat berpindah ke Gamepad Mode.
3. **Audio baru non-PS5:** Tidak menggunakan audio PS5 yang kemarin kita buat; seluruh video 2 menit diiringi **soundtrack instrumental SaaS upbeat baru (~118 BPM)** yang sinkron dengan potongan babak + aksen *pop/swish* SaaS ringan.
4. **Penutup Flathub Resmi:** Endcard menampilkan logo **Dolphin Launcher**, tagline *"Linux Gaming. Instant."*, serta badge **"Available on Flathub"** lengkap dengan **logo resmi Flathub** (SVG vektor resmi).

### Non-Goals
- *Voiceover* / narasi suara manusia atau AI TTS.
- Perekaman layar live mentah panjang (*raw screen recording walkthrough*).
- Mengubah atau mendesain ulang komponen UI asli `hyperx-launcher` di dalam video.
- Memakai ulang SFX/chime PS5 dark-heroic dari proyek startup/launcher.

### Anti-Goals
- Tampilan seperti slideshow PowerPoint statis (setiap detik harus ada gerak kamera halus, *parallax*, kursor/fokus animasi, atau transisi terukur).
- Teks UI di screenshot menjadi buram/kekecilan sehingga tak terbaca di 1080p.
- Terlihat data pribadi/OS bar Linux/notifikasi sistem milik pengguna pada screenshot.
- Audio PS5 ikut terbawa dari file `footage/*.mp4` ke hasil akhir.

---

## 3. Pendekatan yang Dipertimbangkan (*Approaches*)

1. **Pendekatan A — Hybrid Cinematic (Screenshot + Live Screen Recording 60fps):** Memakai rekaman layar live `gpu-screen-recorder` digabung stage 2.5D. *Trade-off:* Risiko artefak kompresi layar & kurang presisi di 4K. Tidak dipilih.
2. **Pendekatan B (DIPILIH PENGGUNA) — 100% Motion Graphics dari Screenshot Tajam Terpotong + Video Startup/Transisi Asli di `motlab`:**
   - **Alasan dipilih:** Menjaga 100% keaslian desain UI `hyperx-launcher` sambil memberi ketajaman maksimal (crisp di 1080p hingga 4K), kontrol animasi kamera/layer milidetik-presisi, nol artefak rekam layar, dan tetap memasukkan video startup & transisi 60fps asli via `/__motlab/footage.js`.
3. **Pendekatan C — Live Screen-Recording Edit Cepat:** *Trade-off:* Terlihat seperti tutorial biasa, kurang *wow-factor* untuk landing page SaaS. Tidak dipilih.

---

## 4. Pengumpulan Bahan & Struktur Aset

Seluruh proyek disimpan terpisah di `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/` (tidak memindahkan atau mengubah file asli di repo `hyperx-launcher` atau proyek `motlab` sebelumnya):

```text
dolphin-showcase-video/
  project.json                    # fps: 30, qp: 20, 9 scenes (120.0s), 1 soundtrack + 1 sfx mix
  footage/
    mode-transition.mp4           # copy dari dolpin-transition-1080p60.mp4 (video-only saat mix!)
  assets/
    brand/
      emblem.png                  # copy dari assets/layers/emblem.png
      heart.png                   # copy dari assets/layers/heart.png (hati pink di atas huruf 'i')
      flathub-logo.svg            # SVG logo resmi Flathub (diambil dari aset resmi Flathub)
      flathub-badge-en.svg        # referensi badge resmi "Available on Flathub" (varian gelap)
    fonts/
      Inter-Bold.ttf, Inter-SemiBold.ttf, Inter-Medium.ttf, JetBrainsMono-SemiBold.ttf
    screenshots/                  # capture bersih 16:9 window hyperx-launcher (via grim + hyprctl)
      classic-home-genshin.png    # Classic Mode Home (Genshin Impact)
      classic-home-wuwa.png       # Classic Mode Home (Wuthering Waves)
      classic-home-hsr.png        # Classic Mode Home (Honkai: Star Rail)
      classic-home-zzz.png        # Classic Mode Home (Zenless Zone Zero)
      classic-island-menu.png     # Dynamic Island expanded (Downloads / Settings)
      classic-global-settings.png # Global Settings (kartu Proton updater & lifecycle)
      classic-download-wizard.png # Download Wizard / Queue modal
      classic-game-settings.png   # Game Settings (Prefix & Shader Cache)
      gamepad-home.png            # Gamepad Mode Home Carousel
      gamepad-detail.png          # Gamepad Mode Game Detail View
      gamepad-settings.png        # Gamepad Mode Split-Pane Settings
    crops/                        # potongan layer presisi PNG lossless dari screenshots/
      (sidebar, dynamic-island pill/panel, hero CTA, carousel cards, settings panes, proton card, dll.)
  audio/
    soundtrack.wav                # 120.0s 48kHz stereo musik SaaS upbeat baru (bukan PS5)
    ui-accents.wav                # 120.0s 48kHz stereo aksen klik/whoosh SaaS halus sinkron EVENTS
  scenes/
    01-startup-intro.html ... 09-flathub-finale.html
```

### Prosedur Capture Screenshot Bersih (Otomatis & Aman)
- Mem-backup `~/.config/hyperx-launcher/config.json` terlebih dahulu sebelum sesi capture dan mengembalikannya utuh setelah selesai.
- Meluncurkan `/usr/local/bin/hyperx-launcher` di Hyprland (sekali pada mode Classic, sekali pada mode Gamepad), membaca geometri window lewat `hyprctl clients -j`, lalu memotret tepat area isi window aplikasi (memotong titlebar OS / Waybar / teks `"HyperX Gaming Launcher"`) memakai `grim -g`.
- Untuk **Scene 5 (Downloads)** (karena game sudah terinstall lokal): memotret UI Download Wizard / Queue panel asli tanpa mengunduh file game beneran, lalu menganimasikan progress bar & kecepatan unduh halus di atas potongan panel asli tanpa mengubah bentuk desainnya.
- Untuk **Scene 8 (Under the Hood)**: memotret **Global Settings** (`classic-global-settings.png`) secara terpisah untuk kartu **Proton** asli (nama teks disesuaikan ke `Proton`) dan **Game Settings** (`classic-game-settings.png`) untuk kartu Prefix & Shader Cache.
- Seluruh path lokal/profil sensitif yang sempat terlihat pada screenshot dinetralkan rapi (`Player` / `~/Games`).

---

## 5. Storyboard & Pembagian 9 Scene (`120.0s` Tepat)

Setiap scene mengikuti kontrak `motlab` (`canvas #c`, `window.renderAt(t)`, `window.TOTAL`, `window.ready`, `window.EVENTS`, `?t=`, `?scale=`) dan menggunakan satu konstanta `B` untuk semua beat time agar mudah disetel.

| # | Scene | Waktu | Durasi | Konten Visual, Potongan UI Asli, & Teks Kinetik (English) |
| :-: | :--- | :--- | :-: | :--- |
| 1 | `01-startup-intro.html` | `0:00 – 0:05` | `5.0s` | Koreografi startup 60fps asli kita (busur orbital → emblem Twin Dolphin lock + shockwave → luncur ke kiri → *reveal* **`Dolphin Launcher`** dengan hati pink + kilau diagonal `4.50s`), diakhiri `0.50s` *luminous dark blur-dissolve* mulus ke Dark SaaS Stage. |
| 2 | `02-problem-hook.html` | `0:05 – 0:15` | `10.0s` | **The Hook:** Kartu-kartu terminal/Wine/prefix rumit melayang sebentar lalu tersapu rapi oleh gelombang warna brand (`#F33CE9` → `#7C3AED` → `#60EFFF`) di atas panggung gelap `#070911`. Headline: *"Linux gaming shouldn't feel like a terminal."* → *"Meet **Dolphin Launcher**. Instant gaming, zero setup."* |
| 3 | `03-classic-library.html` | `0:15 – 0:32` | `17.0s` | **Classic Mode & Game Library:** Screenshot asli Classic Mode tampil dalam frame 2.5D dengan *slow camera drift*. Kursor animasi berpindah di potongan sidebar (Genshin → WuWa → HSR → ZZZ), memicu *crossfade* mulus antar 4 screenshot latar asli. Headline: *"All your favorite worlds. One unified library."* |
| 4 | `04-dynamic-island.html` | `0:32 – 0:46` | `14.0s` | **Dynamic Island HUD:** Kamera *punch-in* halus ke bagian atas UI; potongan layer Dynamic Island pill mengembang mulus ke screenshot asli menu hub (notifikasi, antrean, pengaturan cepat) sambil latar UI sedikit *dim*. Headline: *"Dynamic Island HUD. Status & controls, always one click away."* |
| 5 | `05-instant-downloads.html` | `0:46 – 1:01` | `15.0s` | **Native Downloads & Updates:** Menampilkan screenshot asli Download Wizard / Queue Panel dalam *spotlight* terukur dengan *callout* chip vektor (Multi-Worker Engine, Speed Throttle, Background Queue) serta animasi progress bar halus di atas panel asli. Headline: *"Native multi-worker downloads. Built right in."* |
| 6 | `06-mode-transition.html` | `1:01 – 1:07` | `6.0s` | **Desk to Couch Transition:** Classic Mode mengalami *blur-in* singkat (`0.5s`) → memutar `footage/mode-transition.mp4` (`1.65s` asli, bebas teks) → *blur-out* membuka Gamepad Mode penuh, lengkap dengan teks transisi *"Desk to couch — seamlessly."* |
| 7 | `07-gamepad-console.html` | `1:07 – 1:28` | `21.0s` | **Console-Grade Gamepad Mode:** Screenshot asli Gamepad Mode Home Carousel (gerakan *pan/focus* antar kartu game) → *smooth morph* ke screenshot asli Game Detail View → geser bersih ke screenshot asli Split-Pane Gamepad Settings (D-pad focus highlight bergerak di daftar kategori). Headline: *"Console-grade Gamepad Mode. Full controller navigation."* |
| 8 | `08-under-the-hood.html` | `1:28 – 1:47` | `19.0s` | **Everything Included (Bento Showcase):** Layout *bento grid* 2×2 beranimasi memadukan potongan screenshot asli (`classic-global-settings.png` & `classic-game-settings.png`) & angka spesifikasi tajam: **(1) Auto-Updated Proton**, **(2) Isolated Wine Prefixes & Shader Cache**, **(3) 0 MiB VRAM System Tray Standby**, **(4) 100% Pure Rust + GPUI**. Headline: *"Proton, prefixes, shader cache — handled automatically."* |
| 9 | `09-flathub-finale.html` | `1:47 – 2:00` | `13.0s` | **Grand Finale & Flathub CTA:** Montase *parallax* singkat layar Classic + Gamepad meluncur ke belakang → panggung gelap tenang & simetris di tengah: emblem Twin Dolphin + **`Dolphin Launcher`** + tagline *"Linux Gaming. Instant."* → muncul badge gelap resmi **"Available on Flathub"** lengkap dengan **logo resmi Flathub** + kilau *specular sheen* penutup (tahan diam presisi di 3 detik terakhir). |

---

## 6. Desain Audio (`soundtrack.wav` + `ui-accents.wav`)

- **Nol Audio PS5:** Klip di `footage/mode-transition.mp4` hanya dipakai trek videonya; tidak dimasukkan ke array `"audio"` di `project.json`.
- **Soundtrack Utama (`audio/soundtrack.wav`, `120.0s`, `48 kHz` Stereo):**
  - Musik instrumental elektronik/synth-pop modern yang ceria, enerjik, dan bersih (`118 BPM`, tangga nada mayor/uplifting modern — kontras dengan nuansa gelap PS5), dirender bersih memakai WebAudio `OfflineAudioContext` Chrome (bassline *bouncy* hangat, *plucked synth* ritmis, pad atmosfer cerah, perkusi ringan *tight*, dengan variasi aransemen per babak: intro halus di `0:00–0:05`, *groove* penuh di `0:15`, *break* singkat elegan saat Mode Transition `1:01`, klimaks cerah di `1:07–1:47`, dan resolusi bersih di `1:56–2:00`).
- **Aksen UI & Transisi (`audio/ui-accents.wav`):**
  - Efek klik/pop/swish SaaS super ringan & ceria (bukan SFX PS5) yang diselaraskan otomatis ke timestamp `window.EVENTS` tiap scene.
  - Level mix seimbang (`mean ~ -15 dB`, `peak <= -1.2 dB`, nol clipping).

---

## 7. Keputusan yang Diambil oleh Agent (*Agent Calls*)

Hal-hal berikut diputuskan dengan default terbaik untuk video promo web SaaS (pengguna dapat mengubahnya sebelum menyetujui desain):
1. **Framerate & Resolusi:** `1920×1080 @ 30 fps` (standar web promo 2 menit, halus & cepat di-export; bisa diubah ke `60 fps` jika diinginkan).
2. **Musik di 5 Detik Pertama (Startup Intro):** Musik SaaS upbeat mulai mengalun lembut sejak `0:00` mengiringi intro startup (tanpa audio PS5 lama agar keseluruhan video 2 menit punya satu identitas audio yang ceria & konsisten).
3. **Capture Screenshot Otomatis:** Mengambil screenshot langsung dari `/usr/local/bin/hyperx-launcher` via `grim` + `hyprctl` dengan backup/restore otomatis `config.json`, memotong titlebar OS / `"HyperX Gaming Launcher"`, dan menetralkan info pribadi (`Player` / `~/Games`).
4. **Badge Penutup:** Menggunakan teks resmi **"Available on Flathub"** bersama **logo vektor resmi Flathub** varian gelap di bawah logo **Dolphin Launcher**.

---

## 8. Ruang untuk Builder (*Left to the Builder*)
- Detail easing, kurva kamera 2.5D, sudut *tilt*, dan tata letak potongan layer PNG (`assets/crops/`) di tiap scene.
- Skrip helper Python untuk memotong layer dari screenshot penuh (`scripts/crop_ui_layers.py`) dan skrip render musik/SFX via Chrome `OfflineAudioContext`.
- Verifikasi visual setiap scene memakai `motlab stills` + `contact_sheet.py` sebelum membuka viewer `motlab` untuk review pengguna (serta aturan `motlab`: jangan menjalankan `motlab render` kecuali pengguna meminta eksplisit).
