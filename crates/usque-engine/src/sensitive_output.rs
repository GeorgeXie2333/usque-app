use std::io::{self, Write};
use std::path::Path;

use zeroize::Zeroizing;

#[cfg(windows)]
mod windows_clipboard;

/// Writes `secret` to `destination` through a private temporary file in the
/// same directory, then renames it into place. A reader sees either the old
/// file or the complete new one, never a partial write. An existing file is
/// replaced: the native save dialog already asked before choosing it. The
/// rename replaces a symbolic link itself rather than writing through it, and
/// the temporary file's owner-only Unix mode moves with it.
pub(crate) fn export_secret_atomic(
    destination: &Path,
    secret: &Zeroizing<String>,
) -> Result<(), io::Error> {
    let parent = destination.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "export destination has no parent",
        )
    })?;
    let mut temporary = tempfile::Builder::new()
        .prefix(".usque-secret-")
        .tempfile_in(parent)?;
    temporary.write_all(secret.as_bytes())?;
    temporary.flush()?;
    temporary.as_file().sync_all()?;
    temporary
        .persist(destination)
        .map_err(|error| error.error)?;
    Ok(())
}

#[cfg(windows)]
pub(crate) fn copy_sensitive_text(value: &[u8]) -> Result<(), io::Error> {
    windows_clipboard::copy(value)
}

#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) fn copy_sensitive_text(_value: &[u8]) -> Result<(), io::Error> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "native clipboard integration is unavailable on this platform",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_replaces_an_existing_file_atomically() {
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("config.json");
        export_secret_atomic(&destination, &Zeroizing::new("first".to_owned())).unwrap();
        assert_eq!(std::fs::read_to_string(&destination).unwrap(), "first");

        export_secret_atomic(&destination, &Zeroizing::new("second".to_owned())).unwrap();

        assert_eq!(std::fs::read_to_string(&destination).unwrap(), "second");
        let leftovers: Vec<_> = std::fs::read_dir(directory.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(leftovers, vec![std::ffi::OsString::from("config.json")]);
    }

    #[test]
    fn a_missing_directory_fails_without_creating_it() {
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("missing").join("config.json");
        let secret = Zeroizing::new("secret".to_owned());
        assert_eq!(
            export_secret_atomic(&destination, &secret)
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );
        assert!(!directory.path().join("missing").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_replaced_file_is_owner_only_and_a_link_is_replaced_not_followed() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("config.json");
        std::fs::write(&destination, "old").unwrap();
        std::fs::set_permissions(&destination, std::fs::Permissions::from_mode(0o644)).unwrap();
        export_secret_atomic(&destination, &Zeroizing::new("secret".to_owned())).unwrap();
        let mode = std::fs::metadata(&destination)
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);

        let target = directory.path().join("elsewhere.json");
        std::fs::write(&target, "untouched").unwrap();
        let link = directory.path().join("link.json");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        export_secret_atomic(&link, &Zeroizing::new("secret".to_owned())).unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "untouched");
        assert!(
            !std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "secret");
    }
}
