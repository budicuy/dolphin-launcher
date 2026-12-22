# Third-Party Notices

This repository includes minimal vendored source files from the following third-party open-source project:

## HDiffPatch (`v5.1.3`)

- **Upstream:** https://github.com/sisong/HDiffPatch
- **Version:** `v5.1.3`
- **Location:** `crates/hdiffpatch/vendor/`
- **License:** MIT License (Copyright (c) 2012-2025 HouSisong)
- **Full license text:** [crates/hdiffpatch/vendor/LICENSE](crates/hdiffpatch/vendor/LICENSE)

Only the minimal patch-only C source and header files required to apply `HDIFF19` directory patches with `fadler64` checksums are vendored; `zstd` decompression is delegated to the workspace `zstd` crate.
