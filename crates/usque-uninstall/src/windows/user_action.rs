//! Deferred, impersonated MSI actions. Neither MSI properties nor a
//! different administrator's environment select an executable or data root.
use super::{
    PRODUCT_KEY, ProcessHandle, UninstallError, lock_executable, open_machine_key,
    read_registry_string, verify_same_signer, wide,
};
use std::{
    ffi::OsString,
    mem::size_of_val,
    os::windows::{ffi::OsStringExt, process::CommandExt},
    path::PathBuf,
    process::{Command, Stdio},
    ptr,
};
use windows_sys::{
    Win32::{
        Foundation::LocalFree,
        Security::{
            Authorization::ConvertStringSidToSidW, EqualSid, GetTokenInformation, TOKEN_QUERY,
            TOKEN_USER, TokenUser,
        },
        System::{
            Com::CoTaskMemFree,
            Threading::{CREATE_NO_WINDOW, GetCurrentProcess, OpenProcessToken},
        },
        UI::Shell::{
            FOLDERID_LocalAppData, FOLDERID_RoamingAppData, KF_FLAG_DONT_VERIFY,
            SHGetKnownFolderPath,
        },
    },
    core::GUID,
};

fn refused() -> UninstallError {
    UninstallError::Detail("could not verify current-user maintenance context".into())
}

unsafe extern "C" {
    fn UsqueDesktopUser() -> i32;
    fn UsqueOpenDesktopConfirmation(helper: *const u16) -> i32;
}

pub(super) fn hand_off_if_needed(already_delegated: bool) -> Result<bool, UninstallError> {
    // SAFETY: compares the current process and the current desktop's shell.
    match unsafe { UsqueDesktopUser() } {
        0 => return Ok(false),
        1 if !already_delegated => {}
        _ => return Err(refused()),
    }
    let (_, current) = installed_location()?;
    let _lock = lock_executable(&current)?;
    usque_platform::windows_authenticode::verify_authenticode(&current).map_err(|_| refused())?;
    let path = wide(current.to_str().ok_or_else(refused)?);
    // SAFETY: the signed installed helper is locked. The COM call copies
    // the terminated path and only ever forwards --desktop-confirmation.
    if unsafe { UsqueOpenDesktopConfirmation(path.as_ptr()) } != 0 {
        return Err(refused());
    }
    Ok(true)
}

fn matches_user_token(owner: &str) -> Result<bool, UninstallError> {
    // Local/domain accounts and Microsoft Entra users only. Never operate on
    // a system/service profile, even if an MSI property names that account.
    if !(owner.starts_with("S-1-5-21-") || owner.starts_with("S-1-12-1-")) {
        return Err(refused());
    }
    let mut raw = ptr::null_mut();
    // SAFETY: the pseudo-handle is borrowed and raw is a writable out pointer.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) } == 0 {
        return Err(refused());
    }
    let token = ProcessHandle(raw);
    let mut user = [0usize; 64];
    let mut needed = 0;
    // SAFETY: this aligned buffer can hold TOKEN_USER plus a maximum-size SID.
    // The API fails if it cannot fit the complete result.
    if unsafe {
        GetTokenInformation(
            token.0,
            TokenUser,
            user.as_mut_ptr().cast(),
            size_of_val(&user) as u32,
            &mut needed,
        )
    } == 0
    {
        return Err(refused());
    }
    let mut expected = ptr::null_mut();
    // SAFETY: owner is supplied as a nul-terminated string, expected is writable.
    if unsafe { ConvertStringSidToSidW(wide(owner).as_ptr(), &mut expected) } == 0 {
        return Err(refused());
    }
    // SAFETY: the actual SID is in the live token buffer. The converted
    // expected SID is released once immediately after the comparison.
    let matched = unsafe {
        let actual = &*user.as_ptr().cast::<TOKEN_USER>();
        let matched = EqualSid(expected, actual.User.Sid);
        LocalFree(expected);
        matched != 0
    };
    Ok(matched)
}

fn known_folder(folder: &GUID) -> Result<PathBuf, UninstallError> {
    let mut raw = ptr::null_mut();
    // SAFETY: null selects the verified current user. No other account's
    // impersonation or profile handle is requested. The result is COM-owned.
    let hr = unsafe {
        SHGetKnownFolderPath(
            folder,
            KF_FLAG_DONT_VERIFY as u32,
            ptr::null_mut(),
            &mut raw,
        )
    };
    if raw.is_null() {
        return Err(refused());
    }
    // SAFETY: SHGetKnownFolderPath returns a terminated allocation on success.
    // Free any returned pointer on both success and failure.
    let path = unsafe {
        let path = (hr >= 0).then(|| {
            let mut length = 0;
            while *raw.add(length) != 0 {
                length += 1;
            }
            PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, length)))
        });
        CoTaskMemFree(raw.cast());
        path
    };
    path.filter(|p| p.is_absolute()).ok_or_else(refused)
}

fn registered_root() -> Result<PathBuf, UninstallError> {
    let key = open_machine_key(PRODUCT_KEY)?.ok_or_else(refused)?;
    read_registry_string(&key, Some("InstallLocation"))?
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or_else(refused)
}

fn installed_location() -> Result<(PathBuf, PathBuf), UninstallError> {
    let root = registered_root()?;
    let current = std::env::current_exe().map_err(|_| refused())?;
    let installed = root.join(crate::HELPER_FILE_NAME);
    if current.canonicalize().map_err(|_| refused())?
        != installed.canonicalize().map_err(|_| refused())?
    {
        return Err(refused());
    }
    Ok((root, current))
}

pub(crate) fn run_user_action(
    owner: &str,
    purge: bool,
    transaction: Option<&str>,
) -> Result<i32, UninstallError> {
    let (root, current) = installed_location()?;
    if !matches_user_token(owner)? {
        // An approval token must never perform another user's work. An
        // absent or unverified client fails the action instead.
        return super::user_relay::request(owner, transaction.ok_or_else(refused)?, purge);
    }
    run_sibling(root, current, purge)
}

pub(super) fn run_staged_action(product: &str, purge: bool) -> Result<i32, UninstallError> {
    let current = std::env::current_exe().map_err(|_| refused())?;
    if !super::is_staged_helper(&current, &std::env::temp_dir())
        || super::read_installed_product_code()? != product
    {
        return Err(refused());
    }
    run_sibling(registered_root()?, current, purge)
}

fn run_sibling(root: PathBuf, current: PathBuf, purge: bool) -> Result<i32, UninstallError> {
    let child = root.join(if purge {
        "usque-engine.exe"
    } else {
        "usque.exe"
    });
    let _lock = lock_executable(&child)?;
    verify_same_signer(&current, &child).map_err(|_| refused())?;
    let mut command = Command::new(&child);
    if purge {
        let local = known_folder(&FOLDERID_LocalAppData)?;
        let roaming = known_folder(&FOLDERID_RoamingAppData)?;
        command
            .env("LOCALAPPDATA", &local)
            .env("APPDATA", &roaming)
            .arg("--config")
            .arg(local.join(r"Usque\config.json"))
            .arg("--purge-user-data")
            .arg("--preferences-directory")
            .arg(roaming.join(r"io.github.georgexie2333\Usque"));
    } else {
        command.arg("--remove-startup");
    }
    // No shell, token substitution, or detached cleanup. MSI must not
    // remove the installed siblings until their work has actually finished.
    let status = command
        .current_dir(&root)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| refused())?;
    Ok(status.code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_user_folders_are_resolved_without_an_msi_path() {
        let local = known_folder(&FOLDERID_LocalAppData).unwrap();
        let roaming = known_folder(&FOLDERID_RoamingAppData).unwrap();
        assert!(local.is_absolute() && roaming.is_absolute());
    }

    #[test]
    fn a_service_or_different_user_cannot_select_another_profile() {
        for owner in [
            "S-1-5-18",
            "S-1-5-19",
            "S-1-5-20",
            "S-1-5-21-0-0-0-0",
            "S-1-12-1-0-0-0-0",
        ] {
            assert!(!matches_user_token(owner).unwrap_or(false));
        }
    }
}
