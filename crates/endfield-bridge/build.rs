use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=win32/main.rs");
    println!("cargo:rerun-if-changed=win32/cmdline.rs");
    println!("cargo:rerun-if-changed=win32/kernel32.def");
    println!("cargo:rerun-if-changed=build.rs");

    let manifest_dir = PathBuf::from(
        env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set by Cargo"),
    );
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR must be set by Cargo"));

    let def_path = manifest_dir.join("win32").join("kernel32.def");
    let import_lib_path = out_dir.join("kernel32.lib");
    let main_rs_path = manifest_dir.join("win32").join("main.rs");
    let exe_out_path = out_dir.join("dolphin-endfield-bridge.exe");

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
            "llvm-dlltool failed (exit {:?}). Install LLVM tools (e.g. `sudo apt install llvm`).\nstderr:\n{}",
            dlltool_output.status.code(),
            String::from_utf8_lossy(&dlltool_output.stderr)
        );
    }

    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let mut native_search_arg = std::ffi::OsString::from("native=");
    native_search_arg.push(&out_dir);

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
        .arg("link-arg=/SUBSYSTEM:WINDOWS")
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
            "failed to compile win32 bridge PE (exit {:?}). Ensure target & linker are installed: rustup target add x86_64-pc-windows-msvc (plus llvm/lld).\nstderr:\n{}",
            rustc_output.status.code(),
            String::from_utf8_lossy(&rustc_output.stderr)
        );
    }
}
