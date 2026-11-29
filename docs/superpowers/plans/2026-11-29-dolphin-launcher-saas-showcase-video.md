# Dolphin Launcher — 2-Minute SaaS Showcase Demo Video Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Gunakan workflow **Swarm-driven (`gemini-4-hydrogen-low` / model worker pilihan pengguna + verifier `gemini-4-neon-high`)** atau `superpowers:subagent-driven-development`. Langkah memakai syntax checkbox (`- [ ]`).

**Goal:** Membangun proyek `motlab` video showcase demo SaaS berdurasi tepat **2 menit (`120.0s`, `1920×1080 @ 60fps`)** untuk **Dolphin Launcher** di `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/` menggunakan screenshot asli `dolphin-launcher` yang dipotong rapi menjadi layer-layer UI (mempertahankan desain UI asli 100%), dibuka dengan intro startup `Dolphin Launcher`, diiringi soundtrack SaaS upbeat baru (tanpa audio PS5), dan ditutup badge resmi **"Available on Flathub"** beserta logo **Dolphin Launcher** & **Flathub**.

**Architecture:** Proyek `motlab` multi-scene (`9` halaman HTML independen berjumlah total `120.0s`) yang berbagi modul panggung Dark SaaS (`assets/common.js`) untuk konsistensi warna, tipografi kinetik, bingkai kaca 2.5D, dan kursor animasi. Aset UI asli dikumpulkan otomatis dari `/usr/local/bin/dolphin-launcher` memakai `hyprctl` + `grim` (dengan backup & restore aman `config.json`) lalu dipotong menjadi layer PNG lossless ber-manifest (`assets/crops/manifest.json`). Audio 2 menit dirender lewat Chrome `OfflineAudioContext` menjadi `audio/soundtrack.wav` (musik upbeat 118 BPM) dan `audio/ui-accents.wav` (aksen SaaS sinkron `window.EVENTS`).

**Tech Stack:** `motlab` v0.4.1 (`CHROME=/usr/bin/google-chrome-stable`), HTML5 Canvas 2D + `/__motlab/footage.js`, Node.js + Chrome `OfflineAudioContext` (audio synthesis), Python 3 + Pillow (crop & contact sheets), `grim` + `hyprctl` (Wayland capture), `ffmpeg`/`ffprobe`.

**Spec:** `docs/superpowers/specs/2026-11-29-dolphin-launcher-saas-showcase-video-design.md`

## Global Constraints

- Lokasi proyek terpisah: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/` — **dilarang** memindahkan atau mengubah file asli di repo `dolphin-launcher` maupun proyek `dolpin-startup-video` / `dolpin-transition-enter-gamepad`.
- Resolusi & framerate: `1920×1080` (`16:9`), `fps: 60`, `qp: 20`, total durasi persis **`120.0s`** (`5+10+17+14+15+6+21+19+13 = 120.0s`).
- Nama brand konsisten di seluruh video: **`Dolphin Launcher`** (dengan huruf `h`), nama runner **`Proton`** (bukan `HyperX-Proton`), dan tidak boleh ada teks `"Dolphin Launcher"` yang tersisa terlihat di frame mana pun.
- **Pertahankan 100% desain UI asli:** Seluruh layar produk memakai screenshot asli `/usr/local/bin/dolphin-launcher` dan potongan layer PNG lossless (`assets/crops/`) — jangan menggambar ulang UI dari nol.
- **Tema Panggung:** Dark SaaS Stage (`#070911` obsidian gelap + pendaran `#F33CE9` magenta, `#7C3AED` violet, `#60EFFF` cyan + tipografi putih `#F8FAFC`, font lokal `Inter` & `JetBrains Mono`).
- **Nol Audio PS5:** `footage/mode-transition.mp4` hanya dipakai trek videonya; seluruh audio berasal dari `audio/soundtrack.wav` (upbeat SaaS 118 BPM) + `audio/ui-accents.wav` (aksen SaaS halus).
- **Aturan `motlab`:** Seluruh perintah Chrome (`stills`, `events`, `edit`) wajib memakai `CHROME=/usr/bin/google-chrome-stable`; **JANGAN jalankan `motlab render` atau `motlab video`** — biarkan pengguna me-review di viewer dan klik Export sendiri.
- **Backup aman `config.json`:** Jika sesi capture mengubah `~/.config/dolphin-launcher/config.json`, wajib dibackup sebelum capture dan dikembalikan identik (terverifikasi SHA-256) di blok `finally`.

## Review Focus

1. **Sisa teks `"Dolphin"` / `"Dolpin"` (tanpa `h`) atau data pribadi di screenshot/scene** → diverifikasi dengan pemeriksaan visual *contact sheet* dan skrip masking di Task 1 & audit akhir Verifier (nol kemunculan `"Dolphin"` / `"Dolpin"` di layar akhir!).
2. **Kebocoran audio PS5 dari `footage/mode-transition.mp4`** → `project.json` hanya memuat `audio/soundtrack.wav` dan `audio/ui-accents.wav` (bukan `footage/*.mp4`), diverifikasi di Task 2 & Task 6.
3. **Kegagalan `window.ready` atau blank frame saat `motlab stills` pada scene ber-footage / ber-font / ber-SVG** → setiap scene wajib men-set `window.ready` sebelum `await`, menunggu semua `Image` & `FontFace` selesai load, dan dibuktikan dengan contact sheet non-blank di Task 3, 4, 5.
4. **Ketidakcocokan durasi total atau audio clipping/desync** → jumlah `window.TOTAL` seluruh 9 scene harus tepat `120.0s` sama dengan durasi `soundtrack.wav` & `ui-accents.wav` (`ffprobe`), `max_volume <= -1.0 dB` (nol clipping), dan seluruh timestamp `ui-accents.wav` diambil langsung dari `motlab events` (Task 6).
5. **Kegagalan restore `~/.config/dolphin-launcher/config.json` atau proses `dolphin-launcher` tertinggal hidup setelah capture** → skrip capture wajib menggunakan `try/finally` untuk mengembalikan `config.json` persis SHA-256 awal dan menghentikan proses capture sementara (Task 1).

---

### Task 1: Capture Screenshot Asli `dolphin-launcher`, Crop Layer UI, & Aset Brand/Flathub

**Files:**
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/scripts/capture_launcher.py`
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/scripts/crop_ui_layers.py`
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/assets/screenshots/*.png` (11 screenshot bersih 16:9)
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/assets/crops/*.png` + `assets/crops/manifest.json`
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/assets/brand/{emblem.png,heart.png,flathub-logo.svg,flathub-badge-en.svg}`
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/assets/fonts/{Inter-Bold.ttf,Inter-SemiBold.ttf,Inter-Medium.ttf,JetBrainsMono-SemiBold.ttf}`
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/footage/mode-transition.mp4`

**Interfaces:**
- Consumes: `/usr/local/bin/dolphin-launcher`, `~/.config/dolphin-launcher/config.json` (read/temp-backup/restore), `/home/budicuy/Dokumen/PROJEK/dolpin-transition-enter-gamepad/out/dolpin-transition-1080p60.mp4`, `/home/budicuy/Dokumen/PROJEK/dolpin-startup-video/assets/layers/{emblem,heart}.png`, `/home/budicuy/Dokumen/PROJEK/dolphin-launcher/assets/fonts/*.ttf`.
- Produces:
  - 11 screenshot bersih 16:9 di `assets/screenshots/`: `classic-home-genshin.png`, `classic-home-wuwa.png`, `classic-home-hsr.png`, `classic-home-zzz.png`, `classic-island-menu.png`, `classic-global-settings.png`, `classic-download-wizard.png`, `classic-game-settings.png`, `gamepad-home.png`, `gamepad-detail.png`, `gamepad-settings.png` (semua bebas OS bar, titlebar `"Dolphin Launcher"`, dan teks `"HyperX-Proton"` sudah dibersihkan rapi jadi `"Proton"` / `"Dolphin Launcher"` di area teks terkait tanpa mengubah desain UI!).
  - Layer crop lossless di `assets/crops/` + `assets/crops/manifest.json` berisi `{ "<name>": { "file": "...", "source": "...", "x": int, "y": int, "w": int, "h": int, "src_w": int, "src_h": int } }` (minimal: `sidebar.png`, `island-pill.png`, `island-panel.png`, `download-panel.png`, `proton-card.png`, `prefix-card.png`, `gamepad-carousel.png`, `gamepad-settings-pane.png`).
  - `assets/brand/flathub-logo.svg` & `assets/brand/flathub-badge-en.svg` (SVG resmi valid), `assets/brand/emblem.png`, `assets/brand/heart.png`, `assets/fonts/*.ttf`, `footage/mode-transition.mp4`.

- [ ] **Step 1: Salin aset brand, font, dan footage, serta unduh SVG resmi Flathub**

Salin (jangan pindahkan!) `emblem.png`, `heart.png`, `Inter-*.ttf`, `JetBrainsMono-SemiBold.ttf`, dan `dolpin-transition-1080p60.mp4` → `footage/mode-transition.mp4`. Unduh badge resmi Flathub (`https://flathub.org/assets/badges/flathub-badge-en.svg` atau mirror resmi Flathub) dan ekstrak/simpan juga ikon 4-bentuk resmi Flathub (`flathub-logo.svg`) yang bersih untuk tema gelap (`#FFFFFF`). Verifikasi ukuran > 0 dan valid XML/SVG.

- [ ] **Step 2: Buat `scripts/capture_launcher.py` untuk mengambil 11 screenshot bersih dari `/usr/local/bin/dolphin-launcher`**

- Catat SHA-256 `~/.config/dolphin-launcher/config.json` & backup ke temporary file; wajib kembalikan di `finally` dan verifikasi SHA-256 kembali identik (Review Focus #5).
- Set `startup_video_enabled: false` sementara di config backup selama sesi capture agar launcher langsung masuk ke UI (tanpa nunggu 4.5s startup tiap kali), matikan saat selesai!
- Jalankan `/usr/local/bin/dolphin-launcher` dengan `DOLPHIN_UI_CHILD=1` (menghindari tray supervisor tertinggal), temukan geometri window lewat `hyprctl clients -j` (kelas/title `dolphin-launcher`), pastikan ukuran 16:9 bersih (resize/focus via `hyprctl dispatch` jika perlu), navigasi antar game & layar (via keyboard/click automation `ydotool`/`wtype`/Hyprland atau `hyprctl` / `python` uinput — cek tool yang tersedia dulu; jika perlu fallback bersih, potret Classic Mode & Gamepad Mode dan navigasi pakai keystroke standar `Tab`/`Arrow`/`Enter`/`Escape`!), dan ambil screenshot lewat `grim -g`.
- Inspeksi visual semua screenshot dengan membangun contact sheet `/tmp/raw-screenshots-sheet.jpg` dan membacanya via `read_file` untuk memastikan 100% tajam, tidak hitam/kosong, dan tidak memotong UI!

- [ ] **Step 3: Buat `scripts/crop_ui_layers.py` untuk masking teks lama & memotong layer UI presisi**

- Bersihkan/samarkan rapi (pakai sampling warna latar lokal + font `Inter` lokal) jika ada teks `"Dolphin Launcher"`, `"HyperX-Proton"` → `"Proton"`, atau username `/home/budicuy` → `~/Games` pada screenshot terkait (Review Focus #1).
- Potong layer-layer kunci ke `assets/crops/*.png` dan tulis `assets/crops/manifest.json` lengkap dengan koordinat sumber `(x, y, w, h, src_w, src_h)`.

- [ ] **Step 4: Verifikasi seluruh aset Task 1**

Run: `python3 -c "import json, pathlib; m=json.load(open('/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/assets/crops/manifest.json')); print('crops:', len(m)); assert len(m)>=6"` + cek ukuran & dimensi semua file di `assets/screenshots/`, `assets/crops/`, `assets/brand/`, `footage/mode-transition.mp4`, dan pastikan `~/.config/dolphin-launcher/config.json` kembali ke SHA-256 semula.

---

### Task 2: Project Scaffold (`project.json`), Shared Dark SaaS Engine (`assets/common.js`), & 120s Upbeat SaaS Soundtrack

**Files:**
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/project.json`
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/assets/common.js`
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/scripts/render_soundtrack.mjs`
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/audio/soundtrack.wav`

**Interfaces:**
- Consumes: `assets/fonts/*.ttf` (atau jalur relatif `../assets/fonts/`), Chrome `/usr/bin/google-chrome-stable` (`OfflineAudioContext`).
- Produces:
  - `project.json` dengan `fps: 60`, `qp: 20`, daftar 9 scene (`scenes/01-startup-intro.html` .. `scenes/09-flathub-finale.html`), dan `audio` array hanya berisi `audio/soundtrack.wav` (`start: 0, volume: 0.88`) dan `audio/ui-accents.wav` (`start: 0, volume: 0.90`) — **nol entri `footage/*.mp4` di `audio`** (Review Focus #2).
  - `assets/common.js` mengekspor:
    - Konstanta: `W = 1920`, `H = 1080`, `TAU`, `PALETTE` (`bg: '#070911'`, `surface: '#0F1322'`, `magenta: '#F33CE9'`, `violet: '#7C3AED'`, `cyan: '#60EFFF'`, `ice: '#F8FAFC'`, `muted: '#94A3B8'`).
    - Easing: `clamp`, `lerp`, `prog`, `outCubic`, `outQuart`, `outExpo`, `inOutCubic`, `outBack`, `sineBell`.
    - Loaders: `initCanvas()` (membaca `?scale=`, mengembalikan `{ cv, ctx, scale }`), `loadBrandFonts()`, `loadImage(url)`.
    - Renderers: `drawDarkStageBg(ctx, t, opts)` (latar `#070911` + grid subtle + pendaran ambient magenta/violet/cyan yang selalu bergerak pelan), `drawWindowFrame(ctx, img, rect, opts)` (bingkai kaca 2.5D *dark-glass* dengan *rounded corners*, highlight bezel tipis, shadow lembut, dan *camera zoom/pan/tilt* tanpa memotong/mengubah UI asli!), `drawKineticHeadline(ctx, text, x, y, p, opts)` (sentence-case Inter Bold, tight tracking `-2%`, *word-by-word rise & sharpen* stagger `0.07s` per `style-rules.md`!), `drawEyebrowChip(ctx, label, x, y, p, accentColor)`, `drawCursor(ctx, x, y, clickP, alpha)`, `drawSpotlight(ctx, cutoutRect, dimAlpha, accentColor)`.
  - `audio/soundtrack.wav` (`120.000s`, `48000 Hz`, 2ch PCM 16-bit, upbeat SaaS synth-pop `118 BPM`, `mean` ~ `-16` s.d. `-14 dB`, `max <= -1.2 dB`, nol clipping, tanpa suara PS5).

- [ ] **Step 1: Tulis `project.json` (60fps, 9 scenes, audio non-PS5)**

- [ ] **Step 2: Implementasikan `assets/common.js`**

Pastikan semua fungsi *pure*, deterministik terhadap `t` (nol `Date.now()` / `Math.random()` tidak ber-seed), mendukung `?scale=1` dan `?scale=2` (4K sharp!), dan tidak melempar error jika dipanggil di `t = 0` atau `t = TOTAL`.

- [ ] **Step 3: Implementasikan `scripts/render_soundtrack.mjs` dan render `audio/soundtrack.wav` (`120.0s`)**

Komposisikan musik instrumental SaaS *upbeat* yang menyenangkan, modern, dan rapi pada **`118 BPM`** (progresi mayor uplifting mis. `Fmaj7 – G6 – Em7 – Am9` / `C major` modern — kontras total dengan dark PS5 `Dsus2`!), lengkap dengan variasi dinamika yang mengikuti 9 babak:
- `0:00–0:05` (Startup Intro): *pad* hangat + arpeggio kristal lembut bangun pelan.
- `0:05–0:15` (Problem Hook): *pulse* ringan → *riser* ceria di `0:14` masuk ke drop groove.
- `0:15–1:01` (Classic + Island + Downloads): *groove* penuh *bouncy* (bassline bulat, pluck synth ceria, hi-hat/kick lembut ala Raycast/Apple promo).
- `1:01–1:07` (Mode Transition): *mini-break* atmosferik + lift singkat.
- `1:07–1:47` (Gamepad Mode + Bento Tech): puncak energi paling fun & penuh warna.
- `1:47–2:00` (Flathub Finale): *outro* hangat yang melandai rapi ke kord akhir bersih di `1:57` dan larut ke sunyi mulus di `2:00.00`.

- [ ] **Step 4: Verifikasi `audio/soundtrack.wav` & `assets/common.js`**

Run: `ffprobe -v error -show_entries format=duration:stream=codec_name,sample_rate,channels -of default=noprint_wrappers=1 /home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/audio/soundtrack.wav && ffmpeg -hide_banner -i /home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/audio/soundtrack.wav -af volumedetect -f null - 2>&1 | grep -E "mean_volume|max_volume"`
Expected: `duration=120.000000`, `sample_rate=48000`, `channels=2`, `max_volume <= -1.0 dB`.

---

### Task 3: Scenes 1–3 (`01-startup-intro`, `02-problem-hook`, `03-classic-library`)

**Files:**
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/scenes/01-startup-intro.html` (`TOTAL = 5.0`)
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/scenes/02-problem-hook.html` (`TOTAL = 10.0`)
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/scenes/03-classic-library.html` (`TOTAL = 17.0`)

**Interfaces:**
- Consumes: Task 1 (`assets/brand/{emblem,heart}.png`, `assets/screenshots/classic-home-{genshin,wuwa,hsr,zzz}.png`, `assets/crops/sidebar.png`, `assets/crops/manifest.json`), Task 2 (`assets/common.js`).
- Produces: 3 halaman scene compliant `motlab` dengan `window.TOTAL` tepat (`5.0`, `10.0`, `17.0`) dan `window.EVENTS` terisi untuk setiap beat utama.

- [ ] **Step 1: Buat `scenes/01-startup-intro.html` (`5.0s`)**

Adaptasi koreografi startup 60fps dari `dolpin-startup-video/scenes/01-startup.html` (busur orbital → Twin Dolphin lock + shockwave → luncur kiri → *reveal* wordmark + hati pink di atas `i` + diagonal specular sheen `source-atop`), dengan ejaan wordmark **`Dolphin Launcher`** (dengan `h`, memakai `Inter Bold` + gradient/magenta `L` yang harmonis dengan emblem Twin Dolphin & `heart.png`!), diakhiri `0.50s` *luminous dark blur-dissolve* mulus ke `#070911`.

- [ ] **Step 2: Buat `scenes/02-problem-hook.html` (`10.0s`)**

*The Hook*: 3 kartu kaca terminal mini melayang (menunjukkan keribetan setup manual: `WINEPREFIX=…`, `protontricks`, `tar -xf proton`) → tersapu bersih oleh gelombang cahaya magenta→violet→cyan di `t = 4.6s` → headline kinetik *"Linux gaming shouldn't feel like a terminal."* → *"Meet **Dolphin Launcher**. Everything ready. One click."*

- [ ] **Step 3: Buat `scenes/03-classic-library.html` (`17.0s`)**

Menampilkan screenshot asli `classic-home-genshin.png` dalam panggung 2.5D (`drawWindowFrame`) dengan *slow drift* halus + headline atas *"All your favorite worlds. One unified library."* Kursor animasi (`drawCursor`) bergerak mulus ke potongan sidebar game (memakai koordinat asli dari `manifest.json`) dan mengklik Genshin → WuWa → HSR → ZZZ sambil melakukan *crossfade* mulus antar 4 screenshot asli + kilasan sorotan fokus di sidebar!

- [ ] **Step 4: Verifikasi stills & contact sheet untuk Scenes 1–3**

Jalankan `CHROME=/usr/bin/google-chrome-stable motlab stills` untuk ketiga scene (minimal 6 timestamp per scene, termasuk transisi & akhir) + `contact_sheet.py`, baca gambarnya via `read_file` untuk memastikan nol overlap, nol `"Dolphin"`/`"Dolpin"`, teks tajam, dan UI asli utuh 100%.

---

### Task 4: Scenes 4–6 (`04-dynamic-island`, `05-instant-downloads`, `06-mode-transition`)

**Files:**
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/scenes/04-dynamic-island.html` (`TOTAL = 14.0`)
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/scenes/05-instant-downloads.html` (`TOTAL = 15.0`)
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/scenes/06-mode-transition.html` (`TOTAL = 6.0`)

**Interfaces:**
- Consumes: Task 1 (`assets/screenshots/{classic-home-genshin,classic-island-menu,classic-download-wizard,gamepad-home}.png`, `assets/crops/{island-pill,island-panel,download-panel}.png`, `assets/crops/manifest.json`, `footage/mode-transition.mp4`), Task 2 (`assets/common.js`).
- Produces: 3 halaman scene compliant `motlab` dengan `window.TOTAL` tepat (`14.0`, `15.0`, `6.0`) dan `window.EVENTS` lengkap.

- [ ] **Step 1: Buat `scenes/04-dynamic-island.html` (`14.0s`)**

*Dynamic Island HUD*: Mulai dari `classic-home-genshin.png` → kamera *punch-in* halus ke area atas layar + kursor mengklik potongan `island-pill.png` → *spring morph* membuka screenshot asli `classic-island-menu.png` sambil area latar sedikit *dim* (`drawSpotlight`) + *callout* singkat (*Live Clock*, *Unified Menu Hub*, *Instant Settings*) + headline *"Dynamic Island HUD. Always one glance away."*

- [ ] **Step 2: Buat `scenes/05-instant-downloads.html` (`15.0s`)**

*Native Multi-Worker Downloads*: Menampilkan screenshot asli `classic-download-wizard.png` / potongan `download-panel.png` dalam *spotlight* panggung 2.5D dengan animasi halus progress bar / kecepatan unduh yang terintegrasi rapi tanpa mengubah struktur UI asli + 3 *feature pills* di sisi panggung (*Multi-Worker Engine*, *Bandwidth Limiter*, *Background Queue*) + headline *"Native multi-worker downloads. Built right in."*

- [ ] **Step 3: Buat `scenes/06-mode-transition.html` (`6.0s`)**

*Seamless Mode Switch*: Mulai pada `classic-home-genshin.png` (`0.0–1.5s`) → *blur-in* halus ke hitam (`1.5–2.0s`) → memutar klip asli `footage/mode-transition.mp4` (`2.0–3.65s`, via `/__motlab/footage.js`, video-only!) → *blur-out* membuka screenshot asli `gamepad-home.png` (`3.65–6.0s`) dengan headline kinetik *"Desk to couch — seamlessly."*

- [ ] **Step 4: Verifikasi stills & contact sheet untuk Scenes 4–6**

Jalankan `CHROME=/usr/bin/google-chrome-stable motlab stills` + `contact_sheet.py` pada ketiga scene dan periksa visual lewat `read_file` (pastikan frame dari `footage/mode-transition.mp4` ter-render tajam pada `t = 2.6s` & `3.0s`, nol blank frame!).

---

### Task 5: Scenes 7–9 (`07-gamepad-console`, `08-under-the-hood`, `09-flathub-finale`)

**Files:**
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/scenes/07-gamepad-console.html` (`TOTAL = 21.0`)
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/scenes/08-under-the-hood.html` (`TOTAL = 19.0`)
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/scenes/09-flathub-finale.html` (`TOTAL = 13.0`)

**Interfaces:**
- Consumes: Task 1 (`assets/screenshots/{gamepad-home,gamepad-detail,gamepad-settings,classic-global-settings,classic-game-settings,classic-home-genshin}.png`, `assets/crops/{proton-card,prefix-card,gamepad-settings-pane}.png`, `assets/brand/{emblem,heart}.png`, `assets/brand/{flathub-logo,flathub-badge-en}.svg`), Task 2 (`assets/common.js`).
- Produces: 3 halaman scene compliant `motlab` dengan `window.TOTAL` tepat (`21.0`, `19.0`, `13.0`) dan `window.EVENTS` lengkap.

- [ ] **Step 1: Buat `scenes/07-gamepad-console.html` (`21.0s`)**

*Console-Grade Gamepad Mode*:
- `0.0–7.5s`: Screenshot asli `gamepad-home.png` dengan *gentle camera pan* + sorotan fokus konsol bergerak halus; headline *"Console-grade Gamepad Mode."*
- `7.5–14.0s`: Transisi *smooth card-morph* mulus ke screenshot asli `gamepad-detail.png` dengan *callout* *"One-press Play & Update"*.
- `14.0–21.0s`: Geser elegan ke screenshot asli `gamepad-settings.png` (Split-Pane Settings) dengan fokus D-pad bergerak di daftar kategori; sub-caption *"Full controller navigation. Zero mouse needed."*

- [ ] **Step 2: Buat `scenes/08-under-the-hood.html` (`19.0s`)**

*Everything Included (2×2 Dark SaaS Bento Grid)*: Headline *"Proton, prefixes, shader cache — handled automatically."* Di bawahnya 4 kartu bento masuk berurutan dengan *stagger* halus:
1. **Auto-Updated Proton** — memajang potongan screenshot asli `crops/proton-card.png` (teks bersih **`Proton`**!).
2. **Isolated Prefixes & Shader Cache** — memajang potongan screenshot asli `crops/prefix-card.png`.
3. **0 MiB VRAM Standby** — visual metrik tajam `0 MiB VRAM` & `0.0% CPU` saat game berjalan via System Tray supervisor.
4. **100% Pure Rust + GPUI** — visual metrik tajam GPU-accelerated native Linux app (*Zero Electron Bloat*).

- [ ] **Step 3: Buat `scenes/09-flathub-finale.html` (`13.0s`)**

*Grand Finale & Flathub CTA*:
- `0.0–3.2s`: Montase *parallax* 2.5D cepat layar Classic + Gamepad + Settings meluncur mundur rapi ke kegelapan.
- `3.2–10.0s`: Panggung gelap tenang & simetris di tengah: emblem Twin Dolphin + wordmark **`Dolphin Launcher`** (dengan hati pink di atas `i`) + tagline *"Linux Gaming. Instant."* → muncul **badge gelap resmi "Available on Flathub"** lengkap dengan **logo SVG resmi Flathub** (`flathub-logo.svg` / `flathub-badge-en.svg`) + kilau diagonal *specular sheen*.
- `10.0–13.0s`: Tahan diam sempurna & presisi di tengah (*style-rules.md*: last shot perfectly still & centered!).

- [ ] **Step 4: Verifikasi stills & contact sheet untuk Scenes 7–9**

Jalankan `CHROME=/usr/bin/google-chrome-stable motlab stills` + `contact_sheet.py` pada ketiga scene dan inspeksi visual via `read_file` (pastikan logo resmi Flathub & badge *"Available on Flathub"* tajam & simetris, teks `Proton` bersih tanpa `Dolphin`, dan 3 detik terakhir mantap terpusat!).

---

### Task 6: Synced SaaS UI Accents (`audio/ui-accents.wav`) & End-to-End Verification + Open Viewer

**Files:**
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/scripts/render_ui_accents.mjs`
- Create: `/home/budicuy/Dokumen/PROJEK/dolphin-showcase-video/audio/ui-accents.wav`

**Interfaces:**
- Consumes: `window.EVENTS` dan `window.TOTAL` dari seluruh 9 scene (`01`..`09`), `project.json`, `audio/soundtrack.wav`.
- Produces: `audio/ui-accents.wav` (`120.000s`, `48 kHz` Stereo, aksen pop/click/swish SaaS ringan tersinkron penuh ke timestamp global seluruh scene — nol suara PS5!), plus contact sheet ringkasan akhir dan viewer `motlab` yang live.

- [ ] **Step 1: Ekstrak seluruh `window.EVENTS` & `window.TOTAL` dari 9 scene memakai `motlab events`**

Verifikasi jumlah seluruh `TOTAL == 120.000s` (Review Focus #4).

- [ ] **Step 2: Buat `scripts/render_ui_accents.mjs` dan render `audio/ui-accents.wav` (`120.0s`)**

Sintesis aksen SaaS modern super bersih & ringan via Chrome `OfflineAudioContext` (soft bubble clicks untuk kursor, airy bright swishes untuk transisi scene & card reveal, gentle chime sparkle untuk Flathub badge — BUKAN dark PS5 sound!) pada setiap timestamp global event.

- [ ] **Step 3: Verifikasi audio mix & buka viewer `motlab`**

- Cek `ffprobe` & `ffmpeg -af volumedetect` untuk `audio/soundtrack.wav` dan `audio/ui-accents.wav` (durasi tepat `120.000s`, `max_volume <= -1.2 dB`, nol clipping).
- Cek `project.json` valid JSON, `fps: 60`, 9 scene, dan nol entri `footage/*.mp4` di `audio`.
- Buka viewer dengan `CHROME=/usr/bin/google-chrome-stable motlab edit /home/budicuy/Dokumen/PROJEK/dolphin-showcase-video` (JANGAN jalankan `motlab render`!).
