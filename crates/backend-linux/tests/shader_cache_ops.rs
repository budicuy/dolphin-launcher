use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use tempfile::tempdir;

use dolphin_backend_api::LauncherBackend;
use dolphin_backend_linux::ops::launch_ops::apply_shader_cache_env_vars;
use dolphin_backend_linux::ops::runner_prefix_ops::ensure_idle_for_shader_cache_clear;
use dolphin_backend_linux::{LinuxBackend, LinuxBackendConfig, LinuxDirs};
use dolphin_domain::{
    BackendError, CreateInstallRequest, RunningState, UninstallOptions,
};

fn test_backend(root: &std::path::Path) -> LinuxBackend {
    let dirs = LinuxDirs {
        config_dir: root.join("config"),
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
    };
    let cfg = LinuxBackendConfig { dirs };
    LinuxBackend::with_config(cfg).expect("create LinuxBackend")
}

#[test]
fn shader_cache_env_vars_cover_nvidia_amd_intel_dxvk3_and_vkd3d() {
    let shader_dir = PathBuf::from("/pfx/SHARED/shadercache/wuthering-waves");
    let mut env_map = BTreeMap::new();
    apply_shader_cache_env_vars(&mut env_map, &shader_dir, 4);

    assert_eq!(
        env_map.get("STEAM_COMPAT_SHADER_PATH").map(String::as_str),
        Some("/pfx/SHARED/shadercache/wuthering-waves")
    );
    assert_eq!(
        env_map.get("__GL_SHADER_DISK_CACHE").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        env_map
            .get("__GL_SHADER_DISK_CACHE_PATH")
            .map(String::as_str),
        Some("/pfx/SHARED/shadercache/wuthering-waves/nvidia")
    );
    assert_eq!(
        env_map
            .get("__GL_SHADER_DISK_CACHE_SIZE")
            .map(String::as_str),
        Some("4294967296")
    );
    assert_eq!(env_map.get("__GL_SHADER_DISK_CACHE_SKIP_CLEANUP"), None);

    assert_eq!(
        env_map.get("MESA_SHADER_CACHE_DISABLE").map(String::as_str),
        Some("false")
    );
    assert_eq!(
        env_map.get("MESA_SHADER_CACHE_DIR").map(String::as_str),
        Some("/pfx/SHARED/shadercache/wuthering-waves/mesa")
    );
    assert_eq!(
        env_map.get("MESA_SHADER_CACHE_MAX_SIZE").map(String::as_str),
        Some("4G")
    );
    assert_eq!(
        env_map.get("DXVK_SHADER_CACHE_PATH").map(String::as_str),
        Some("/pfx/SHARED/shadercache/wuthering-waves/dxvk")
    );
    assert_eq!(
        env_map.get("DXVK_STATE_CACHE_PATH").map(String::as_str),
        Some("/pfx/SHARED/shadercache/wuthering-waves/dxvk")
    );
    assert_eq!(
        env_map.get("VKD3D_SHADER_CACHE_PATH").map(String::as_str),
        Some("/pfx/SHARED/shadercache/wuthering-waves/vkd3d")
    );

    let mut env_100 = BTreeMap::new();
    apply_shader_cache_env_vars(&mut env_100, &shader_dir, 100);
    assert_eq!(
        env_100
            .get("__GL_SHADER_DISK_CACHE_SIZE")
            .map(String::as_str),
        Some("107374182400")
    );
    assert_eq!(
        env_100.get("MESA_SHADER_CACHE_MAX_SIZE").map(String::as_str),
        Some("100G")
    );
}

#[test]
fn user_custom_env_vars_override_shader_defaults() {
    let shader_dir = PathBuf::from("/pfx/SHARED/shadercache/genshin-impact");
    let mut env_map = BTreeMap::new();
    apply_shader_cache_env_vars(&mut env_map, &shader_dir, 2);

    let user_pairs = [
        ("__GL_SHADER_DISK_CACHE_SIZE", "8589934592"),
        ("MESA_SHADER_CACHE_MAX_SIZE", "16G"),
        ("__GL_SHADER_DISK_CACHE_SKIP_CLEANUP", "1"),
    ];
    for (k, v) in user_pairs {
        env_map.insert(k.to_string(), v.to_string());
    }

    assert_eq!(
        env_map
            .get("__GL_SHADER_DISK_CACHE_SIZE")
            .map(String::as_str),
        Some("8589934592")
    );
    assert_eq!(
        env_map.get("MESA_SHADER_CACHE_MAX_SIZE").map(String::as_str),
        Some("16G")
    );
    assert_eq!(
        env_map
            .get("__GL_SHADER_DISK_CACHE_SKIP_CLEANUP")
            .map(String::as_str),
        Some("1")
    );
}

#[tokio::test]
async fn get_shader_cache_info_and_clear_shader_cache_update_size_dynamically() {
    let temp = tempdir().expect("tempdir");
    let backend = test_backend(temp.path());

    let install_dir = temp.path().join("games/wuwa");
    fs::create_dir_all(&install_dir).expect("create install dir");
    let exe_path = install_dir.join("game.exe");
    fs::write(&exe_path, b"exe").expect("write exe");

    let inst_id = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".to_string(),
            install_dir: install_dir.display().to_string(),
            executable_path: exe_path.display().to_string(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: true,
            verify_on_import: false,
            selected_optional_packages: Vec::new(),
            ..Default::default()
        })
        .await
        .expect("add_install");

    let initial = backend
        .get_shader_cache_info(&inst_id)
        .await
        .expect("get_shader_cache_info");
    assert!(!initial.exists);
    assert_eq!(initial.size_bytes, 0);

    let shader_root = PathBuf::from(&initial.path);
    fs::create_dir_all(shader_root.join("nvidia")).expect("mkdir nvidia");
    fs::create_dir_all(shader_root.join("mesa")).expect("mkdir mesa");
    fs::create_dir_all(shader_root.join("dxvk")).expect("mkdir dxvk");
    fs::write(shader_root.join("nvidia/a.bin"), vec![1u8; 1024]).expect("write nvidia");
    fs::write(shader_root.join("mesa/b.bin"), vec![2u8; 2048]).expect("write mesa");
    fs::write(shader_root.join("dxvk/c.bin"), vec![3u8; 1024]).expect("write dxvk");

    let populated = backend
        .get_shader_cache_info(&inst_id)
        .await
        .expect("get_shader_cache_info populated");
    assert!(populated.exists);
    assert_eq!(populated.size_bytes, 4096);

    let cleared = backend
        .clear_shader_cache(&inst_id)
        .await
        .expect("clear_shader_cache");
    assert!(!cleared.exists);
    assert_eq!(cleared.size_bytes, 0);
    assert!(!shader_root.exists());
}

#[test]
fn clear_shader_cache_rejected_while_game_running() {
    let res = ensure_idle_for_shader_cache_clear(&RunningState::Running);
    assert!(matches!(res, Err(BackendError::Validation(_))));
}

#[tokio::test]
async fn uninstall_and_delete_game_data_clean_shader_only_when_slug_unshared() {
    let temp = tempdir().expect("tempdir");
    let backend = test_backend(temp.path());

    let dir1 = temp.path().join("games/wuwa1");
    let dir2 = temp.path().join("games/wuwa2");
    fs::create_dir_all(&dir1).expect("mkdir1");
    fs::create_dir_all(&dir2).expect("mkdir2");
    let exe1 = dir1.join("game.exe");
    let exe2 = dir2.join("game.exe");
    fs::write(&exe1, b"exe").expect("exe1");
    fs::write(&exe2, b"exe").expect("exe2");

    let inst1_id = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".to_string(),
            install_dir: dir1.display().to_string(),
            executable_path: exe1.display().to_string(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: true,
            verify_on_import: false,
            selected_optional_packages: Vec::new(),
            ..Default::default()
        })
        .await
        .expect("add inst1");

    let inst2_id = backend
        .add_install(CreateInstallRequest {
            game_id: "wuwa".to_string(),
            install_dir: dir2.display().to_string(),
            executable_path: exe2.display().to_string(),
            prefix_dir: String::new(),
            existing_install: true,
            skip_hash: true,
            verify_on_import: false,
            selected_optional_packages: Vec::new(),
            ..Default::default()
        })
        .await
        .expect("add inst2");

    let info = backend
        .get_shader_cache_info(&inst1_id)
        .await
        .expect("get_shader_cache_info");
    let shader_dir = PathBuf::from(&info.path);
    fs::create_dir_all(shader_dir.join("nvidia")).expect("mkdir nvidia");
    fs::write(shader_dir.join("nvidia/test.bin"), vec![1u8; 512]).expect("write shader");

    // Shared-slug preservation during delete_game_data_in_prefix
    backend
        .delete_game_data_in_prefix("SHARED", &inst1_id)
        .await
        .expect("delete_game_data_in_prefix inst1");
    assert!(
        shader_dir.exists(),
        "shader dir must remain after delete_game_data_in_prefix while inst2 shares the slug"
    );

    backend
        .remove_install(
            &inst1_id,
            UninstallOptions {
                acknowledged: true,
                delete_game_files: false,
                delete_prefix_data: false,
            },
        )
        .await
        .expect("remove inst1");
    assert!(
        shader_dir.exists(),
        "shader dir must remain while inst2 shares the slug"
    );

    // Single-install deletion via delete_game_data_in_prefix
    backend
        .delete_game_data_in_prefix("SHARED", &inst2_id)
        .await
        .expect("delete_game_data_in_prefix inst2");
    assert!(
        !shader_dir.exists(),
        "shader dir must be removed by delete_game_data_in_prefix when no other install shares the slug"
    );

    // Recreate shader file and verify remove_install also cleans unshared slug
    fs::create_dir_all(shader_dir.join("nvidia")).expect("mkdir nvidia again");
    fs::write(shader_dir.join("nvidia/test.bin"), vec![1u8; 512]).expect("write shader again");

    backend
        .remove_install(
            &inst2_id,
            UninstallOptions {
                acknowledged: true,
                delete_game_files: false,
                delete_prefix_data: false,
            },
        )
        .await
        .expect("remove inst2");
    assert!(
        !shader_dir.exists(),
        "shader dir must be removed when no remaining install shares the slug"
    );
}
