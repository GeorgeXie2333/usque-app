//! The installed hook runs in its own test process: a panic hook is global.
#![cfg(any(windows, target_os = "linux", target_os = "macos"))]

use usque_agent::panic_record::{PANIC_RECORD_NAME, install};

#[test]
fn installed_hook_records_the_location_but_never_the_message() {
    let directory = tempfile::tempdir().unwrap();
    install(directory.path().to_path_buf());

    let secret = "198.51.100.7 C:\\Users\\someone\\private";
    let joined = std::thread::Builder::new()
        .name("panic-fixture".into())
        .spawn(move || panic!("{secret}"))
        .unwrap()
        .join();
    assert!(joined.is_err(), "unwinding test builds report the panic");

    let text = std::fs::read_to_string(directory.path().join(PANIC_RECORD_NAME)).unwrap();
    assert!(!text.contains("198.51.100.7") && !text.contains("someone"));
    let lines = text.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 1);
    let record: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(
        record["source"],
        "crates/usque-agent/tests/panic_record_hook.rs"
    );
    assert_eq!(record["thread"], "panic-fixture");
}
