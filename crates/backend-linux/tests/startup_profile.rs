use std::time::Instant;

use dolphin_backend_api::LauncherBackend;
use dolphin_backend_linux::{
    LinuxBackend, LinuxBackendConfig, LinuxConfigStore, LinuxDirs,
};
use tempfile::tempdir;

#[tokio::test]
async fn profile_baseline_startup_steps() {
    let tmp = tempdir().unwrap();
    let dirs = LinuxDirs {
        config_dir: tmp.path().join("config"),
        data_dir: tmp.path().join("data"),
        cache_dir: tmp.path().join("cache"),
    };

    // Copy real config/cache if present (excluding huge games/runners) to mirror real startup
    let home = std::env::var("HOME").unwrap_or_default();
    let real_cfg = std::path::PathBuf::from(&home).join(".config/dolphin-launcher");
    let real_cache = std::path::PathBuf::from(&home).join(".cache/dolphin-launcher");
    let real_data = std::path::PathBuf::from(&home).join(".local/share/dolphin-launcher");

    std::fs::create_dir_all(&dirs.config_dir).unwrap();
    std::fs::create_dir_all(&dirs.cache_dir).unwrap();
    std::fs::create_dir_all(&dirs.data_dir).unwrap();
    if real_cfg.is_dir() {
        for name in ["config.json", "profile.conf"] {
            let src = real_cfg.join(name);
            if src.is_file() {
                let _ = std::fs::copy(&src, dirs.config_dir.join(name));
            }
        }
    }
    if real_cache.join("proton_releases.json").is_file() {
        let _ = std::fs::copy(
            real_cache.join("proton_releases.json"),
            dirs.cache_dir.join("proton_releases.json"),
        );
    }

    let t0 = Instant::now();
    dirs.ensure_base_directories().unwrap();
    let t_dirs = t0.elapsed();

    let t1 = Instant::now();
    let store = LinuxConfigStore::new(dirs.config_dir.clone());
    let loaded = store.load_or_init().unwrap();
    let t_store = t1.elapsed();

    let t3 = Instant::now();
    let _http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .unwrap();
    let t_http = t3.elapsed();

    let cfg = LinuxBackendConfig {
        dirs: dirs.clone(),
    };

    let t4 = Instant::now();
    let _native_proton = dolphin_backend_linux::probe_dolphin_proton(&dirs);
    let t_rt = t4.elapsed();

    let t6 = Instant::now();
    let _prefixes = dolphin_backend_linux::list_prefixes_for_schema(&dirs, &loaded.schema);
    let t_prefixes = t6.elapsed();

    let t_backend_start = Instant::now();
    let backend = LinuxBackend::with_config(cfg).unwrap();
    let t_backend_new = t_backend_start.elapsed();

    let t_boot_start = Instant::now();
    let snap = backend.bootstrap().await.unwrap();
    let t_bootstrap = t_boot_start.elapsed();

    // Measure warm subsequent startup with StartupSyncCache populated
    let mut cache = dolphin_backend_linux::fast_startup::StartupSyncCache::load(&dirs.cache_dir);
    let now_s = dolphin_backend_linux::fast_startup::StartupSyncCache::now_epoch_secs();
    cache.mark_media_synced("wuwa", now_s);
    cache.save().unwrap();

    let t_warm_start = Instant::now();
    let warm_cache = dolphin_backend_linux::fast_startup::StartupSyncCache::load(&dirs.cache_dir);
    let skip_media = !warm_cache.should_sync_media("wuwa", true, now_s + 10);
    let _ = skip_media;
    let skip_size_walk = !dolphin_backend_linux::fast_startup::should_recalculate_install_size(
        snap.installs
            .first()
            .map(|c| c.id.len() as u64 + 100)
            .unwrap_or(100),
    );
    let t_warm_check = t_warm_start.elapsed();

    // Measure real prefixes/runners/games dir scan if real_data exists
    let t_real_prefixes = if real_data.join("prefixes").is_dir() {
        let mut real_dirs = dirs.clone();
        real_dirs.data_dir = real_data.clone();
        let tp = Instant::now();
        let _ = dolphin_backend_linux::list_prefixes_for_schema(&real_dirs, &loaded.schema);
        Some(tp.elapsed())
    } else {
        None
    };

    let t_real_size_walk = if let Some(first) = loaded.schema.installs.first() {
        let p = std::path::PathBuf::from(&first.install_path);
        if p.exists() {
            let ts = Instant::now();
            let sz = dolphin_backend_linux::calculate_dir_size_bytes(&p);
            Some((ts.elapsed(), sz))
        } else {
            None
        }
    } else {
        None
    };

    eprintln!("=== BASELINE STARTUP PROFILE ===");
    eprintln!("dirs.ensure_all:           {:.2} ms", t_dirs.as_secs_f64() * 1000.0);
    eprintln!("store.load_or_init:        {:.2} ms ({} installs)", t_store.as_secs_f64() * 1000.0, loaded.schema.installs.len());
    eprintln!("reqwest::Client::build:    {:.2} ms", t_http.as_secs_f64() * 1000.0);
    eprintln!("probe_dolphin_proton:      {:.2} ms", t_rt.as_secs_f64() * 1000.0);
    eprintln!("list_prefixes (tmp):       {:.2} ms", t_prefixes.as_secs_f64() * 1000.0);
    if let Some(rp) = t_real_prefixes {
        eprintln!("list_prefixes (REAL dir):  {:.2} ms", rp.as_secs_f64() * 1000.0);
    }
    if let Some((sw, sz)) = t_real_size_walk {
        eprintln!("calculate_dir_size (REAL): {:.2} ms ({:.2} GB)", sw.as_secs_f64() * 1000.0, sz as f64 / 1e9);
    }
    eprintln!("LinuxBackend::with_config: {:.2} ms", t_backend_new.as_secs_f64() * 1000.0);
    eprintln!("bootstrap() total:         {:.2} ms ({} catalog, installed={})", t_bootstrap.as_secs_f64() * 1000.0, snap.catalog.len(), snap.native_proton.installed);
    eprintln!("TOTAL blocking startup:    {:.2} ms", (t_backend_new + t_bootstrap).as_secs_f64() * 1000.0);
    eprintln!(
        "WARM cache check:          {:.3} ms (skip_media={}, skip_111GB_size_walk={})",
        t_warm_check.as_secs_f64() * 1000.0,
        skip_media,
        skip_size_walk
    );
}
