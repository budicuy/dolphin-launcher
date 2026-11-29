# Desain Backend Linux, Proton Manager & Game Launcher (Fase 1)

**Tanggal:** 2026-11-15  
**Status:** Ready for Approval (Lolos Builder Check & Revisi User)  
**Target Crate:** `backend/linux` (`dolphin-backend-linux`), ekstensi terfokus pada `shared/domain`, `frontend/ui_shell`, dan `frontend/app`  

---

## 1. Konteks & Tujuan (*Intent and Why*)

UI desktop `dolphin-launcher` (berbasis GPUI) beserta sistem token dan dokumentasi proyek sudah selesai di cabang `main`, namun seluruh operasi aplikasi saat ini masih dijalankan oleh `dolphin-backend-mock`. Untuk menjadikan launcher ini benar-benar fungsional bagi pengguna Linux sehari-hari, backend nyata harus menggantikan perilaku mock pada alur inti: meng-import game Windows yang sudah ada di disk, mengelola runner Proton terkini langsung dari sumber resmi, mengurus Wine/Proton prefix dengan aman, dan meluncurkan `.exe` dengan argumen serta environment variable yang dikonfigurasi user.

Prioritas utama Fase 1 adalah **agar game benar-benar bisa di-import dan berjalan stabil dengan Proton secara mandiri (self-contained)** tanpa memaksa pengguna memasang paket tambahan (seperti `umu-launcher` atau tool Wine) lewat package manager distro Linux mereka.

---

## 2. Goals, Non-Goals, & Anti-Goals

### Goals
1. **Self-Contained Runtime Bootstrap (`umu-run` + `steamrt3` & `steamrt4`):** Saat launcher pertama kali dibuka dan runtime belum terpasang secara lokal, backend otomatis mengunduh `umu-launcher` standalone (`zipapp`) dari `Open-Wine-Components/umu-launcher` ke direktori internal launcher serta menyiapkan **kedua generasi container Steam Linux Runtime (`steamrt3` dan `steamrt4`)** sebelum game dijalankan.
2. **Proton Manager Up-to-Date (4 Sumber Wajib):** Menarik daftar rilis terbaru, mengunduh dengan progres real-time (`BackendEvent::RunnerProgress`), memverifikasi integritas (jika upstream menyediakan checksum), mengekstrak secara aman, dan menghapus runner lokal untuk 4 keluarga runner:
   - `UMU-Proton` (`Open-Wine-Components/umu-proton`)
   - `Proton-GE` (`GloriousEggroll/proton-ge-custom`)
   - `Proton-CachyOS` (`CachyOS/proton-cachyos`, build SLR)
   - `DW-Proton` (`dawn-winery/dwproton` via Forgejo API, dengan fallback ke mirror GitHub `dawn-winery/dwproton-mirror`)
3. **Import Game Manual `.exe` dari Disk:** Ketika pengguna memilih *Import Existing Installation*, tersedia pemilih file berbasis native file manager untuk menunjuk file `.exe` target, otomatis mengisi `install_dir` dari folder induknya bila kosong, menghitung ukuran riil folder install di disk (`installed_size_bytes`), dan menyimpan konfigurasi per-install.
4. **Manajemen Wine/Proton Prefix (Isolated & Shared Opt-in):**
   - Mode default (terisolasi per game): folder prefix bernama `<NAMA_GAME_KAPITAL><10_DIGIT_ACAK>` (contoh `HSR4829103847`).
   - Mode opt-in **Shared Prefix** (`use_shared_prefix`): memakai satu folder bersama (`<default_prefix_dir>/SHARED`) untuk menghemat penyimpanan, disertai informasi risiko/trade-off di Global Settings serta pengaman ganda (UI disabled + hard guard backend) agar uninstall satu game tidak bisa menghapus prefix bersama.
   - Mendukung pemakaian ulang prefix existing (termasuk struktur `pfx/drive_c` dari Steam `compatdata`), pembukaan folder prefix ke file manager, dan kontrol `delete_prefix` pada mode terisolasi.
5. **Proton Execution Engine:** Menjalankan `.exe` via `umu-run` dengan `WINEPREFIX`, `PROTONPATH`, `GAMEID=umu-default`, parsing `env_vars` dan `launch_args`, pembaruan siklus `RunningState` (`Idle` → `Preparing` → `Launching` → `Running` → `Idle`), dan dukungan `exit_after_launch`.
6. **Persistensi Satu File `config.json` (Open-Source Friendly):** Menyimpan seluruh pengaturan global dan konfigurasi tiap game ter-install dalam satu file JSON tunggal di `$XDG_CONFIG_HOME/dolphin-launcher/config.json` dengan *atomic write*, `schema_version`, dan file cadangan `.bak` agar mudah dibagikan user pada laporan GitHub Issue.

### Non-Goals (Ditunda ke Fase Berikutnya)
- **Integrasi wrapper performa & overlay Linux:** `gamemode`, `mangohud`, dan `gamescope` belum dieksekusi maupun dihubungkan di Fase 1 (biarkan nilai konfigurasinya tersimpan tanpa dijalankan).
- **Modding, Tweaks & Authkey:** `xxmi_enabled` (3DMigoto/XXMI injection), `fps_unlock`, dan ekstraksi/salin Authkey (`LauncherBackend::copy_authkey` / tombol `Copy URL`, `Copy Raw Key`, `Direct Clipboard` di tab `Settings -> Manage`) belum diaktifkan di Fase 1 (`copy_authkey` mengembalikan error `BackendError::Validation` informatif).
- **Full Game Downloader / Manifest Updater:** Pengunduhan penuh arsip game, patching, delta verification, antrian multi-download game, serta manajemen repositori manifest kustom belum diimplementasikan di Fase 1.
- **UI Multi-Install & Add Custom Game:** Entry point import Fase 1 tetap 1 instalasi per game katalog melalui 5 game katalog bawaan (`Genshin Impact`, `Honkai: Star Rail`, `Zenless Zone Zero`, `Wuthering Waves`, `Arknights: Endfield`) di `ManifestsDrawer` (tetap memakai badge `Installed` + tombol `Select`, tanpa tombol `Import Another` maupun popup game kustom baru di Fase 1). Struktur `config.json` dan penamaan prefix `<NAMA_GAME_KAPITAL><10_DIGIT_ACAK>` tetap disiapkan agar multi-install bisa dibuka di fase berikutnya tanpa migrasi besar.

### Anti-Goals
- **Tanpa `Proton Official` (Valve/Steam) & `Proton-ThirdParty`:** Keduanya dikecualikan secara eksplisit dari daftar sumber Proton.
- **Tanpa deteksi heuristik `.exe` otomatis:** Launcher tidak menebak-nebak `.exe` game dengan pemindaian atau daftar nama binary; pengguna menunjuk langsung `.exe` lewat file manager.
- **Tanpa dependensi OS eksternal untuk `umu-run`:** Pengguna tidak boleh diminta memasang paket `umu-launcher` atau `proton` via `pacman`/`apt`/`dnf`/`flatpak`.

---

## 3. Batasan Sistem & Lingkungan (*Constraints*)

1. **Kompatibilitas Eksekutor Async GPUI (`BackendFuture`):**
   - Trait `LauncherBackend` di `backend/api/src/lib.rs` tidak bergantung pada `tokio` atau `gpui`, dan mengembalikan `BackendFuture<'_, T> = Pin<Box<dyn Future<Output = T> + Send + '_>>`.
   - Frontend GPUI men-spawn future tersebut pada eksekutor internal GPUI (bukan Tokio). Jika kode backend meng-await future `tokio`/`reqwest` secara langsung di eksekutor GPUI, aplikasi akan panic (*no reactor running*).
   - Oleh karena itu, `LinuxBackend` wajib menjalankan `tokio::runtime::Runtime` multi-thread miliknya sendiri di dalam instance backend, mengeksekusi pekerjaan I/O dan HTTP pada handle runtime Tokio internal (`self.rt.spawn(...)`), lalu menjembatani hasilnya kembali ke `BackendFuture` melalui channel yang independen terhadap eksekutor (seperti `async_channel::bounded(1)`).
2. **Kebutuhan Sistem Host untuk `umu-launcher` Zipapp:**
   - Format `umu-launcher-*-zipapp.tar` mengemas seluruh kode Python `umu-run` ke arsip `.pyz` yang independen terhadap paket Python distro, tetapi tetap dieksekusi oleh interpreter `python3` sistem host (tersedia bawaan di hampir semua distro Linux desktop modern).
   - Backend memeriksa keberadaan `python3` di `PATH` saat bootstrap; bila tidak ditemukan, backend memancarkan event error informatif tanpa menyebabkan panic.
3. **Batas Rate Limit API GitHub (60 request/jam unauthenticated):**
   - Permintaan API `releases` ke `api.github.com` (untuk `umu-launcher`, `umu-proton`, `proton-ge-custom`, `proton-cachyos`) tanpa token dibatasi 60 request/jam per IP.
   - Backend wajib mengirim `User-Agent`, menyimpan HTTP `ETag` per sumber di cache `$XDG_CACHE_HOME/dolphin-launcher/proton_releases.json` untuk request kondisional (`If-None-Match` → `304 Not Modified`), serta menerapkan TTL cache (mis. 30 menit) kecuali user memicu penyegaran paksa atau cache belum ada.
4. **Target Arsitektur CPU & Linux Desktop:**
   - Target utama adalah Linux `x86_64` desktop (Wayland/X11), tempat biner GPUI dan `umu-run` berjalan.
5. **Stabilitas Kontrak UI:**
   - Perubahan pada `shared/domain` dan `frontend/ui_shell` dibatasi hanya pada kebutuhan Fase 1 (field `executable_path`, `use_shared_prefix`, `runners_dir`, sinkronisasi `GlobalSettings`/`RunnersSynced`/`ExitRequested`, pemilih file `.exe`, banner peringatan shared prefix, kunci toggle hapus prefix, penyelarasan tombol `Play` pada game import, dan perbaikan path tombol `Open Folder` di panel Runners). Seluruh komponen design tokens dan tampilan visual eksisting dipertahankan.

---

## 4. Pendekatan Arsitektur (*Approaches*)

| Pendekatan | Mekanisme | Kelebihan | Trade-Off & Alasan Dipilih/Ditolak |
|---|---|---|---|
| **A. Runner CLI Wine/Proton Langsung** | Memanggil biner `proton run` / `wine` langsung dengan set env Wine manual. | Tanpa layer wrapper tambahan. | **Ditolak.** Rentan pecah antar distro Linux karena perbedaan versi glibc/library sistem, tidak punya manajemen Steam Runtime container terpadu, dan perilaku prefix berbeda antara Proton-GE, CachyOS, dan UMU-Proton. |
| **B. Mengandalkan Paket `umu-launcher` Sistem** | Memerlukan user meng-install `umu-launcher` via `pacman`/`apt`/`dnf` sebelum memakai launcher. | Ukuran data aplikasi lebih kecil. | **Ditolak.** Melanggar syarat utama pengguna agar launcher zero-dependency dan otomatis menyiapkan runtime saat pertama dibuka. |
| **C. `dolphin-backend-linux` dengan Self-Contained `umu-run` Zipapp + 4 API Proton + Satu File `config.json`** *(Terpilih)* | Launcher mengunduh otomatis `umu-launcher` zipapp + `steamrt3` & `steamrt4` ke data XDG, mengelola 4 keluarga Proton via API/ETag, menyimpan konfigurasi di satu `config.json`, dan menjalankan game via `umu-run`. | Konsisten lintas distro (container `steamrt3` & `steamrt4`), nol install paket distro untuk `umu-launcher`, satu `config.json` mudah ditempel ke GitHub Issue, dan mendukung dual prefix mode secara aman. | Butuh bootstrap awal untuk `umu-run` + `steamrt3` & `steamrt4` saat pertama kali aplikasi disiapkan, serta memerlukan interpreter `python3` di host. |

---

## 5. Rancangan Detail Komponen

### 5.1 Struktur Crate & Pemilihan Backend (`backend/linux` & `frontend/app`)

1. **Crate baru `backend/linux`:**
   - Didaftarkan sebagai workspace member baru di `Cargo.toml` dengan nama paket `dolphin-backend-linux` (`lib` `dolphin_backend_linux`).
   - Mengimplementasikan trait `LauncherBackend` (`backend/api/src/lib.rs`) pada struct publik `LinuxBackend`.
   - Dependensi yang tidak diperlukan `shared/domain` atau `dolphin-backend-api` (seperti `serde`, `serde_json`, `tokio`, `reqwest`, `tar`, `flate2`, `xz2`, `sha2`, `hex`, `walkdir`, `rand`, `shell-words`) hanya diletakkan di `backend/linux` (atau `serde` minimal pada `shared/domain` hanya jika diperlukan — alternatifnya *Keputusan Arsitek:* buat tipe DTO `serde` internal di `backend/linux::store::schema` yang memetakan 1:1 ke struct domain `dolphin-domain` sehingga `shared/domain` tetap nol dependensi eksternal sebagaimana rancangan awal workspace).
   - Mendukung injeksi path & base URL API melalui `LinuxBackendConfig` (dengan constructor default `LinuxBackend::new()` memakai XDG standar + URL produksi GitHub/Forgejo, serta `LinuxBackend::with_config(...)` untuk pengujian terisolasi memakai `TempDir` dan mock HTTP server).

2. **Switch Backend di `frontend/app` & `dev.sh`:**
   - Pada `frontend/app/Cargo.toml`:
     - Jadikan `dolphin-backend-linux` dependensi utama backend produksi.
     - Ubah fitur `dev-mock` menjadi opt-in (`default = []`, `dev-mock = ["dep:dolphin-backend-mock"]`, dengan `dolphin-backend-mock = { workspace = true, optional = true }`).
     - Dengan begitu, `cargo run -p dolphin-launcher` maupun `cargo build --release -p dolphin-launcher` menghasilkan aplikasi **backend Linux nyata**.
   - Pada `frontend/app/src/main.rs`:
     - Bila dijalankan tanpa `--mock-preset`, konstruksi `LinuxBackend::new()`.
     - Bila dijalankan dengan fitur `dev-mock` dan argumen `--mock-preset` hadir, konstruksi `MockBackend`; bila `--mock-preset` dipakai pada binary tanpa `dev-mock`, tampilkan pesan error CLI yang jelas bahwa fitur `dev-mock` tidak diaktifkan.
   - Perbarui `dev.sh` agar saat dipanggil tanpa argumen (mode dev UI cepat) tetap menjalankan `cargo run -p dolphin-launcher --features dev-mock -- "${APP_ARGS[@]}"`, atau bila user melewatkan `--real`, menjalankan tanpa `--features dev-mock`.

---

### 5.2 Direktori XDG & Penyimpanan Satu File `config.json`

#### Tata Letak Direktori XDG
Menghormati override environment agar mudah diuji dan diisolasi:
- **Config (`config_dir`):** `DOLPHIN_CONFIG_DIR` (atau `DOLPHIN_PROFILE_DIR` yang sudah ada untuk profil) → `$XDG_CONFIG_HOME/dolphin-launcher` → `$HOME/.config/dolphin-launcher`
  - `config.json` — **satu-satunya file konfigurasi & library user** (aman dikirim ke GitHub Issue).
  - `config.json.bak` — salinan versi tersimpan sebelumnya.
- **Data (`data_dir`):** `DOLPHIN_DATA_DIR` → `$XDG_DATA_HOME/dolphin-launcher` → `$HOME/.local/share/dolphin-launcher`
  - `runtime/umu/umu-run` — skrip/zipapp `umu-run` hasil ekstrak dari `Open-Wine-Components/umu-launcher`.
  - `runners/<GroupName>/<VersionDir>/` — instalasi Proton yang diekstrak (`UMU-Proton`, `Proton-GE`, `Proton-CachyOS`, `DW-Proton`).
  - `prefixes/` — nilai default untuk `GlobalSettings::default_prefix_dir`.
  - `games/` — nilai default untuk `GlobalSettings::default_install_dir`.
- **Cache (`cache_dir`):** `DOLPHIN_CACHE_DIR` → `$XDG_CACHE_HOME/dolphin-launcher` → `$HOME/.cache/dolphin-launcher`
  - `proton_releases.json` — cache metadata rilis 4 sumber Proton + `ETag` + timestamp fetch terakhir.
  - `tmp/` — direktori sementara download arsip sebelum ekstraksi atomik (dibersihkan setelah selesai atau saat startup dari sisa crash sebelumnya).
- **Steam Runtime (`UMU` internal):**
  - `umu-run` memakai `$XDG_DATA_HOME/umu/` (`~/.local/share/umu/steamrt3` dan `~/.local/share/umu/steamrt4`) secara default sesuai mekanisme bawaannya (saat testing dapat diarahkan via `XDG_DATA_HOME` pada child env).

#### Skema `config.json`
```json
{
  "schema_version": 1,
  "global": {
    "default_install_dir": "/home/<user>/.local/share/dolphin-launcher/games",
    "default_prefix_dir": "/home/<user>/.local/share/dolphin-launcher/prefixes",
    "default_runner": "GE-Proton10-20",
    "use_shared_prefix": false,
    "exit_after_launch": false,
    "language": "en",
    "max_concurrent_downloads": 2,
    "max_download_speed_kbps": 0
  },
  "selected_install_id": "hsr-1731650100",
  "installs": [
    {
      "id": "hsr-1731650100",
      "game_id": "hsr",
      "display_name": "Honkai: Star Rail",
      "icon_path": "game_icons/hsr.png",
      "background_path": "dev_bg/preview_02.webp",
      "installed_version": "Imported",
      "sort_order": 0,
      "install_path": "/mnt/games/HonkaiStarRail",
      "executable_path": "/mnt/games/HonkaiStarRail/StarRail.exe",
      "installed_size_bytes": 62277025792,
      "ignore_updates": false,
      "settings": {
        "launch_args": "",
        "env_vars": "PROTON_ENABLE_WAYLAND=1",
        "fps_unlock": false,
        "gamemode": false,
        "mangohud": false,
        "gamescope": false,
        "xxmi_enabled": false,
        "runner_version": "GE-Proton10-20",
        "prefix_path": "/home/<user>/.local/share/dolphin-launcher/prefixes/HSR4829103847",
        "resolution": ""
      }
    }
  ]
}
```
- **Nilai Turunan Runtime (`runners_dir`):** `GlobalSettings::runners_dir` diisi otomatis saat `bootstrap()` dengan path `<data_dir>/runners` dan tidak perlu disimpan sebagai field statis di `config.json`.
- **Kebijakan Tulis Atomik:** Tulis serialisasi JSON ke `config.json.tmp` → `file.sync_all()` → jika `config.json` ada, salin ke `config.json.bak` → `rename(config.json.tmp, config.json)`.
- **Migrasi & Recovery:** Jika `config.json` hilang, buat konfigurasi default baru. Jika parsing JSON korup, coba fallback membaca `config.json.bak` dan beri toast peringatan informatif kepada pengguna (tanpa menimpa file korup secara diam-diam sebelum tervalidasi, atau memindahkannya ke `config.json.corrupt` agar bisa diinspeksi untuk bug report).
- **Privasi Issue GitHub:** Tidak ada credential rahasia, token otorisasi, atau key pribadi yang disimpan di `config.json`.

---

### 5.3 Self-Contained Runtime Bootstrap (`umu-run` + `steamrt3` & `steamrt4`)

Saat `bootstrap()` mengembalikan `BootstrapSnapshot` awal (langsung tampil cepat agar UI tidak freeze), backend sekaligus meluncurkan task latar belakang **`RuntimeBootstrapper`** sekali per sesi startup:

1. **Pengecekan `python3`:** Cek `which`/eksekusi `python3 --version`. Jika gagal, tandai runtime belum siap dengan pesan jelas dan pancarkan `BackendEvent::Toast { is_error: true, ... }`.
2. **Download & Ekstrak `umu-run` Zipapp:**
   - Cek apakah `<data_dir>/runtime/umu/umu-run` ada dan bisa dieksekusi.
   - Jika belum ada:
     - Pancarkan `BackendEvent::Toast` informatif (`"Downloading required umu-launcher runtime..."`).
     - Ambil rilis terbaru `https://api.github.com/repos/Open-Wine-Components/umu-launcher/releases/latest`.
     - Cari asset yang namanya berakhiran `-zipapp.tar` (atau fallback `.tar.gz`/`.tar.xz` yang mengandung `zipapp`).
     - Unduh ke `<cache_dir>/tmp/`, ekstrak arsip tar ke `<cache_dir>/tmp/umu_extract/`, cari file executable `umu-run`, pindahkan ke `<data_dir>/runtime/umu/umu-run`, dan set permission `0o755`.
3. **Pre-Warm Dua Container Steam Linux Runtime (`steamrt3` & `steamrt4`):**
   - Menyiapkan kedua container runtime agar kompatibel di semua generasi Proton (Proton 9/10 memakai `steamrt3` *Sniper* AppID `1628350`; build Proton 10+/11+ terbaru seperti `Proton-CachyOS`, `DW-Proton`, dan `UMU-Proton` terbaru memakai `steamrt4` AppID `4183110`), dijalankan **berurutan** di latar belakang agar tidak menjenuhkan bandwidth saat startup:
     - **Tahap 1 (`steamrt3`):** Cek `<xdg_data_home>/umu/steamrt3` (validasi eksistensi direktori platform/sentinel non-kosong). Bila belum terpasang, jalankan `UMU_NO_PROTON=1 PROTONPATH=umu-sniper <data_dir>/runtime/umu/umu-run /bin/true` dengan env bersih sambil meneruskan info progres lewat `BackendEvent::Toast` (`"Preparing Steam Linux Runtime (steamrt3)..."`).
     - **Tahap 2 (`steamrt4`):** Cek `<xdg_data_home>/umu/steamrt4`. Bila belum terpasang, jalankan `UMU_NO_PROTON=1 PROTONPATH=umu-steamrt4 <data_dir>/runtime/umu/umu-run /bin/true` sambil meneruskan info progres lewat `BackendEvent::Toast` (`"Preparing Steam Linux Runtime (steamrt4)..."`), lalu `"Runtime UMU (steamrt3 & steamrt4) siap digunakan"`.
   - Bila perangkat sedang **offline** saat startup dan `umu-run` / salah satu runtime belum ada, atur status runtime ke `NotReadyOffline`, tampilkan `ConnectivityStatus::Offline`, dan coba ulang otomatis ketika pengguna menekan Launch atau menyegarkan koneksi.
   - Pada saat launch game nyata, `umu-run` otomatis memilih `steamrt3` atau `steamrt4` sesuai `toolmanifest.vdf` Proton yang dipilih di `PROTONPATH`.
4. **Gate Sebelum Launch:**
   - Jika pengguna mengklik **Play** sementara `RuntimeBootstrapper` masih mengunduh, `trigger_game_action(..., GameAction::Launch)` menunggu penyelesaian bootstrap yang sedang berjalan (sambil UI menampilkan state `RunningState::Preparing`) atau mengembalikan error informatif jika bootstrap gagal.

---

### 5.4 Proton Manager (4 Sumber Resmi, Cache ETag, & Ekstraksi)

#### Daftar Sumber & Aturan Pemilihan Asset

| Group Name (`RunnerGroup.name`) | Sumber API | Filter Asset Arsip | Checksum Verifikasi (Opsional Bila Ada) |
|---|---|---|---|
| `UMU-Proton` | `GET https://api.github.com/repos/Open-Wine-Components/umu-proton/releases?per_page=15` | Asset `x86_64` atau arsip utama `.tar.gz` / `.tar.xz` (abaikan `.sha512sum`, `.sha256sum`, `.txt`, `.json`) | Cocokkan asset `.sha512sum` / `.sha256sum` atau field `digest` GitHub jika tersedia |
| `Proton-GE` | `GET https://api.github.com/repos/GloriousEggroll/proton-ge-custom/releases?per_page=15` | Asset berakhiran `.tar.gz` atau `.tar.xz` (`GE-Proton*.tar.gz`) | Asset `.sha512sum` dengan prefix tag sama jika ada |
| `Proton-CachyOS` | `GET https://api.github.com/repos/CachyOS/proton-cachyos/releases?per_page=15` | Prioritas utama `*-slr-x86_64.tar.xz` *(Keputusan Arsitek: utamakan `slr-x86_64.tar.xz` generik atas `_v3` agar aman di seluruh CPU x86_64 tanpa `SIGILL`, sambil tetap menyaring keluar `arm64` dan bukan-`slr`)* | Asset `.sha512sum` terkait jika ada |
| `DW-Proton` | Primer: `GET https://dawn.wine/api/v1/repos/dawn-winery/dwproton/releases?limit=15`<br>Fallback mirror (bila `dawn.wine` error/timeout): `GET https://api.github.com/repos/dawn-winery/dwproton-mirror/releases?per_page=15` | Asset `dwproton-*-x86_64.tar.xz` atau `.tar.xz` utama | Asset checksum terkait jika ada |

#### Pemetaan Versi, Cache & Sinkronisasi ke UI
- **Identifikasi versi unik:** Gunakan tag/nama rilis upstream sebagai `RunnerVersion.version` (contoh: `UMU-Proton-9.0-4e`, `GE-Proton10-20`, `proton-cachyos-10.0-...`, `dwproton-10.0-...`). Karena masing-masing upstream memakai awalan khas, `version` unik lintas grup sehingga kontrak eksisting `install_runner(&self, version: &str)` dan `remove_runner(&self, version: &str)` bekerja tanpa perubahan tanda tangan trait.
- **Scan lokal selalu menang:** Backend selalu memindai `<data_dir>/runners/<GroupName>/<version>/` untuk menandai `installed = true` (syarat tervalidasi: direktori berisi binary/skrip `proton`). Runner lokal yang foldernya tidak lagi ada di API terbaru tetap dimasukkan ke daftar grup sebagai ter-install agar pengguna masih bisa memilih atau menghapusnya.
- **Startup non-blocking:** Saat `bootstrap()`, baca terlebih dahulu `<cache_dir>/proton_releases.json` + scan direktori `runners/` lokal agar UI langsung terisi dalam hitungan milidetik; lalu spawn task background untuk memvalidasi API bila cache berumur > 30 menit dengan header `If-None-Match: <etag>`. Bila ada rilis baru (`200 OK`), simpan ulang `proton_releases.json` dan pancarkan `BackendEvent::RunnersSynced(Vec<RunnerGroup>)`.
- **Fallback `default_runner`:** Bila `global.default_runner` belum dipilih/kosong atau tidak lagi terpasang, fallback urut: (1) runner ter-install terbaru yang ada di disk, (2) rilis terbaru dari katalog `UMU-Proton` / `Proton-GE` bila belum ada runner terpasang.

#### Alur Unduh & Ekstraksi Aman (`install_runner`)
1. Cegah unduhan ganda paralel untuk `version` yang sama.
2. Pancarkan `BackendEvent::RunnerProgress { version, progress: 0.0, installed: false }`.
3. Download streaming dengan `reqwest` ke `<cache_dir>/tmp/<version>.part`, memancarkan pembaruan `RunnerProgress` ter-throttle (setiap naik >= 1% atau interval >= 150ms, skala `0.0..0.90` untuk fase unduh; bila ter-throttle `max_download_speed_kbps > 0` dari `GlobalSettings`, hormati batas bandwidth tersebut).
4. Jika release menyediakan SHA256/SHA512 digest, verifikasi hash file terunduh (`0.90..0.93`). Jika tidak cocok, hapus file `.part`, kembalikan `RunnerProgress { progress: 0.0, installed: false }`, dan emit `Toast` error.
5. Ekstrak `.tar.gz` (`flate2` + `tar`) atau `.tar.xz` (`xz2` + `tar`) ke `<cache_dir>/tmp/extract_<version>/` (`0.93..0.99`):
   - Tolak setiap entry dengan path traversal (`..`, path absolut `/` yang keluar target, atau symlink keluar root target).
   - **Normalisasi root folder:** Semua arsip Proton membungkus isi di dalam satu direktori tunggal bernama rilisnya. Jika hasil ekstrak hanya memiliki satu subdirektori tunggal yang di dalamnya terdapat file `proton`, pindahkan direktori tunggal tersebut langsung menjadi `<data_dir>/runners/<GroupName>/<version>/`; jika file `proton` langsung di root ekstrak, pindahkan root tersebut.
6. Hapus file `.part`, tandai terpasang, dan pancarkan `BackendEvent::RunnerProgress { version, progress: 1.0, installed: true }`.

#### Penghapusan (`remove_runner`)
- Validasi tidak ada game yang sedang `Running` memakai runner tersebut; jika aman, hapus `<data_dir>/runners/<GroupName>/<version>/` dari disk, lalu pancarkan `BackendEvent::RunnerProgress { version, progress: 0.0, installed: false }`.

---

### 5.5 Import Game Manual `.exe`, Ukuran Disk Riil & Perubahan Kontrak

#### Ekstensi `shared/domain`
1. `CreateInstallRequest` (`shared/domain/src/library.rs`):
   - Tambah `pub executable_path: String` (wajib terisi file `.exe` valid ketika `existing_install == true`).
2. `InstallSettings` & `InstallSettingPatch` (`shared/domain/src/settings.rs`):
   - Tambah `pub executable_path: String` pada `InstallSettings` dan `pub executable_path: Option<String>` pada `InstallSettingPatch`.
3. `GlobalSettings` & `GlobalSettingsPatch` (`shared/domain/src/settings.rs`):
   - Tambah `pub use_shared_prefix: bool` (default `false`) pada `GlobalSettings` dan `pub use_shared_prefix: Option<bool>` pada `GlobalSettingsPatch`.
   - Tambah `pub runners_dir: String` (diisi `<data_dir>/runners` oleh `LinuxBackend`, fallback string kosong di `Default::default()`) pada `GlobalSettings` agar UI tahu direktori runner riil tanpa menebaknya dari `default_install_dir`. *(Catatan: `runners_dir` di Fase 1 bersifat dikelola backend/read-only pada `GlobalSettings` dan tidak menuntut input editor terpisah di UI).*
4. `BackendEvent` (`shared/domain/src/events.rs`):
   - `RunnersSynced(Vec<RunnerGroup>)` — menyegarkan daftar rilis Proton di `RunnersEntity`.
   - `GlobalSettingsUpdated(GlobalSettings)` — menyinkronkan perubahan `GlobalSettings` ke `SessionEntity` (penting agar modal lain langsung melihat perubahan `default_prefix_dir` & `use_shared_prefix`).
   - `ExitRequested` — sinyal ke loop UI GPUI untuk menutup aplikasi secara bersih (`cx.quit()`) ketika `exit_after_launch == true`.
5. `BackendError` (`shared/domain/src/events.rs`):
   - Tambah varian `Io(String)`, `Network(String)`, `Runtime(String)` agar error disk/jaringan/runtime tidak disamarkan sebagai `MockFailure`.
6. **Pure Helpers di `shared/domain`:**
   - `builtin_catalog_games()` (atau konstanta katalog bawaan 5 game dengan asset icon/background embedded agar tidak duplikat antara `mock` dan `linux`).
   - `format_prefix_folder_name(game_id_or_name: &str, random_10_digits: u64) -> String` (sanitasi ASCII alfanumerik menjadi huruf KAPITAL, fallback `"GAME"`, diikuti tepat 10 digit angka, contoh `"HSR4829103847"`).

#### Ekstensi Terfokus di `frontend/ui_shell`
1. **`DownloadGameModal` (`popups/download_game.rs`):**
   - Terima parameter `use_shared_prefix: bool` pada `set_game(...)` (disuplai dari `SessionEntity::global_settings` di `RootShell`).
   - Pratinjau path prefix otomatis memakai:
     - `<default_prefix_dir>/SHARED` jika `use_shared_prefix == true`,
     - `<default_prefix_dir>/<UPPERCASE_GAME><10_RANDOM_DIGITS>` jika `use_shared_prefix == false`.
   - Tambah `executable_path_input: Entity<PathInput>` memakai `PathInput::new(false, cx)` (mode pilih file via `cx.prompt_for_paths`, membuka native file manager) beserta validasi ekstensi `.exe` saat submit:
     - Saat pengguna memilih file `.exe`, jika `install_dir_input` masih kosong atau masih berisi path default yang belum diedit manual oleh user, otomatis isi `install_dir_input` dengan folder induk `.exe` tersebut.
2. **`IslandSettingsPanel` (`views/island_panels/settings_panel.rs`) & `settings_helpers.rs`:**
   - Tambah toggle **Use Shared Wine / Proton Prefix** pada kartu *Paths & Storage* + banner peringatan/info trade-off tepat di bawahnya saat aktif.
   - Tambah `use_shared_prefix` ke `SettingsSyncDiff` agar sinkron dua arah saat `BackendEvent::GlobalSettingsUpdated` datang.
3. **`GameSettingsModal` (`popups/game_settings.rs`) & `HomeOverlaysView` (`views/home_overlays.rs`):**
   - Di `GameSettingsModal` tab **Launch**: tambah `executable_path_input: Entity<PathInput>` (`PathInput::new(false, cx)`) agar lokasi `.exe` bisa diganti sewaktu-waktu.
   - Di `GameSettingsModal` tab **Uninstall**: jika `session.global_settings.use_shared_prefix == true` (atau prefix game menumpang folder bersama), paksa `delete_prefix_toggle` menjadi `checked = false` dan `disabled = true`, disertai label penjelasan bahwa opsi hapus prefix dinonaktifkan untuk melindungi data game lain.
   - *(Keputusan Arsitek — Penyelarasan Tombol Play pada Game Import):* Pada game hasil import, `LinuxBackend` menyetel `InstallCard.installed_version = "Imported"`, `InstallCard.latest_version = "Imported"`, dan `InstallDetails.latest_version = Some("Imported".into())`. Dengan demikian `determine_button_type` dan `HomeOverlaysView` (`home_overlays.rs`) otomatis menandai status up-to-date dan merender tombol utama **`Play`** (`GameAction::Launch`), bukan `Update` ke versi katalog dummy. Di `home_overlays.rs`, badge versi menampilkan `"Imported"` apa adanya (tanpa prefiks `"vImported"`).
   - *(Keputusan Arsitek — `Open Folder` Panel Runners):* Di `IslandRunnersPanel` (`views/island_panels/runners_panel.rs`) & `state/runners.rs` (+ penyesuaian unit test terkait di `frontend/ui_shell/tests/pages_state.rs`), bila `global_settings.runners_dir` terisi (non-empty), tombol **Open Folder** membuka `<runners_dir>/<GroupName>` (`~/.local/share/dolphin-launcher/runners/<GroupName>`); hanya bila `runners_dir` kosong (mode mock/test lama), barulah memakai fallback turunan `default_install_dir`.
   - `ManifestsDrawer` (`views/manifests_drawer.rs`) tidak diubah di Fase 1 (tetap menampilkan `Installed` + `Select` ketika game sudah ada di `config.json`).
   - `LauncherBackend::copy_authkey` pada `LinuxBackend` mengembalikan `Err(BackendError::Validation("Fitur ekstrak & salin Authkey belum didukung di Fase 1.".into()))`.
4. **Dispatcher (`state/dispatcher.rs`):**
   - Tangani 3 event baru (`RunnersSynced`, `GlobalSettingsUpdated`, `ExitRequested`). Untuk `ExitRequested`, panggil `cx.quit()` dari konteks `App` GPUI agar keluar bersih.

#### Aturan Import & Kalkulasi Ukuran Disk (`add_install`)
- **Validasi Import Fase 1:**
  - Jika `req.existing_install == false`: kembalikan `BackendError::Validation` yang mengarahkan user untuk memakai *Import Existing Installation* di Fase 1 (karena auto-downloader arsip game belum dikerjakan di Fase 1).
  - Validasi `req.executable_path` tidak kosong, file benar-benar ada (`is_file()`), dan berakhiran `.exe` (case-insensitive).
  - Validasi `req.install_dir` tidak kosong dan merupakan direktori valid (jika kosong saat pemanggilan API langsung, turunkan dari `executable_path.parent()`).
  - Pastikan folder `prefix_dir` dibuat bila belum ada (`create_dir_all`), atau jika kosong di request, generate menggunakan `format_prefix_folder_name` + anti-kolisi disk.
- **Ukuran Disk (`installed_size_bytes`):**
  - Saat import & secara asinkron saat startup (`bootstrap()`), telusuri `install_path` secara rekursif (mengikuti file reguler di folder game; abaikan symlink berulang agar tidak infinite loop) di thread worker (`tokio::task::spawn_blocking`) supaya UI tidak hang, lalu simpan dan pancarkan nilai riilnya lewat `LibrarySynced` / `InstallSelected`.

---

### 5.6 Siklus Wine/Proton Prefix & Keamanan Hapus

1. **Penentuan Nama & Path Default:**
   - Isolated (`use_shared_prefix == false`): `<default_prefix_dir>/<UPPERCASE_GAME_ALNUM><10_RANDOM_DIGITS>`, misalnya `~/.local/share/dolphin-launcher/prefixes/HSR4829103847`. Backend memeriksa `exists()` sebelum mengunci nama dan melakukan regenerasi angka acak bila terjadi tabrakan.
   - Shared (`use_shared_prefix == true`): `<default_prefix_dir>/SHARED`.
   - Perubahan toggle global `use_shared_prefix` **hanya berlaku untuk import/install baru**; install yang sudah terdaftar tetap mempertahankan `prefix_path` masing-masing agar save data dan registry lama tidak hilang mendadak.
2. **Inisialisasi & Pemakaian Ulang:**
   - Jika folder `prefix_path` masih kosong/baru: pastikan folder ada, lalu biarkan `umu-run` membangun struktur Wine/Proton bersih (`drive_c`, `system.reg`, `user.reg`, `dosdevices`) pada launch pertama.
   - Jika folder sudah berisi `drive_c/` dan `system.reg`: pakai langsung tanpa menimpa data/save game.
   - **Deteksi `compatdata` Steam:** Bila `<prefix_path>/drive_c` tidak ada tetapi `<prefix_path>/pfx/drive_c` ada, arahkan `WINEPREFIX` ke `<prefix_path>/pfx` saat eksekusi `umu-run` sehingga prefix pindahan dari Steam langsung terbaca tanpa rekonstruksi ulang.
3. **Hard Guard Penghapusan (`remove_install`):**
   - Menghormati `UninstallOptions`: hanya proses penghapusan bila `acknowledged == true`.
   - **`delete_prefix` ditolak/diabaikan secara aman oleh backend** apabila salah satu kondisi terpenuhi:
     1. `global.use_shared_prefix == true`, **ATAU**
     2. terdapat install lain dalam `config.json` yang memiliki `prefix_path` identik (setelah kanonisasi/normalisasi path), **ATAU**
     3. path mengarah ke direktori berisiko (`/` atau `$HOME` atau folder induk `default_prefix_dir`).
   - Jika kondisi aman dan `delete_prefix == true`, hapus folder prefix dari disk (`remove_dir_all`).
   - `delete_game_files`: bila `true`, hapus `install_path` (dengan pengaman tidak menghapus `/` atau `$HOME` dan hanya bila tidak dipakai install lain).

---

### 5.7 Execution Engine (`umu-run`) & Siklus Proses

Saat `trigger_game_action(install_id, GameAction::Launch)` dipanggil:

1. **Pre-flight Validation:**
   - Tolak jika game lain sedang aktif (`RunningState != Idle`).
   - Pastikan runtime `umu-run` siap (tunggu jika bootstrap startup sedang berjalan, atau jalankan bootstrap bila sebelumnya tertunda dan jaringan kini tersedia).
   - Validasi `settings.executable_path` menunjuk file `.exe` yang ada di disk.
   - Tentukan runner aktif (`install.settings.runner_version`, atau fallback ke `global.default_runner`), pastikan folder runner di `<data_dir>/runners/<GroupName>/<version>/` benar-benar terpasang dan memiliki binary `proton` (jika belum terpasang, gagal dengan pesan jelas menyuruh user memasang runner tersebut dari panel Runners).
2. **Transisi State ke `Preparing` & `Launching`:**
   - Pancarkan `BackendEvent::SessionChanged { connectivity, running: RunningState::Preparing }`.
   - Siapkan environment `Command` (`tokio::process::Command` / `std::process::Command` di thread pengawas):
     - `WINEPREFIX`: path prefix ter-resolve (menghormati kasus `pfx/drive_c`).
     - `PROTONPATH`: path absolut folder runner Proton yang terpilih.
     - `GAMEID`: `"umu-default"`.
     - Parse `settings.env_vars`: pisah per baris atau token `KEY=VALUE` (mendukung kutipan via `shell-words::split`, abaikan string kosong; jika ada token tanpa `=` yang bukan komentar, laporkan `BackendError::Validation`). Terapkan di atas env bawaan tanpa membuang variabel sesi desktop krusial (`DISPLAY`, `WAYLAND_DISPLAY`, `XDG_RUNTIME_DIR`, `DBUS_SESSION_BUS_ADDRESS`). *(Catatan: `gamemode`, `mangohud`, `gamescope`, `fps_unlock`, `xxmi_enabled` sengaja diabaikan di Fase 1).*
     - Parse `settings.launch_args`: pecah menjadi daftar argumen aman via `shell-words::split` (bila sintaks kutipan tidak tertutup/invalid, kembalikan `BackendError::Validation`).
   - Pancarkan `BackendEvent::SessionChanged { connectivity, running: RunningState::Launching }`.
   - Spawn `<umu-run> <executable_path> <launch_args...>` dengan `.current_dir(<parent folder .exe>)` dan menangkap tail stderr/stdout terakhir ke buffer terbatas (mis. maks 64 KB / 200 baris terakhir agar tidak boros memori bila game berjalan berjam-jam) untuk log diagnostic jika gagal launch.
3. **Pemantauan `Running` & `exit_after_launch`:**
   - Segera setelah proses berhasil di-spawn, pancarkan `BackendEvent::SessionChanged { connectivity, running: RunningState::Running }`.
   - **Jika `global.exit_after_launch == true`:**
     - Detach child process (spawn dalam process group / sesi terpisah agar tidak ikut mati saat launcher ditutup) dan pancarkan `BackendEvent::ExitRequested` sehingga UI memanggil `cx.quit()`.
   - **Jika `global.exit_after_launch == false`:**
     - Awasi `child.wait().await` di task background hingga proses selesai:
       - Kembalikan state ke `BackendEvent::SessionChanged { connectivity, running: RunningState::Idle }`.
       - Bila exit status non-zero dan berakhir sangat cepat atau stderr berisi pesan kegagalan launch, pancarkan `BackendEvent::Toast { is_error: true, detail_log: Some(stderr_tail), ... }` agar user bisa membukanya di panel riwayat notifikasi Dynamic Island.

---

## 6. Keputusan Arsitek & Batasan Pekerjaan Builder

Hal-hal berikut ditetapkan sebagai keputusan arsitek dalam dokumen ini untuk menjaga kejelasan implementasi, namun detail teknis internal di dalam `backend/linux/src/` tetap menjadi wewenang builder:

- **Pre-warm Ganda `steamrt3` & `steamrt4`:** `RuntimeBootstrapper` menyiapkan keduanya secara berurutan di `$XDG_DATA_HOME/umu/` (`steamrt3` AppID `1628350` dan `steamrt4` AppID `4183110`) sehingga semua generasi Proton (Proton 9/10 maupun Proton 10+/11 terbaru) dapat langsung berjalan tanpa delay download saat ganti runner.
- **Penyelarasan Versi `"Imported"` -> Tombol `Play`:** Menyamakan `InstallCard.latest_version` & `InstallDetails.latest_version` ke `"Imported"` pada game hasil import (dan menampilkan badge `"Imported"` tanpa awalan `"v"` di `HomeOverlaysView`) sehingga game langsung bisa di-launch lewat tombol **`Play`** tanpa terjebak status `Update`.
- **Sumber Path Folder Runner via `GlobalSettings::runners_dir`:** Menyimpan runner di `<data_dir>/runners` secara terisolasi dari perpindahan `default_install_dir`, dan meneruskannya ke `IslandRunnersPanel` agar tombol **Open Folder** selalu membuka lokasi folder Proton yang sebenarnya.
- **Pemilihan `slr-x86_64.tar.xz` pada `Proton-CachyOS`:** Dipilih varian generik `*-slr-x86_64.tar.xz` agar kompatibel dengan seluruh CPU x86_64 tanpa crash instruksi ilegal (`SIGILL` di CPU lama tanpa AVX2). Builder boleh nanti menambahkan dukungan deteksi `x86-64-v3` opsional tanpa mengubah skema API.
- **DTO Internal `serde` di `backend/linux`:** Tipe serialisasi JSON ditaruh di `backend/linux` (bukan menambah dependency `serde` ke `shared/domain`) agar dependency graph `dolphin-domain` tetap bersih.
- **Katalog Awal 5 Game:** Menyediakan helper katalog bawaan di `shared/domain` agar daftar 5 game (`genshin`, `hsr`, `zzz`, `wuwa`, `endfield`) beserta path asset embedded konsisten antara `dolphin-backend-mock` dan `dolphin-backend-linux`.
- **Wewenang Builder:** Struktur internal submodul `backend/linux/src/` (`store.rs`, `runtime.rs`, `runners.rs`, `launcher.rs`, `prefix.rs`, `fs_ops.rs`), pilihan klien HTTP standar berbasis Tokio (`reqwest` dengan `rustls-tls` agar tidak butuh OpenSSL sistem distro!), serta implementasi parser `env_vars` yang rapi menjadi keleluasaan builder. *(Catatan pemilihan `rustls` penting agar target binary tetap bebas dependensi OpenSSL host).*

---

## 7. Rencana Pengujian & Verifikasi (Tanpa Ketergantungan Jaringan Luar / GUI)

Seluruh logika kritis `dolphin-backend-linux` harus dapat diverifikasi otomatis lewat `cargo test -p dolphin-backend-linux` (plus `cargo test --workspace`) dalam lingkungan terisolasi `TempDir`:

1. **Store (`config.json`):** Uji round-trip baca/tulis atomik `schema_version = 1`, pembuatan `.bak`, recovery saat `config.json` korup, serta persistensi perubahan `GlobalSettings` & `InstallSettings` termasuk `use_shared_prefix` dan `executable_path`.
2. **Prefix Lifecycle & Proteksi Uninstall:** Uji helper penamaan `<UPPERCASE><10DIGITS>` & anti-kolisi; uji pengalihan otomatis `WINEPREFIX` ke `<dir>/pfx` bila struktur `compatdata` terdeteksi; uji hard guard `remove_install` menolak penghapusan folder ketika `use_shared_prefix == true` atau ketika 2 install memakai path prefix sama.
3. **Mock HTTP Proton & Runtime Bootstrap:** Jalankan server HTTP lokal sementara (`127.0.0.1:0`) untuk menguji fetch API 4 grup runner (`UMU-Proton`, `Proton-GE`, `Proton-CachyOS`, `DW-Proton` + simulasi fallback mirror `dwproton-mirror`), pengiriman header `If-None-Match` (`ETag`) dan `304 Not Modified`, unduhan + verifikasi SHA256/512, ekstraksi `.tar.gz`/`.tar.xz` dengan perataan subfolder tunggal, penolakan zip-slip (`../evil`), unduhan `umu-run` zipapp tiruan, serta pre-warm `steamrt3` & `steamrt4`.
4. **Execution Engine dengan Fake `umu-run`:** Gunakan skrip shell stub sebagai `umu-run` tiruan dan `PROTONPATH/proton` stub untuk memverifikasi argumen CLI, pemecahan `launch_args` berkutipan, injeksi `WINEPREFIX`/`PROTONPATH`/`GAMEID=umu-default`/`env_vars`, pembersihan status `Preparing` → `Launching` → `Running` → `Idle`, laporan error `Toast` berisi `detail_log` saat exit code non-zero, serta penolakan `copy_authkey` Fase 1.
5. **UI & Integrasi Domain:** Unit test pada `shared/domain` (termasuk `determine_button_type` dengan versi `"Imported"`), `frontend/ui_shell` (`DownloadGameModal`, `IslandSettingsPanel`, `GameSettingsModal`, `IslandRunnersPanel` dengan `runners_dir`, `HomeOverlaysView`, `dispatcher`), dan kompilasi penuh `cargo clippy --workspace --all-targets -- -D warnings`.
