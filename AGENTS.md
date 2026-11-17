# Project Agent Instructions (`hyperx-launcher`)

## Wajib Menggunakan Skill `superpowers`

Untuk **setiap** tugas, pertanyaan, perbaikan bug, maupun pembuatan fitur baru di repository ini, agent **wajib** mengikuti disiplin workflow dari plugin `superpowers`:

1. **Selalu mulai dengan `superpowers:using-superpowers`**: periksa dan baca skill `superpowers` yang relevan **sebelum** menjawab, bertanya klarifikasi, mengeksplorasi kode, atau mengedit file. Umumkan skill yang dipakai (`Using superpowers:<nama-skill> to ...`).
2. **Perbaikan bug / perilaku tak terduga** → wajib gunakan `superpowers:systematic-debugging` (investigasi akar masalah terlebih dahulu sebelum mengusulkan atau menulis perbaikan).
3. **Fitur baru / perubahan arsitektur / UI baru** → wajib gunakan `superpowers:brainstorming` lalu `superpowers:writing-plans` sebelum menyentuh kode.
4. **Penulisan kode & pengujian** → ikuti `superpowers:test-driven-development` dan selalu tutup dengan `superpowers:verification-before-completion` (jalankan `cargo test` dan `cargo clippy --workspace --all-targets --all-features -- -D warnings` setelah edit terakhir sebelum menyatakan selesai).
5. **Bahasa respons** → gunakan Bahasa Indonesia yang jelas dan alami untuk seluruh penjelasan kepada pengguna, sambil mempertahankan token protokol, nama skill, nama simbol, dan path file apa adanya.
