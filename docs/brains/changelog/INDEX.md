# Indeks Changelog Proyek

> Acuan cepat riwayat versi (terbaru di atas). Saat `systematic-debugging` Fase 1, pindai kolom **Area / File Utama** dan **Ringkasan** terlebih dahulu untuk menemukan versi yang menyentuh fitur bermasalah sebelum membuka file detailnya.

| Versi | Tanggal | Topik | Ringkasan | Area / File Utama | File |
|---|---|---|---|---|---|
| `v0.3.0` | 06-12-26 | `gamepad-update-notifications` | Ikon Settings & badge counter update di UI Gamepad Mode plus auto-check pasca Instant Startup dengan cache TTL 15 menit (idle-only) | crates/storage/fast_startup, crates/backend-linux, ui/gamepad_mode, ui/root_shell | [changelog-v0.3.0-gamepad-update-notifications-06-12-26.md](./changelog-v0.3.0-gamepad-update-notifications-06-12-26.md) |
| `v0.2.0` | 06-12-26 | `endfield-suspend-bridge` | Integrasi peluncuran permanen Arknights: Endfield dengan crate internal #![no_std] Win32 bridge dan unduh otomatis Games.exe | crates/endfield-bridge, crates/storage, crates/game-cdn, crates/backend-linux, .github/workflows/release.yml | [changelog-v0.2.0-endfield-suspend-bridge-06-12-26.md](./changelog-v0.2.0-endfield-suspend-bridge-06-12-26.md) |
| `v0.1.8` | 05-12-26 | `pgr-prefix-appdata` | Perbaikan jalur AppData prefix PGR (kurogame/PGR & KR_G143) | crates/wine-prefix | [changelog-v0.1.8-pgr-prefix-appdata-05-12-26.md](./changelog-v0.1.8-pgr-prefix-appdata-05-12-26.md) |
| `v0.1.7` | 05-12-26 | `wuwa-prefix-cleanup` | Perbaikan deteksi AppData WuWa (KR_G153) & pembersihan legacy prefix_path | wine-prefix, domain, storage, game-settings-ctrl, backend-linux, ui | [changelog-v0.1.7-wuwa-prefix-cleanup-05-12-26.md](./changelog-v0.1.7-wuwa-prefix-cleanup-05-12-26.md) |
