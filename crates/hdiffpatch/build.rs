use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let vendor = manifest_dir.join("vendor");
    let hpatch = vendor.join("libHDiffPatch").join("HPatch");
    let dir_patch = vendor.join("dirDiffPatch").join("dir_patch");
    let adler_dir = vendor
        .join("libHDiffPatch")
        .join("HDiff")
        .join("private_diff")
        .join("limit_mem_diff");
    let shim = manifest_dir.join("c").join("hdiff_shim.c");

    println!("cargo:rerun-if-changed={}", shim.display());
    println!("cargo:rerun-if-changed={}", vendor.display());

    let mut build = cc::Build::new();
    build
        .warnings(false)
        .include(&vendor)
        .include(&hpatch)
        .include(&dir_patch)
        .include(&adler_dir)
        .define("_IS_NEED_DIR_DIFF_PATCH", "1")
        .define("_IS_USED_MULTITHREAD", "0")
        .define("_HPATCH_IS_USED_MULTITHREAD", "0")
        .define("_IS_NEED_DEFAULT_CompressPlugin", "0")
        .define("_IS_NEED_DEFAULT_ChecksumPlugin", "0")
        .define("_IS_NEED_WINDOW_DIFF", "0")
        .define("_IS_NEED_SINGLE_STREAM_DIFF", "1")
        .define("_IS_NEED_FAST_ADLER128", "0")
        .define("_IS_NEED_PRINT_LOG", "0")
        .define("_LARGEFILE_SOURCE", None)
        .define("_FILE_OFFSET_BITS", "64")
        .file(vendor.join("file_for_patch.c"))
        .file(hpatch.join("patch.c"))
        .file(dir_patch.join("dir_patch.c"))
        .file(dir_patch.join("dir_patch_tools.c"))
        .file(dir_patch.join("new_dir_output.c"))
        .file(dir_patch.join("new_stream.c"))
        .file(dir_patch.join("ref_stream.c"))
        .file(dir_patch.join("res_handle_limit.c"))
        .file(adler_dir.join("adler_roll.c"))
        .file(&shim);

    build.compile("dolphin_hdiffpatch_c");
}
