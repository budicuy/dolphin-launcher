# Third-Party Notices

No third-party C source files are vendored in this repository.

## Vendored Rust Crates

- **`vendor/gpui_ce_linux` (`0.3.0`)** — Community fork of Zed's GPU-accelerated UI framework (`gpui-ce`), licensed under the **Apache License 2.0**.

## Pure-Rust Reimplementations

- `crates/hdiffpatch` is implemented in pure Rust (`#![forbid(unsafe_code)]`) for applying `HDIFF19&zstd&fadler64` / `HDIFF13&zstd` directory patches, delegating `zstd` decompression to the workspace `zstd` crate and MD5 hashing to the workspace `md-5` crate.

## Icons & Fonts

See `assets/ATTRIBUTION.md` for icon and font attribution details. Game names, logos, and artwork belong to their respective publishers and are not covered by this repository's MIT License.
