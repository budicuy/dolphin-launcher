use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

struct BridgeSpec {
    feature_env: &'static str,
    win32_subdir: &'static str,
    def_files: &'static [&'static str],
    subsystem: &'static str,
    output_exe_name: &'static str,
}

const BRIDGES: &[BridgeSpec] = &[
    BridgeSpec {
        feature_env: "CARGO_FEATURE_ENDFIELD",
        win32_subdir: "endfield",
        def_files: &["kernel32.def"],
        subsystem: "WINDOWS",
        output_exe_name: "dolphin-endfield-bridge.exe",
    },
    BridgeSpec {
        feature_env: "CARGO_FEATURE_SILVER_PALACE",
        win32_subdir: "silver_palace",
        def_files: &["kernel32.def"],
        subsystem: "WINDOWS",
        output_exe_name: "dolphin-silver-palace-bridge.exe",
    },
    BridgeSpec {
        feature_env: "CARGO_FEATURE_XXMI",
        win32_subdir: "xxmi",
        def_files: &["kernel32.def", "user32.def"],
        subsystem: "CONSOLE",
        output_exe_name: "dolphin-xxmi-bridge.exe",
    },
];

fn build_pe_bridge(manifest_dir: &Path, out_dir: &Path, spec: &BridgeSpec) {
    let win32_dir = manifest_dir.join("win32").join(spec.win32_subdir);
    let main_rs_path = win32_dir.join("main.rs");
    let exe_out_path = out_dir.join(spec.output_exe_name);

    // Isolate generated import libraries per bridge so different `.def` sets never clobber each other.
    let lib_dir = out_dir.join(format!("import-libs-{}", spec.win32_subdir));
    std::fs::create_dir_all(&lib_dir).unwrap_or_else(|err| {
        panic!(
            "failed to create import library dir {}: {err}",
            lib_dir.display()
        )
    });

    for def_name in spec.def_files {
        let def_path = win32_dir.join(def_name);
        let stem = Path::new(def_name)
            .file_stem()
            .expect("def file stem")
            .to_string_lossy();
        let import_lib_path = lib_dir.join(format!("{stem}.lib"));

        let dlltool_output = Command::new("llvm-dlltool")
            .arg("-m")
            .arg("i386:x86-64")
            .arg("-d")
            .arg(&def_path)
            .arg("-l")
            .arg(&import_lib_path)
            .output()
            .expect(
                "failed to invoke `llvm-dlltool` (install LLVM tools, e.g. `sudo apt install llvm`)",
            );

        if !dlltool_output.status.success() {
            panic!(
                "llvm-dlltool failed for {} (exit {:?}). Install LLVM tools (e.g. `sudo apt install llvm`).\nstderr:\n{}",
                def_path.display(),
                dlltool_output.status.code(),
                String::from_utf8_lossy(&dlltool_output.stderr)
            );
        }
    }

    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let mut native_search_arg = std::ffi::OsString::from("native=");
    native_search_arg.push(&lib_dir);

    let subsystem_arg = format!("link-arg=/SUBSYSTEM:{}", spec.subsystem);

    let rustc_output = Command::new(&rustc)
        .env_remove("RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .arg(&main_rs_path)
        .arg("--edition")
        .arg("2024")
        .arg("--target")
        .arg("x86_64-pc-windows-msvc")
        .arg("-C")
        .arg("opt-level=z")
        .arg("-C")
        .arg("lto=fat")
        .arg("-C")
        .arg("codegen-units=1")
        .arg("-C")
        .arg("panic=abort")
        .arg("-C")
        .arg("strip=symbols")
        .arg("-C")
        .arg("linker=lld-link")
        .arg("-C")
        .arg("link-arg=/NODEFAULTLIB")
        .arg("-C")
        .arg(&subsystem_arg)
        .arg("-C")
        .arg("link-arg=/ENTRY:mainCRTStartup")
        .arg("-C")
        .arg("link-arg=/OPT:REF")
        .arg("-C")
        .arg("link-arg=/OPT:ICF")
        .arg("-L")
        .arg(&native_search_arg)
        .arg("-o")
        .arg(&exe_out_path)
        .output()
        .expect(
            "failed to invoke `rustc` for x86_64-pc-windows-msvc. Ensure target & linker are installed: rustup target add x86_64-pc-windows-msvc (plus llvm/lld)",
        );

    if !rustc_output.status.success() {
        panic!(
            "failed to compile win32 bridge PE {} (exit {:?}). Ensure target & linker are installed: rustup target add x86_64-pc-windows-msvc (plus llvm/lld).\nstderr:\n{}",
            spec.output_exe_name,
            rustc_output.status.code(),
            String::from_utf8_lossy(&rustc_output.stderr)
        );
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=win32/common/cmdline.rs");

    let manifest_dir = PathBuf::from(
        env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set by Cargo"),
    );
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR must be set by Cargo"));

    for spec in BRIDGES {
        if env::var_os(spec.feature_env).is_none() {
            continue;
        }
        println!(
            "cargo:rerun-if-changed=win32/{}/main.rs",
            spec.win32_subdir
        );
        for def_name in spec.def_files {
            println!(
                "cargo:rerun-if-changed=win32/{}/{def_name}",
                spec.win32_subdir
            );
        }
        build_pe_bridge(&manifest_dir, &out_dir, spec);
    }
}
