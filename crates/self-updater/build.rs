use std::process::Command;

fn main() {
    for var in [
        "DOLPHIN_BUILD_VERSION",
        "DOLPHIN_BUILD_COMMIT",
        "GITHUB_SHA",
        "DOLPHIN_BUILD_CHANNEL",
        "DOLPHIN_BUILD_TIMESTAMP",
    ] {
        println!("cargo:rerun-if-env-changed={var}");
    }

    let commit = resolve_commit();
    let channel = resolve_channel();
    let version = resolve_version();
    let timestamp = std::env::var("DOLPHIN_BUILD_TIMESTAMP").unwrap_or_default();

    println!("cargo:rustc-env=DOLPHIN_BUILD_COMMIT={commit}");
    println!("cargo:rustc-env=DOLPHIN_BUILD_CHANNEL={channel}");
    println!("cargo:rustc-env=DOLPHIN_BUILD_VERSION={version}");
    println!("cargo:rustc-env=DOLPHIN_BUILD_TIMESTAMP={timestamp}");
}

fn resolve_commit() -> String {
    if let Ok(val) = std::env::var("DOLPHIN_BUILD_COMMIT") {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return trimmed.chars().take(12).collect::<String>().to_ascii_lowercase();
        }
    }
    if let Ok(val) = std::env::var("GITHUB_SHA") {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return trimmed.chars().take(12).collect::<String>().to_ascii_lowercase();
        }
    }
    if let Ok(output) = Command::new("git")
        .args(["rev-parse", "--short=12", "HEAD"])
        .output()
        && output.status.success()
    {
        let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !s.is_empty() {
            return s.to_ascii_lowercase();
        }
    }
    "dev".to_string()
}

fn resolve_channel() -> String {
    if let Ok(val) = std::env::var("DOLPHIN_BUILD_CHANNEL") {
        let trimmed = val.trim().to_ascii_lowercase();
        if !trimmed.is_empty() {
            return trimmed;
        }
    }
    "dev".to_string()
}

fn resolve_version() -> String {
    if let Ok(val) = std::env::var("DOLPHIN_BUILD_VERSION") {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.1.0".to_string())
}
