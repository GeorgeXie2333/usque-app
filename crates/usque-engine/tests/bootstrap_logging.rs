//! Invalid configuration exits before IPC, networking or platform initialization.

use std::{path::Path, process::Command};

fn config_command(config: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_usque-engine"));
    command.arg("--config").arg(config);
    // The user's RUST_LOG may legitimately suppress INFO shutdown boundaries.
    command.env("RUST_LOG", "info");
    // Cargo's MSVC test binaries find development DLLs beside the test harness.
    // Give this harmless child the same search directory, without changing the
    // parent process or any system environment setting.
    let mut paths =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>();
    paths.push(
        std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .to_path_buf(),
    );
    command.env("PATH", std::env::join_paths(paths).unwrap());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    command
}

#[test]
fn invalid_bootstrap_configuration_has_a_bounded_local_cause() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("config.json");
    std::fs::write(&config, b"{invalid-json").unwrap();
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let output = config_command(&config).output().unwrap();
    assert!(!output.status.success());
    assert!(!directory.path().join("logs").exists());
    let log = std::fs::read_to_string(
        directory
            .path()
            .join("config.json.usque-data/logs/engine.jsonl"),
    )
    .unwrap();
    assert!(log.contains("ENGINE_CONFIGURATION_LOAD_FAILED"));
    assert!(log.contains("ENGINE_RUNTIME_WAIT_STARTED"));
    assert!(log.contains("ENGINE_RUNTIME_WAIT_FINISHED"));
    assert!(!log.contains("invalid-json"));
}

#[test]
fn validate_only_preserves_the_config_and_backup_even_when_migration_would_run() {
    let directory = tempfile::tempdir().unwrap();
    let config = directory.path().join("custom.json");
    let backup = directory.path().join("custom.json.bak");
    let validate = || {
        config_command(&config)
            .arg("--validate-only")
            .output()
            .unwrap()
            .status
            .success()
    };
    assert!(validate());
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 0);
    let legacy = |schema_version| {
        serde_json::to_vec(&usque_core::AppConfig {
            schema_version,
            ..Default::default()
        })
        .unwrap()
    };
    std::fs::write(&backup, b"keep").unwrap();
    for (input, valid) in [
        (b"{invalid-json".to_vec(), false),
        (b"{}".to_vec(), false),
        (br#"{"schema_version":1}"#.to_vec(), false),
        (legacy(19), true),
        (legacy(29), true),
        (legacy(u32::MAX), false),
    ] {
        std::fs::write(&config, &input).unwrap();
        assert_eq!(validate(), valid);
        assert_eq!(std::fs::read(&config).unwrap(), input);
        assert_eq!(std::fs::read(&backup).unwrap(), b"keep");
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 2);
    }
}
