# Third-Party Notices

No third-party C source files are vendored in this repository.

`crates/hdiffpatch` is implemented in pure Rust (`#![forbid(unsafe_code)]`) for applying `HDIFF19&zstd&fadler64` / `HDIFF13&zstd` directory patches, delegating `zstd` decompression to the workspace `zstd` crate and MD5 hashing to the workspace `md-5` crate.
