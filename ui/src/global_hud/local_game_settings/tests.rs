    use super::*;

    fn installed(folder_name: &str, version: Option<&str>) -> dolphin_domain::InstalledProtonInfo {
        dolphin_domain::InstalledProtonInfo {
            folder_name: folder_name.to_string(),
            variant: Some(ProtonVariant::Ge),
            version: version.map(str::to_string),
            path: format!("/tmp/{folder_name}"),
            size_bytes: 0,
        }
    }

    #[test]
    fn find_matching_installed_proton_requires_exact_case_insensitive_match() {
        let status = dolphin_domain::LocalRuntimeStatus {
            installed_protons: vec![
                installed("GE-Proton10-10", None),
                installed("GE-Proton9-25", Some("GE-Proton9-25")),
                installed("  CachyOS-Custom  ", Some("  v10.0  ")),
            ],
            ..Default::default()
        };

        assert!(
            find_matching_installed_proton(&status, "GE-Proton10-1", "GE-Proton10-1").is_none(),
            "GE-Proton10-1 must not match installed GE-Proton10-10"
        );
        assert!(
            find_matching_installed_proton(&status, "GE-Proton9-2", "GE-Proton9-2").is_none(),
            "GE-Proton9-2 must not match installed GE-Proton9-25"
        );
        assert!(
            find_matching_installed_proton(&status, "", "").is_none(),
            "empty tag/display must not match"
        );

        assert_eq!(
            find_matching_installed_proton(&status, "GE-Proton10-10", "GE-Proton10-10")
                .map(|p| p.folder_name.as_str()),
            Some("GE-Proton10-10")
        );
        assert_eq!(
            find_matching_installed_proton(&status, "ge-proton9-25", "other")
                .map(|p| p.folder_name.as_str()),
            Some("GE-Proton9-25")
        );
        assert_eq!(
            find_matching_installed_proton(&status, "other", "ge-proton10-10")
                .map(|p| p.folder_name.as_str()),
            Some("GE-Proton10-10")
        );
        assert_eq!(
            find_matching_installed_proton(&status, " V10.0 ", "")
                .map(|p| p.folder_name.as_str()),
            Some("  CachyOS-Custom  ")
        );
    }
