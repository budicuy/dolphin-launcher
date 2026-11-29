# Desain Migrasi Hot Reload ke Makefile + watchexec

**Tanggal:** 2026-11-19
**Status:** Disetujui

## Tujuan
Memindahkan orkestrasi mode pengembangan (*watching*, *fresh reset*, testing, linting, dan build) sepenuhnya ke `Makefile` independen berbasis `watchexec`, sekaligus menghapus kode lama (`watch.rs`, `fresh.rs`, flag `--fresh` / `--no-watch`, alias `cargo fresh`, dan dependensi `notify`) agar kode binary launcher lebih bersih dan ramping.

## Ruang Lingkup & Arsitektur

1. **Instalasi `watchexec`**
   - Menginstal `watchexec-cli` melalui Cargo (`cargo install watchexec-cli`) agar perintah `watchexec` tersedia untuk target `Makefile`.

2. **`Makefile` Independen di Root Workspace**
   - `make dev`: menjalankan `watchexec` dengan restart otomatis (`-r`) memantau `frontend`, `backend`, `shared`, `assets`, dan `Cargo.toml` untuk ekstensi `rs,toml,svg,webp,ttf,png,jpg`, lalu menjalankan `cargo run`.
   - `make fresh`: mereset state XDG & UMU launcher **sekali** langsung lewat shell di `Makefile` (menghormati `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, `XDG_CACHE_HOME`, `XDG_STATE_HOME` atau fallback `$HOME`), lalu langsung memanggil `make dev` sehingga reset tidak terulang setiap kali file disimpan.
     - Target direktori/file yang dihapus:
       - `$XDG_CONFIG_HOME/dolphin-launcher` (fallback `~/.config/dolphin-launcher`)
       - `$XDG_DATA_HOME/dolphin-launcher/{runners,prefixes,runtime,downloads,active-session.json}` (fallback `~/.local/share/...`)
       - `$XDG_DATA_HOME/umu/{steamrt3,steamrt4}` (fallback `~/.local/share/...`)
       - `$XDG_CACHE_HOME/dolphin-launcher` (fallback `~/.cache/dolphin-launcher`)
       - `$XDG_STATE_HOME/dolphin-launcher` (fallback `~/.local/state/dolphin-launcher`)
   - `make test`: `cargo test --workspace`
   - `make clippy`: `cargo clippy --workspace --all-targets -- -D warnings`
   - `make build`: `cargo build --workspace`
   - `make build-production`: `cargo build --workspace --release`

3. **Pembersihan Kode Lama**
   - Menghapus `frontend/app/src/watch.rs` dan `frontend/app/src/fresh.rs`, serta deklarasi `pub mod watch;` dan `pub mod fresh;` di `frontend/app/src/lib.rs`.
   - Menghapus blok `--fresh` dan `!cli.no_watch` / `DOLPHIN_NO_WATCH` di `frontend/app/src/main.rs` beserta unit test terkait.
   - Menghapus `--fresh`, `--no-watch`, serta field `fresh` dan `no_watch` dari `CliArgs` dan `HELP_TEXT` di `frontend/app/src/cli.rs`, serta memperbarui test di `frontend/app/tests/cli_and_startup.rs`.
   - Menghapus `[alias] fresh` dari `.cargo/config.toml` (tetap mempertahankan `rustflags` linker `lld`).
   - Menghapus dependensi `notify` (dan `libc` dari `frontend/app/Cargo.toml` jika tidak dipakai di luar `watch.rs`; serta dari root `Cargo.toml` jika tidak dipakai crate lain).

4. **Pembaruan Dokumentasi (`README.md`)**
   - Menambahkan prasyarat wajib instalasi manual `watchexec` (`cargo install watchexec-cli` atau package manager sistem) pada bagian Development.
   - Mendokumentasikan perintah `Makefile`: `make dev`, `make fresh`, `make test`, `make clippy`, `make build`, dan `make build-production`.
   - Menghapus dokumentasi lama terkait supervisor `notify`, `cargo fresh`, `.cargo/config.toml` alias, `--fresh`, dan `--no-watch` (termasuk di bagian Opsi CLI).
