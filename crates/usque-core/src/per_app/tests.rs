use super::*;

#[test]
fn review208_include_path_with_current_dir_segment() {
    let draft = PerAppProxySettings {
        mode: PerAppMode::Include,
        included_apps: vec![r"C:\Tools\.\a.exe".into()],
        excluded_apps: vec![],
    };
    assert_eq!(
        draft.normalized_for(PerAppPathStyle::Windows),
        Err(PerAppError::InvalidPath)
    );
}

#[test]
fn windows_paths_are_local_and_unambiguous() {
    let style = PerAppPathStyle::Windows;
    let draft = PerAppProxySettings {
        mode: PerAppMode::Exclude,
        included_apps: vec![],
        excluded_apps: vec![
            r"\\?\c:/Program Files/Browser/app.exe".into(),
            r"C:\Program Files\Browser\app.exe".into(),
        ],
    };
    assert_eq!(
        draft.normalized_for(style).unwrap().excluded_apps,
        [r"C:\Program Files\Browser\app.exe"]
    );
    assert_eq!(
        normalize_app_path(r"c:\工具\浏览器.EXE", style).unwrap(),
        r"C:\工具\浏览器.EXE"
    );
    for path in [
        r"C:app.exe",
        r"C:\",
        r"C:\Tools\\app.exe",
        r"C:\Tools\..\app.exe",
        r"\\server\share\app.exe",
        r"\\?\UNC\host\share\app.exe",
        r"\\.\C:\app.exe",
        r"C:\Tools\app.exe:stream.exe",
        r"C:\Tools.\app.exe",
        r"C:\Tools \app.exe",
        r"C:\Tools\app.lnk",
        r"C:\Tools\*.exe",
        r"C:\Tools\NUL.exe",
        r"C:\Aux \app.exe",
        r"C:\COM¹\app.exe",
        r"C:\Tools\.exe",
        r"C:\工具\路径",
        "C:\\Tools\\app.exe\n",
    ] {
        assert_eq!(
            normalize_app_path(path, style),
            Err(PerAppError::InvalidPath),
            "{path}"
        );
    }
}

#[test]
fn posix_paths_require_absolute_distinct_segments_and_utf8_budgets() {
    for style in [PerAppPathStyle::Posix, PerAppPathStyle::Macos] {
        for path in [
            "app",
            "",
            "/",
            "/usr//bin/app",
            "/usr/./app",
            "/usr/../bin/app",
            "/bin/app/",
            "//server/tool",
            " /app",
            "/app ",
            "/a\0b",
            "/app\u{85}name",
        ] {
            assert_eq!(
                normalize_app_path(path, style),
                Err(PerAppError::InvalidPath)
            );
        }
        let path = "/Applications/Browser.app";
        assert_eq!(normalize_app_path(path, style).unwrap(), path);
        let max = format!("/{}", "字".repeat((MAX_PER_APP_PATH_BYTES - 1) / 3));
        assert_eq!(max.len(), MAX_PER_APP_PATH_BYTES);
        assert_eq!(normalize_app_path(&max, style).unwrap(), max);
        assert_eq!(
            normalize_app_path(&(max + "a"), style),
            Err(PerAppError::InvalidPath)
        );
    }
}

#[test]
fn both_lists_are_bounded_even_when_off_and_only_the_active_list_must_be_nonempty() {
    let style = PerAppPathStyle::Posix;
    let mut draft = PerAppProxySettings {
        mode: PerAppMode::Off,
        included_apps: (0..MAX_PER_APP_ENTRIES)
            .map(|n| format!("/app{n}"))
            .collect(),
        excluded_apps: vec!["/tool".into(); MAX_PER_APP_ENTRIES],
    };
    let normalized = draft.normalized_for(style).unwrap();
    assert_eq!(normalized.included_apps.len(), MAX_PER_APP_ENTRIES);
    assert_eq!(normalized.excluded_apps, ["/tool"]);
    assert_eq!(normalized.normalized_for(style).unwrap(), normalized);
    draft.excluded_apps.push("/tool".into());
    assert_eq!(
        draft.normalized_for(style),
        Err(PerAppError::TooManyEntries)
    );
    draft.excluded_apps.clear();
    draft.mode = PerAppMode::Exclude;
    assert_eq!(
        draft.normalized_for(style),
        Err(PerAppError::EmptyActiveList)
    );
    draft.included_apps.clear();
    draft.mode = PerAppMode::Include;
    assert_eq!(
        draft.normalized_for(style),
        Err(PerAppError::EmptyActiveList)
    );
}

#[test]
fn both_lists_share_one_encoded_budget_including_escape_characters() {
    let style = PerAppPathStyle::Posix;
    let paths = (0..40)
        .map(|n| format!("/{n}{}", "x".repeat(3400)))
        .collect::<Vec<_>>();
    let mut settings = PerAppProxySettings {
        mode: PerAppMode::Include,
        included_apps: paths.clone(),
        excluded_apps: paths,
    };
    assert_eq!(settings.normalized_for(style), Err(PerAppError::TooLarge));
    settings.excluded_apps.clear();
    assert!(settings.normalized_for(style).is_ok());
    settings.included_apps = (0..40)
        .map(|n| format!("/{n}{}", "\"".repeat(3400)))
        .collect();
    assert_eq!(settings.normalized_for(style), Err(PerAppError::TooLarge));
}
