    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::spawn::environ_matches_session_scoped;
    use crate::*;

    fn sample_session_info(install_id: &str, token: &str, prefix: &str) -> PersistedSessionInfo {
        PersistedSessionInfo {
            install_id: install_id.to_string(),
            session_token: token.to_string(),
            pgid: None,
            wineprefix: PathBuf::from(prefix),
            proton_path: PathBuf::from("/opt/proton"),
            executable: PathBuf::from("/games/game.exe"),
            tracked_child_exe: None,
        }
    }

    #[test]
    fn environ_matches_session_rejects_sibling_session_in_same_wineprefix() {
        let info_a = sample_session_info("game_a", "tok_a", "/shared/prefix");

        // WINEPREFIX appears before DOLPHIN_SESSION_ID=tok_b
        let environ_b_first_prefix = b"WINEPREFIX=/shared/prefix\0DOLPHIN_SESSION_ID=tok_b\0";
        assert!(
            !environ_matches_session(environ_b_first_prefix, &info_a),
            "must reject sibling session even when WINEPREFIX appears first"
        );

        // DOLPHIN_SESSION_ID=tok_b appears before WINEPREFIX
        let environ_b_first_token = b"DOLPHIN_SESSION_ID=tok_b\0WINEPREFIX=/shared/prefix\0";
        assert!(
            !environ_matches_session(environ_b_first_token, &info_a),
            "must reject sibling session when DOLPHIN_SESSION_ID appears first"
        );

        // Matching token in same prefix returns true
        let environ_a = b"WINEPREFIX=/shared/prefix\0DOLPHIN_SESSION_ID=tok_a\0";
        assert!(environ_matches_session(environ_a, &info_a));

        // Legacy process without DOLPHIN_SESSION_ID still matches via WINEPREFIX fallback
        let environ_no_token = b"WINEPREFIX=/shared/prefix\0PATH=/usr/bin\0";
        assert!(environ_matches_session(environ_no_token, &info_a));
    }

    #[test]
    fn environ_matches_session_scoped_respects_prefix_fallback_flag() {
        let info_a = sample_session_info("game_a", "tok_a", "/shared/prefix");
        let environ_prefix_only = b"WINEPREFIX=/shared/prefix\0STEAM_COMPAT_DATA_PATH=/shared/prefix\0";
        assert!(environ_matches_session_scoped(environ_prefix_only, &info_a, true));
        assert!(
            !environ_matches_session_scoped(environ_prefix_only, &info_a, false),
            "must not match prefix fallback when include_prefix_fallback == false"
        );

        let environ_matching_token = b"DOLPHIN_SESSION_ID=tok_a\0";
        assert!(environ_matches_session_scoped(environ_matching_token, &info_a, false));
    }

    #[test]
    fn load_all_live_sessions_prunes_dead_files_in_dir_and_legacy() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!(
            "dolphin-game-launcher-test-{}-{nanos}",
            std::process::id()
        ));
        let sessions_dir = root.join("active-sessions");
        let legacy_file = root.join("active-session.json");
        std::fs::create_dir_all(&sessions_dir).unwrap();

        let dead_dir_file = sessions_dir.join("dead_game.json");
        let dead_info = PersistedSessionInfo {
            install_id: "dead_game".to_string(),
            session_token: format!("dead-tok-{nanos}"),
            pgid: Some(u32::MAX - 1),
            wineprefix: root.join("nonexistent-prefix-dead-dir"),
            proton_path: PathBuf::from("/opt/proton"),
            executable: PathBuf::from("/games/dead.exe"),
            tracked_child_exe: None,
        };
        dead_info.save_to_file(&dead_dir_file);

        let dead_legacy_info = PersistedSessionInfo {
            install_id: "dead_legacy".to_string(),
            session_token: format!("dead-legacy-{nanos}"),
            pgid: Some(u32::MAX - 2),
            wineprefix: root.join("nonexistent-prefix-dead-legacy"),
            proton_path: PathBuf::from("/opt/proton"),
            executable: PathBuf::from("/games/legacy.exe"),
            tracked_child_exe: None,
        };
        dead_legacy_info.save_to_file(&legacy_file);

        let live = load_all_live_sessions(&sessions_dir, &legacy_file);
        assert!(live.is_empty());
        assert!(!dead_dir_file.exists(), "dead session in sessions_dir should be removed");
        assert!(!legacy_file.exists(), "dead legacy session file should be removed");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_file_if_token_preserves_newer_session_and_removes_matching_or_corrupt() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let root = std::env::temp_dir().join(format!(
            "dolphin-remove-if-token-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();

        let session_file = root.join("game_a.json");
        let newer = sample_session_info("game_a", "tok_new", "/shared/prefix");
        newer.save_to_file(&session_file);

        // Stale token must NOT remove the newer session file
        PersistedSessionInfo::remove_file_if_token(&session_file, "tok_old");
        assert!(
            session_file.exists(),
            "session file with different token must not be deleted"
        );
        assert_eq!(
            PersistedSessionInfo::load_from_file(&session_file)
                .map(|i| i.session_token),
            Some("tok_new".to_string())
        );

        // Matching token MUST remove the session file
        PersistedSessionInfo::remove_file_if_token(&session_file, "tok_new");
        assert!(
            !session_file.exists(),
            "session file with matching token must be deleted"
        );

        // Corrupt/unparseable session file MUST be cleaned up
        std::fs::write(&session_file, b"{not valid json").unwrap();
        PersistedSessionInfo::remove_file_if_token(&session_file, "tok_any");
        assert!(
            !session_file.exists(),
            "corrupt session file should be removed"
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn is_shared_wine_daemon_cmdline_identifies_wine_daemons_and_excludes_games() {
        // Positive cases: wineserver & Wine system daemons (Unix, Windows, NUL-delimited, preloader)
        for cmd in [
            "wineserver",
            "/opt/dolphin-proton/files/bin/wineserver",
            "/opt/dolphin-proton/files/bin/wineserver\0-p\0",
            "C:\\windows\\system32\\services.exe",
            "c:\\windows\\system32\\winedevice.exe",
            "C:\\windows\\system32\\plugplay.exe",
            "C:\\windows\\system32\\svchost.exe -k LocalServiceNetworkRestricted",
            "C:\\windows\\system32\\lsass.exe",
            "C:\\windows\\system32\\rpcss.exe",
            "C:\\windows\\system32\\explorer.exe /desktop",
            "C:\\windows\\system32\\conhost.exe --unix --width 80",
            "C:\\windows\\system32\\tabtip.exe",
            "/opt/proton/files/bin/wine64-preloader\0C:\\windows\\system32\\services.exe\0",
        ] {
            assert!(
                is_shared_wine_daemon_cmdline(cmd),
                "expected daemon match for cmdline: {cmd:?}"
            );
        }

        // Negative cases: actual games, Proton wrapper, start.exe
        for cmd in [
            "ZenlessZoneZero.exe",
            "Z:\\games\\ZenlessZoneZero\\ZenlessZoneZero.exe",
            "C:\\games\\NTE\\HTGame.exe",
            "NTEGlobalGame.exe",
            "/opt/dolphin-proton/proton waitforexitandrun /games/game.exe",
            "python3\0/opt/dolphin-proton/proton\0waitforexitandrun\0/games/game.exe\0",
            "C:\\windows\\system32\\start.exe /exec /games/HTGame.exe",
            "/opt/wineserver-tools/game.exe",
            "",
        ] {
            assert!(
                !is_shared_wine_daemon_cmdline(cmd),
                "expected non-daemon for cmdline: {cmd:?}"
            );
        }
    }
