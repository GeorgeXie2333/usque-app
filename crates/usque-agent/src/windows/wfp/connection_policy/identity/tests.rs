use super::*;
use crate::windows::wfp::connection_policy::{fixture, native};

fn synthetic_caller() -> AuthenticatedCaller {
    AuthenticatedCaller {
        process_id: 42,
        user_sid: fixture().image.user_sid.into(),
        executable_path: r"C:\Fixtures\engine.exe".into(),
        process_handle: None,
    }
}

#[test]
fn reject_network_device_aliases_and_non_account_sids_before_open() {
    for path in [
        r"\\server\share\a.exe",
        r"\\?\C:\Tools\a.exe",
        r"\\.\C:\Tools\a.exe",
        r"\Device\HarddiskVolume1\a.exe",
        r"C:\Progra~1\a.exe",
        r"C:\dir\.\a.exe",
        r"C:\dir\..\a.exe",
        r"C:\dir\a.exe:stream.exe",
        r"C:\a.dll",
        "C:\\a\0.exe",
    ] {
        assert!(candidate(path).is_none());
    }
    assert!(candidate(r"C:\Tools\a.exe").is_some());
    for device in [
        r"\Device\Mup\nas",
        r"\??\C:\substitute",
        r"\Device\HarddiskVolume1\dir",
        r"\Device\HarddiskVolume",
    ] {
        assert!(!disk_device(device));
    }
    assert!(disk_device(r"\Device\HarddiskVolume123"));
    for sid in [
        "",
        "SY",
        "S-1-5-18",
        "S-1-5-21-1-2-3",
        "S-1-5-21-1-2-3-4)(A;;GA;;;WD",
    ] {
        assert!(!account_sid(sid));
    }
}

// The file is never loaded or launched. A real SDK identifier for the test
// binary must not match another handle, including another file called .exe.
#[test]
fn app_id_is_checked_against_the_pinned_file() {
    let exe = std::env::current_exe().unwrap();
    let file = open_node(&exe, false).expect("test image handle");
    assert!(is_executable(&file));
    let id = sdk_app_id(&exe, &file).expect("SDK identity for test image");
    assert!(id.starts_with(r"\device\"));
    let copy = tempfile::Builder::new().suffix(".exe").tempfile().unwrap();
    assert!(!is_executable(copy.as_file()));
    assert!(sdk_app_id(&exe, copy.as_file()).is_none());
}

#[test]
fn writable_temp_path_cannot_be_authorized_and_handle_lifetime_is_bounded() {
    use windows_sys::Win32::Storage::FileSystem::DELETE;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.exe");
    std::fs::write(&path, b"synthetic").unwrap();
    let held = open_node(&path, false).unwrap();
    assert!(identity(&held).is_some());
    assert!(OpenOptions::new().write(true).open(&path).is_err());
    assert!(PinnedImage::open(path.to_str().unwrap(), &synthetic_caller()).is_none());
    drop(held);
    assert!(OpenOptions::new().write(true).open(path).is_ok());
    let parent = open_node(dir.path(), true).unwrap();
    let request_delete_access = || {
        OpenOptions::new()
            .access_mode(DELETE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(dir.path())
    };
    assert!(request_delete_access().is_err());
    drop(parent);
    assert!(request_delete_access().is_ok());
}

#[test]
fn policy_matches_only_the_two_observed_virtual_interface_roles() {
    let scope = fixture();
    let mut managed = ManagedInterfaces::primary(scope.primary).unwrap();
    assert!(!interfaces_match(scope, managed, &[12]));
    managed.include(scope.restricted).unwrap();
    assert!(interfaces_match(scope, managed, &[12]));
    let mut reversed = ManagedInterfaces::primary(scope.restricted).unwrap();
    reversed.include(scope.primary).unwrap();
    assert!(!interfaces_match(scope, reversed, &[12]));
    for invalid in [&[][..], &[0], &[scope.restricted], &[scope.primary, 12]] {
        assert!(!interfaces_match(scope, managed, invalid));
    }
}

#[test]
#[ignore = "requires an accessible fixed system volume and restrictive ACLs on the full where.exe path"]
fn single_image_plan_rechecks_the_held_scope_and_interfaces() {
    // Use an OS-supplied command-line utility as a read-only file fixture.
    // It is never executed. Unusual volume and ACL layouts fail closed.
    let system = std::env::var("SystemRoot").unwrap();
    let path = format!(r"{system}\System32\where.exe");
    let owner = synthetic_caller();
    let pinned = PinnedImage::open(&path, &owner).expect("protected Windows image");
    assert!(pinned.recheck(&owner.user_sid).is_some());
    assert!(pinned.recheck("S-1-5-21-1-2-3-1002").is_none());
    let mut scope = Scope {
        image: pinned.image(),
        ..fixture()
    };
    let mut managed = ManagedInterfaces::primary(scope.primary).unwrap();
    assert!(pinned.plan(scope, managed, &[12]).is_none());
    managed.include(scope.restricted).unwrap();
    let plan = pinned
        .plan(scope, managed, &[12])
        .expect("authenticated image and distinct interfaces");
    assert!(plan.scope.image == pinned.image());
    native::check_selections(&plan);
    scope.image.user_sid = "S-1-5-21-1-2-3-1002";
    assert!(pinned.plan(scope, managed, &[12]).is_none());
    scope.image = pinned.image();
    scope.image.file_id += 1;
    assert!(pinned.plan(scope, managed, &[12]).is_none());
}
