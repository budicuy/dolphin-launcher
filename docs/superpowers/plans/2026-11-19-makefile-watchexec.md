# Makefile + watchexec Migration Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Menginstal `watchexec-cli`, menambahkan `Makefile` independen untuk `dev`, `fresh`, `test`, `clippy`, `build`, dan `build-production`, serta menghapus kode lama `watch.rs`, `fresh.rs`, flag `--fresh`/`--no-watch`, alias `cargo fresh`, dan dependensi `notify`.

**Architecture:** Orkestrasi *hot-reload* dan *fresh XDG reset* dipindahkan keluar dari binary Rust ke `Makefile` root workspace menggunakan `watchexec -r` dan shell reset sekali jalan pada target `fresh`. Binary `dolphin-launcher` hanya menyisakan parsing `--install <ID>` dan `-h/--help`.

**Tech Stack:** GNU Make, `watchexec-cli`, Rust / Cargo Workspace (`dolphin-launcher`).

**Spec:** `docs/superpowers/specs/2026-11-19-makefile-watchexec-design.md`

## Global Constraints

- `Makefile` harus independen tanpa melempar logika `--fresh` atau `--no-watch` ke `cargo`.
- Target `Makefile` yang wajib ada: `dev`, `fresh`, `test`, `clippy`, `build`, `build-production` (tanpa `install`).
- Target `fresh` hanya mereset state XDG & UMU **sekali** sebelum menjalankan mode watching (`dev`).
- Seluruh target `cargo clippy --workspace --all-targets -- -D warnings` dan `cargo test --workspace` harus lulus setelah pembersihan kode.

## Review Focus

- `make fresh` memakai path fallback `$HOME/.config`, `$HOME/.local/share`, `$HOME/.cache`, `$HOME/.local/state` bila `XDG_*_HOME` kosong atau tidak diset, dan tidak menghapus folder game di luar state launcher.
- `make dev` memantau `frontend`, `backend`, `shared`, `assets`, dan `Cargo.toml` dengan ekstensi `rs,toml,svg,webp,ttf,png,jpg` serta mengirim sinyal restart bersih (`-r`).
- Penghapusan `watch.rs` dan `fresh.rs` tidak meninggalkan dead import, dead test, atau dependensi tak terpakai (`notify`, `libc` di `frontend/app`).
- `dolphin-launcher --fresh` dan `--no-watch` ditolak sebagai `Unknown flag` setelah dihapus dari `cli.rs`, sementara `--install <ID>` dan `--help` tetap berfungsi normal.
- `.cargo/config.toml` tetap mempertahankan konfigurasi linker `lld` (`rustflags = ["-C", "link-arg=-fuse-ld=lld"]`).

---

### Task 1: Instalasi `watchexec-cli` dan Pembuatan `Makefile`

**Files:**
- Create: `Makefile`
- Modify: `.cargo/config.toml`

- [ ] **Step 1: Install `watchexec-cli` melalui Cargo**
  Jalankan: `cargo install watchexec-cli`
  Verifikasi: `command -v watchexec && watchexec --version` berhasil dan menampilkan versi.

- [ ] **Step 2: Buat `Makefile` independen di root workspace**
  Tulis `Makefile` dengan `.PHONY: dev fresh test clippy build build-production` yang berisi:
  - `WATCH_DIRS`: `-w frontend -w backend -w shared -w assets -w Cargo.toml`
  - `WATCH_EXTS`: `-e rs,toml,svg,webp,ttf,png,jpg`
  - `dev`: `watchexec -r $(WATCH_DIRS) $(WATCH_EXTS) -- cargo run`
  - `fresh`: menghapus direktori/file state XDG & UMU (`XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME`, `XDG_STATE_HOME` dengan fallback `$HOME`) satu kali lalu memanggil `$(MAKE) dev`.
  - `test`: `cargo test --workspace`
  - `clippy`: `cargo clippy --workspace --all-targets -- -D warnings`
  - `build`: `cargo build --workspace`
  - `build-production`: `cargo build --workspace --release`

- [ ] **Step 3: Hapus `[alias] fresh` dari `.cargo/config.toml`**
  Sisakan bagian `[target.x86_64-unknown-linux-gnu]` saja.

- [ ] **Step 4: Verifikasi target `Makefile` (`make -n dev`, `make -n fresh`, `make clippy`, `make test`)**
  Jalankan `make -n dev && make -n fresh` untuk memastikan ekspansi perintah valid.

---

### Task 2: Hapus `watch.rs`, `fresh.rs`, CLI flags lama, dan dependensi `notify`

**Files:**
- Delete: `frontend/app/src/watch.rs`
- Delete: `frontend/app/src/fresh.rs`
- Modify: `frontend/app/src/lib.rs`
- Modify: `frontend/app/src/cli.rs`
- Modify: `frontend/app/src/main.rs`
- Modify: `frontend/app/tests/cli_and_startup.rs`
- Modify: `frontend/app/Cargo.toml`
- Modify: `Cargo.toml` (hapus `notify` dan cek penggunaan `libc` di workspace)

- [ ] **Step 1: Perbarui `frontend/app/tests/cli_and_startup.rs` & test di `main.rs` untuk perilaku CLI baru**
  Hapus asersi `--fresh` dan `--no-watch`; pastikan `--fresh` dan `--no-watch` menghasilkan `Err` (`Unknown flag`) dan `usage_text()` hanya menampilkan `--install <ID>` dan `-h, --help`.

- [ ] **Step 2: Hapus modul `watch` dan `fresh`, serta bersihkan `cli.rs`, `main.rs`, `lib.rs`**
  - Hapus `pub mod fresh;` dan `pub mod watch;` di `frontend/app/src/lib.rs`.
  - Hapus `frontend/app/src/fresh.rs` dan `frontend/app/src/watch.rs`.
  - Bersihkan `fresh` dan `no_watch` dari `frontend/app/src/cli.rs`.
  - Hapus blok `cli.fresh` dan `!cli.no_watch` / `DOLPHIN_NO_WATCH` di `frontend/app/src/main.rs`.

- [ ] **Step 3: Bersihkan `Cargo.toml`**
  - Hapus `notify` (dan `libc` jika tidak dipakai di `frontend/app`) dari `frontend/app/Cargo.toml`.
  - Hapus `notify` (dan `libc` hanya jika tidak dipakai crate workspace mana pun) dari root `Cargo.toml`.

- [ ] **Step 4: Verifikasi penuh dengan `Makefile`**
  Jalankan `make clippy && make test && make build` dan pastikan semuanya lulus dengan exit code `0`.

---

### Task 3: Pembaruan Dokumentasi (`README.md`)

**Files:**
- Modify: `README.md`

- [ ] **Step 1: Perbarui bagian Development & Opsi CLI di `README.md`**
  - Tambahkan kewajiban instalasi manual `watchexec` (`cargo install watchexec-cli`) sebagai prasyarat mode watching.
  - Ganti panduan `cargo fresh`, `--no-watch`, dan supervisor `notify` dengan daftar perintah `Makefile`: `make dev`, `make fresh`, `make test`, `make clippy`, `make build`, `make build-production`.
  - Perbarui `Opsi CLI` agar hanya menampilkan `--install <ID>` dan `-h, --help`.

- [ ] **Step 2: Pastikan tidak ada sisa referensi usang di `README.md`**
  Jalankan `rg -n 'cargo fresh|--fresh|--no-watch|notify' README.md` dan pastikan hasilnya kosong.

- [ ] **Step 3: Commit seluruh perubahan di branch `feat/makefile-watchexec`**
