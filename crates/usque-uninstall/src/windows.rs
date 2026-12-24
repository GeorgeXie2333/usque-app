use crate::{BundleCleanup, BundleSkipReason, UninstallError, UninstallRequest};
use std::{
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::Command,
    ptr,
};
use usque_platform::windows_authenticode::verify_same_signer;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_INVALID_PARAMETER, ERROR_PATH_NOT_FOUND,
    ERROR_SUCCESS, ERROR_SUCCESS_REBOOT_INITIATED, ERROR_SUCCESS_REBOOT_REQUIRED, GetLastError,
    HANDLE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, FILE_SHARE_READ};
use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, REG_SZ, RegCloseKey,
    RegDeleteKeyW, RegDeleteTreeW, RegOpenKeyExW, RegQueryInfoKeyW, RegQueryValueExW,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, MB_ICONERROR, MB_OK, MessageBoxW,
};
mod accessibility;
mod msi;
mod restart;
mod ui;
mod user_action;
mod user_relay;
pub(crate) use user_action::run_user_action;
const PRODUCT_KEY: &str = r"Software\Usque";
const PRODUCT_VALUE: &str = "ProductCode";
const BUNDLE_PROVIDER_KEYS: [&str; 2] = ["Usque.Windows.x64-v2", "Usque.Windows.arm64"];
const DEPENDENCY_KEY_PREFIX: &str = r"Software\Classes\Installer\Dependencies";
const BUNDLE_UNINSTALL_KEY_PREFIX: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
const BUNDLE_PROVIDER_VALUE: &str = "BundleProviderKey";
const BUNDLE_CACHE_PATH_VALUE: &str = "BundleCachePath";
const PARENT_EXIT_TIMEOUT_MS: u32 = 60_000;
/// Current-user window geometry written by the Flutter runner.
const WINDOW_PLACEMENT_KEY: &str = r"Software\io.github.georgexie2333\Usque";
const SETTINGS_COMPANY_KEY: &str = r"Software\io.github.georgexie2333";
/// Leave fresh copies alone so a concurrent hand-off is never disturbed.
const STALE_COPY_AGE: std::time::Duration = std::time::Duration::from_secs(10 * 60);
struct RegistryKey(HKEY);

impl Drop for RegistryKey {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: this wrapper owns the key returned by RegOpenKeyExW.
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
}

struct ProcessHandle(HANDLE);

impl Drop for ProcessHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: this wrapper owns the process handle returned by Win32.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

pub(crate) fn attach_parent_console() {
    // SAFETY: AttachConsole only associates this process with an existing
    // parent console; failure means there is no console to attach.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

pub(crate) fn show_error_message(_error: &UninstallError) {
    // Pre-window failures can contain ProductCodes, filesystem paths, or raw
    // signature/registry details. Keep those out of the graphical prompt.
    let locale = crate::l10n::setup_locale(&ui_locale_name());
    let text = wide(&format!(
        "{}\r\n\r\n{}",
        crate::l10n::setup_text(locale, "uninstall_launch_failed"),
        crate::l10n::setup_text(locale, "error_source_hint")
    ));
    let caption = wide("Usque");
    // SAFETY: both buffers are null-terminated wide strings that outlive the call.
    unsafe {
        MessageBoxW(
            ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

pub(crate) fn read_installed_product_code() -> Result<String, UninstallError> {
    let key = open_machine_key(PRODUCT_KEY)?.ok_or(UninstallError::MissingProductCode)?;
    let product_code = read_registry_string(&key, Some(PRODUCT_VALUE))?
        .filter(|value| !value.is_empty())
        .ok_or(UninstallError::MissingProductCode)?;
    crate::normalize_product_code(&product_code)
}

pub(crate) fn run_interactive(
    product_code: Option<String>,
    wait_for_pid: Option<u32>,
    origin: Option<(i32, i32)>,
    desktop_confirmation: bool,
) -> Result<i32, UninstallError> {
    if user_action::hand_off_if_needed(desktop_confirmation)? {
        return Ok(0);
    }
    if let Some(parent_pid) = wait_for_pid {
        wait_for_process(parent_pid)?;
    }
    if let Some(code) = relaunch_from_temp_if_needed(product_code.as_deref(), origin)? {
        return Ok(code);
    }
    if let Ok(current) = std::env::current_exe() {
        sweep_stale_temp_copies(&current);
    }
    let product_code = crate::resolve_product_code(product_code, read_installed_product_code)?;
    ui::run(Some(product_code), None, None, None, origin)
}

pub(crate) fn run_preview(
    scenario: crate::state::Preview,
    locale: Option<&str>,
    theme: Option<crate::state::PreviewTheme>,
    origin: Option<(i32, i32)>,
) -> Result<i32, UninstallError> {
    // Deliberately bypass every installed-product and staging operation.
    ui::run(None, Some(scenario), locale, theme, origin)
}

pub(crate) fn run_quiet(
    product_code: Option<String>,
    remove_user_data: bool,
    wait_for_pid: Option<u32>,
) -> Result<i32, UninstallError> {
    // The registered quiet launcher lives in a system PowerShell process. It
    // stages and verifies this copy, lets the installed helper exit, then waits
    // for this worker's real exit code. Never detach a quiet caller or keep the
    // installed image mapped while Windows Installer tries to remove it.
    let current = std::env::current_exe().map_err(|error| {
        UninstallError::Detail(format!("failed to locate this helper: {error}"))
    })?;
    if !is_staged_helper(&current, &std::env::temp_dir()) {
        return Err(UninstallError::InvalidExecutionContext);
    }
    if let Some(parent_pid) = wait_for_pid {
        wait_for_process(parent_pid)?;
    }
    sweep_stale_temp_copies(&current);
    let product_code = crate::resolve_product_code(product_code, read_installed_product_code)?;
    execute_uninstall(
        UninstallRequest {
            product_code,
            remove_user_data,
        },
        true,
    )
}

pub(crate) fn prepare_quiet_copy(pid: u32, verify_only: bool) -> Result<i32, UninstallError> {
    let current = std::env::current_exe().map_err(|error| {
        UninstallError::Detail(format!("failed to locate this helper: {error}"))
    })?;
    let destination = crate::temp_relaunch_path(&std::env::temp_dir(), pid);
    if verify_only {
        // The launcher holds a deny-write/deny-delete handle through this
        // verification and worker execution, closing the stage-to-launch race.
        verify_same_signer(&current, &destination).map_err(|error| {
            UninstallError::Detail(format!(
                "quiet uninstall helper verification failed: {error}"
            ))
        })?;
        return Ok(0);
    }
    copy_to_new_directory(&current, &destination)?;
    if let Err(error) = verify_same_signer(&current, &destination) {
        let _ = std::fs::remove_file(&destination);
        if let Some(directory) = destination.parent() {
            let _ = std::fs::remove_dir(directory);
        }
        return Err(UninstallError::Detail(format!(
            "quiet uninstall helper verification failed: {error}"
        )));
    }
    Ok(0)
}

fn copy_to_new_directory(current: &Path, destination: &Path) -> Result<(), UninstallError> {
    let directory = destination
        .parent()
        .ok_or(UninstallError::InvalidExecutionContext)?;
    // Refuse an existing directory rather than trusting a stale or precreated
    // PID path. Only remove files that this staging operation created.
    std::fs::create_dir(directory).map_err(|error| {
        UninstallError::Detail(format!(
            "failed to create the temporary helper directory: {error}"
        ))
    })?;
    let mut target = match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(destination)
    {
        Ok(target) => target,
        Err(error) => {
            let _ = std::fs::remove_dir(directory);
            return Err(UninstallError::Detail(format!(
                "failed to create the temporary helper: {error}"
            )));
        }
    };
    let result =
        std::fs::File::open(current).and_then(|mut source| std::io::copy(&mut source, &mut target));
    drop(target);
    if let Err(error) = result {
        // A partially copied helper is never executed. Do not recursively
        // remove a directory that could contain a file we did not create.
        let _ = std::fs::remove_file(destination);
        let _ = std::fs::remove_dir(directory);
        return Err(UninstallError::Detail(format!(
            "failed to stage the temporary helper: {error}"
        )));
    }
    Ok(())
}

fn execute_uninstall(request: UninstallRequest, quiet: bool) -> Result<i32, UninstallError> {
    let current = std::env::current_exe().map_err(|error| {
        UninstallError::Detail(format!("failed to locate this helper: {error}"))
    })?;
    if !is_staged_helper(&current, &std::env::temp_dir()) {
        return Err(UninstallError::InvalidExecutionContext);
    }
    let bundle = resolve_registered_bundle(&current);
    let msi_code = run_msiexec(&request, quiet)?;
    if !successful_installer_exit(msi_code) {
        return Ok(msi_code);
    }
    remove_window_placement();

    // An unresolved registration is hidden and inert; never fail automation
    // after the product itself was removed.
    let bundle_code = match bundle {
        BundleCleanup::Ready(bundle) => run_bundle_cleanup(&bundle)?,
        BundleCleanup::NotRegistered | BundleCleanup::Skipped(_) => 0,
    };
    if !successful_installer_exit(bundle_code) {
        return Err(UninstallError::Detail(format!(
            "the hidden installer bundle cleanup failed with exit code {bundle_code}"
        )));
    }

    Ok(combine_success_codes(msi_code, bundle_code))
}

fn open_machine_key(path: &str) -> Result<Option<RegistryKey>, UninstallError> {
    let mut key = ptr::null_mut();
    let subkey = wide(path);
    // SAFETY: subkey is null-terminated and key points to a writable HKEY slot.
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            0,
            KEY_READ | KEY_WOW64_64KEY,
            &mut key,
        )
    };
    if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
        return Ok(None);
    }
    if status != ERROR_SUCCESS {
        return Err(UninstallError::Detail(format!(
            "failed to open HKLM\\{path} ({status})"
        )));
    }
    Ok(Some(RegistryKey(key)))
}

fn read_registry_string(
    key: &RegistryKey,
    name: Option<&str>,
) -> Result<Option<String>, UninstallError> {
    let name = name.map(wide);
    let name_pointer = name.as_ref().map_or(ptr::null(), |value| value.as_ptr());
    let mut data_type = 0_u32;
    let mut byte_len = 0_u32;
    // SAFETY: name_pointer is null for the default value or points to a live,
    // null-terminated buffer. The size query may pass a null data pointer.
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            name_pointer,
            ptr::null_mut(),
            &mut data_type,
            ptr::null_mut(),
            &mut byte_len,
        )
    };
    if status == ERROR_FILE_NOT_FOUND || status == ERROR_PATH_NOT_FOUND {
        return Ok(None);
    }
    if status != ERROR_SUCCESS {
        return Err(UninstallError::Detail(format!(
            "failed to query registry string ({status})"
        )));
    }
    if data_type != REG_SZ || byte_len < 2 || !byte_len.is_multiple_of(2) {
        return Err(UninstallError::Detail(format!(
            "registry value is not a valid nonempty string (type {data_type}, size {byte_len})"
        )));
    }
    let unit_count = (byte_len as usize).div_ceil(2);
    let mut buffer = vec![0_u16; unit_count];
    let mut actual_len = byte_len;
    // SAFETY: buffer is writable for actual_len bytes reported by the registry.
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            name_pointer,
            ptr::null_mut(),
            &mut data_type,
            buffer.as_mut_ptr().cast(),
            &mut actual_len,
        )
    };
    if status != ERROR_SUCCESS {
        return Err(UninstallError::Detail(format!(
            "failed to read registry string ({status})"
        )));
    }
    if actual_len > byte_len || actual_len < 2 || !actual_len.is_multiple_of(2) {
        return Err(UninstallError::Detail(
            "registry string changed to an invalid size while it was read".to_owned(),
        ));
    }
    let units = actual_len as usize / 2;
    let wide = &buffer[..units];
    if wide.last() != Some(&0) || wide[..wide.len() - 1].contains(&0) {
        return Err(UninstallError::Detail(
            "registry string has invalid null termination".to_owned(),
        ));
    }
    let text = String::from_utf16(&wide[..wide.len() - 1])
        .map_err(|_| UninstallError::Detail("registry string is not valid UTF-16".to_owned()))?;
    Ok(Some(text))
}

// Windows PowerShell can expand an 8.3 TEMP alias before starting the
// worker. Resolve both existing objects through the filesystem. Only the
// immediate, non-redirected staging directory and exact image are valid.
fn is_staged_helper(current: &Path, temp: &Path) -> bool {
    let Some(directory) = current.parent() else {
        return false;
    };
    for path in [directory, current] {
        let Ok(metadata) = path.symlink_metadata() else {
            return false;
        };
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return false;
        }
    }
    let (Ok(root), Ok(image)) = (temp.canonicalize(), current.canonicalize()) else {
        return false;
    };
    image.is_file() && crate::is_temp_relaunch_path(&image, &root)
}

fn relaunch_from_temp_if_needed(
    product_code: Option<&str>,
    origin: Option<(i32, i32)>,
) -> Result<Option<i32>, UninstallError> {
    let current = std::env::current_exe().map_err(|error| {
        UninstallError::Detail(format!("failed to locate this helper: {error}"))
    })?;
    let temp = std::env::temp_dir();
    if is_staged_helper(&current, &temp) {
        return Ok(None);
    }
    let destination = crate::temp_relaunch_path(&temp, std::process::id());
    copy_to_new_directory(&current, &destination)?;
    let executable_lock = lock_executable(&destination)?;
    verify_same_signer(&current, &destination).map_err(|error| {
        UninstallError::Detail(format!(
            "temporary uninstall helper verification failed: {error}"
        ))
    })?;

    let mut command = Command::new(&destination);
    if let Some(product_code) = product_code {
        command.arg("--product-code").arg(product_code);
    }
    if let Some((x, y)) = origin {
        command.arg(format!("--window-origin={x},{y}"));
    }
    command
        .arg("--wait-for-pid")
        .arg(std::process::id().to_string())
        .spawn()
        .map_err(|error| {
            UninstallError::Detail(format!("failed to start the temporary helper: {error}"))
        })?;
    drop(executable_lock);
    Ok(Some(0))
}

fn wait_for_process(process_id: u32) -> Result<(), UninstallError> {
    // SAFETY: this requests synchronization access only and does not inherit the handle.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, process_id) };
    if handle.is_null() {
        // SAFETY: read immediately after the failed Win32 call above.
        let error = unsafe { GetLastError() };
        if error == ERROR_INVALID_PARAMETER {
            return Ok(());
        }
        return Err(UninstallError::Detail(format!(
            "failed to wait for the installed uninstall helper ({error})"
        )));
    }
    let process = ProcessHandle(handle);
    // SAFETY: process owns a live synchronization handle.
    match unsafe { WaitForSingleObject(process.0, PARENT_EXIT_TIMEOUT_MS) } {
        WAIT_OBJECT_0 => Ok(()),
        WAIT_TIMEOUT => Err(UninstallError::Detail(
            "the installed uninstall helper did not exit within 60 seconds".to_owned(),
        )),
        WAIT_FAILED => Err(last_error(
            "waiting for the installed uninstall helper failed",
        )),
        result => Err(UninstallError::Detail(format!(
            "waiting for the installed uninstall helper returned {result}"
        ))),
    }
}

fn run_msiexec(request: &UninstallRequest, quiet: bool) -> Result<i32, UninstallError> {
    let msiexec = system_msiexec_path()?;
    let status = Command::new(msiexec)
        .args(request.arguments(quiet))
        .status()
        .map_err(|error| {
            UninstallError::Detail(format!("failed to start Windows Installer: {error}"))
        })?;
    status.code().ok_or_else(|| {
        UninstallError::Detail("Windows Installer exited without a status code".to_owned())
    })
}

fn system_msiexec_path() -> Result<PathBuf, UninstallError> {
    let mut buffer = vec![0_u16; 32_768];
    // SAFETY: buffer is writable for exactly the capacity passed to Kernel32.
    let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) };
    if length == 0 || length as usize >= buffer.len() {
        return Err(last_error("failed to locate the Windows system directory"));
    }
    buffer.truncate(length as usize);
    let directory = PathBuf::from(String::from_utf16(&buffer).map_err(|_| {
        UninstallError::Detail("the Windows system directory is not valid UTF-16".to_owned())
    })?);
    let directory = directory.canonicalize().map_err(|error| {
        UninstallError::Detail(format!(
            "failed to resolve the Windows system directory: {error}"
        ))
    })?;
    let msiexec = directory
        .join("msiexec.exe")
        .canonicalize()
        .map_err(|error| {
            UninstallError::Detail(format!("failed to resolve system msiexec.exe: {error}"))
        })?;
    if !msiexec.is_file()
        || msiexec.parent() != Some(directory.as_path())
        || !msiexec
            .file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("msiexec.exe"))
    {
        return Err(UninstallError::Detail(
            "Windows returned an invalid system msiexec path".to_owned(),
        ));
    }
    Ok(msiexec)
}

/// Resolves the hidden Burn registration without ever blocking MSI removal.
/// Only a registration whose cached bundle passes every existing check is
/// executed later; any other state is reported and left to Burn, which skips
/// an uncached related bundle on a later install.
fn resolve_registered_bundle(reference_helper: &Path) -> BundleCleanup {
    let mut ready = Vec::new();
    let mut skipped = None;
    for provider_key in BUNDLE_PROVIDER_KEYS {
        match registered_bundle(reference_helper, provider_key) {
            Ok(None) => {}
            Ok(Some(path)) => ready.push(path),
            Err(reason) => {
                skipped.get_or_insert(reason);
            }
        }
    }
    select_bundle_cleanup(ready, skipped)
}

/// One verified bundle is executed even if another variant's record is
/// unusable; two verified bundles are ambiguous and left to Burn.
fn select_bundle_cleanup(
    mut ready: Vec<PathBuf>,
    skipped: Option<BundleSkipReason>,
) -> BundleCleanup {
    match (ready.len(), skipped) {
        (1, _) => BundleCleanup::Ready(ready.remove(0)),
        (0, None) => BundleCleanup::NotRegistered,
        (0, Some(reason)) => BundleCleanup::Skipped(reason),
        _ => BundleCleanup::Skipped(BundleSkipReason::MultipleBundles),
    }
}

fn registered_bundle(
    reference_helper: &Path,
    provider_key: &str,
) -> Result<Option<PathBuf>, BundleSkipReason> {
    let unreadable = |_| BundleSkipReason::RegistryUnreadable;
    let dependency_path = format!(r"{DEPENDENCY_KEY_PREFIX}\{provider_key}");
    let Some(dependency) = open_machine_key(&dependency_path).map_err(unreadable)? else {
        return Ok(None);
    };
    let bundle_id = read_registry_string(&dependency, None)
        .map_err(unreadable)?
        .filter(|value| !value.is_empty())
        .ok_or(BundleSkipReason::RegistrationMissing)?;
    let bundle_id = crate::normalize_product_code(&bundle_id)
        .map_err(|_| BundleSkipReason::RegistrationMissing)?;
    let registration_path = format!(r"{BUNDLE_UNINSTALL_KEY_PREFIX}\{bundle_id}");
    let registration = open_machine_key(&registration_path)
        .map_err(unreadable)?
        .ok_or(BundleSkipReason::RegistrationMissing)?;
    let registered_provider = read_registry_string(&registration, Some(BUNDLE_PROVIDER_VALUE))
        .map_err(unreadable)?
        .filter(|value| !value.is_empty())
        .ok_or(BundleSkipReason::ProviderMismatch)?;
    if !registered_provider.eq_ignore_ascii_case(provider_key) {
        return Err(BundleSkipReason::ProviderMismatch);
    }
    let cache_path = read_registry_string(&registration, Some(BUNDLE_CACHE_PATH_VALUE))
        .map_err(unreadable)?
        .filter(|value| !value.is_empty())
        .ok_or(BundleSkipReason::CacheUnavailable)?;
    let cache_path = validate_bundle_cache_path(&cache_path, &bundle_id)?;
    verify_same_signer(reference_helper, &cache_path)
        .map_err(|_| BundleSkipReason::SignerMismatch)?;
    Ok(Some(cache_path))
}

fn validate_bundle_cache_path(value: &str, bundle_id: &str) -> Result<PathBuf, BundleSkipReason> {
    let path = PathBuf::from(value);
    if !path.is_absolute() {
        return Err(BundleSkipReason::CachePathMismatch);
    }
    // A missing cache (for example after disk cleanup) cannot be executed.
    let path = path
        .canonicalize()
        .map_err(|_| BundleSkipReason::CacheUnavailable)?;
    let bundle_directory = path.parent().ok_or(BundleSkipReason::CachePathMismatch)?;
    if !path.is_file()
        || !path
            .extension()
            .is_some_and(|extension| extension.to_string_lossy().eq_ignore_ascii_case("exe"))
        || !bundle_directory
            .file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(bundle_id))
    {
        return Err(BundleSkipReason::CachePathMismatch);
    }
    Ok(path)
}

fn run_bundle_cleanup(bundle: &Path) -> Result<i32, UninstallError> {
    let executable_lock = lock_executable(bundle)?;
    let current = std::env::current_exe().map_err(|error| {
        UninstallError::Detail(format!("failed to locate this helper: {error}"))
    })?;
    verify_same_signer(&current, bundle).map_err(|error| {
        UninstallError::Detail(format!("cached installer verification failed: {error}"))
    })?;
    // The hidden Burn engine elevates itself. Let its consent prompt take the
    // foreground instead of flashing in the taskbar behind this window.
    // SAFETY: this call has no pointer arguments.
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }
    let mut child = Command::new(bundle)
        .args(["/uninstall", "/quiet", "/norestart"])
        .spawn()
        .map_err(|error| {
            UninstallError::Detail(format!("failed to start installer bundle cleanup: {error}"))
        })?;
    // CreateProcess has loaded the verified image. Release our extra lock so
    // Burn can remove its cache after exit; the mapped image protects itself.
    drop(executable_lock);
    let status = child.wait().map_err(|error| {
        UninstallError::Detail(format!(
            "failed to wait for installer bundle cleanup: {error}"
        ))
    })?;
    status.code().ok_or_else(|| {
        UninstallError::Detail("installer bundle cleanup exited without a status code".to_owned())
    })
}

/// Removes the runner's current-user window placement once the product is
/// gone. It is UI geometry, not account data, so it goes even when local data
/// is kept. Best effort: a failure leaves only this small key behind.
pub(crate) fn remove_window_placement() {
    let placement = wide(WINDOW_PLACEMENT_KEY);
    // SAFETY: both calls receive the predefined HKCU handle and a fixed,
    // null-terminated subkey path; missing keys are reported, not created.
    unsafe {
        RegDeleteTreeW(HKEY_CURRENT_USER, placement.as_ptr());
        RegDeleteKeyW(HKEY_CURRENT_USER, placement.as_ptr());
    }
    let company = wide(SETTINGS_COMPANY_KEY);
    let mut key = ptr::null_mut();
    // SAFETY: company is null-terminated and key points to a writable slot.
    if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, company.as_ptr(), 0, KEY_READ, &mut key) }
        != ERROR_SUCCESS
    {
        return;
    }
    let key = RegistryKey(key);
    let mut subkeys = 0_u32;
    let mut values = 0_u32;
    // SAFETY: the key is open for reading and only the two counters are
    // requested; every other optional output is null.
    let status = unsafe {
        RegQueryInfoKeyW(
            key.0,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null(),
            &mut subkeys,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut values,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
        )
    };
    drop(key);
    // Remove the shared company key only when nothing else lives in it.
    if status == ERROR_SUCCESS && subkeys == 0 && values == 0 {
        // SAFETY: fixed, null-terminated subkey path under HKCU.
        unsafe {
            RegDeleteKeyW(HKEY_CURRENT_USER, company.as_ptr());
        }
    }
}

/// A running helper cannot delete its own image, so each run removes copies
/// left by earlier runs: only the helper file and then the empty directory,
/// never a recursive tree. A copy that is still executing, or held by the
/// quiet launcher, cannot be deleted and is skipped.
fn sweep_stale_temp_copies(current: &Path) {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let directory = entry.path();
        if current.parent() == Some(directory.as_path())
            || !entry
                .file_name()
                .to_str()
                .is_some_and(crate::is_temp_copy_directory_name)
        {
            continue;
        }
        let Ok(metadata) = directory.symlink_metadata() else {
            continue;
        };
        if !metadata.is_dir()
            || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || !metadata
                .created()
                .ok()
                .and_then(|created| created.elapsed().ok())
                .is_some_and(|age| age >= STALE_COPY_AGE)
        {
            continue;
        }
        let helper = directory.join(crate::HELPER_FILE_NAME);
        match std::fs::symlink_metadata(&helper) {
            Ok(file) if file.is_file() => {
                if std::fs::remove_file(&helper).is_err() {
                    continue;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            _ => continue,
        }
        let _ = std::fs::remove_dir(&directory);
    }
}

fn lock_executable(path: &Path) -> Result<std::fs::File, UninstallError> {
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)
        .map_err(|error| {
            UninstallError::Detail(format!("failed to lock the verified executable: {error}"))
        })
}

fn successful_installer_exit(code: i32) -> bool {
    matches!(
        code as u32,
        ERROR_SUCCESS | ERROR_SUCCESS_REBOOT_REQUIRED | ERROR_SUCCESS_REBOOT_INITIATED
    )
}

fn combine_success_codes(first: i32, second: i32) -> i32 {
    if [first, second]
        .into_iter()
        .any(|code| code as u32 == ERROR_SUCCESS_REBOOT_INITIATED)
    {
        ERROR_SUCCESS_REBOOT_INITIATED as i32
    } else if [first, second]
        .into_iter()
        .any(|code| code as u32 == ERROR_SUCCESS_REBOOT_REQUIRED)
    {
        ERROR_SUCCESS_REBOOT_REQUIRED as i32
    } else {
        ERROR_SUCCESS as i32
    }
}

fn ui_locale_name() -> String {
    let mut buffer = [0u16; 85];
    // SAFETY: this call has no pointer arguments.
    let language = unsafe { GetUserDefaultUILanguage() };
    // SAFETY: this receives a writable LOCALE_NAME_MAX_LENGTH buffer and a
    // valid UI-language LCID.
    let count = unsafe {
        LCIDToLocaleName(
            u32::from(language),
            buffer.as_mut_ptr(),
            buffer.len() as i32,
            0,
        )
    };
    if count <= 1 {
        return "en".to_owned();
    }
    String::from_utf16_lossy(&buffer[..count as usize - 1])
}

fn last_error(operation: &str) -> UninstallError {
    // SAFETY: called immediately after a failing Win32 call.
    let code = unsafe { GetLastError() };
    UninstallError::Detail(format!("{operation} ({code})"))
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    #[test]
    fn staged_worker_accepts_equivalent_temp_roots_but_not_nested_or_missing_images() {
        use std::os::windows::ffi::{OsStrExt, OsStringExt};
        use windows_sys::Win32::Storage::FileSystem::GetShortPathNameW;
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let temp = std::env::temp_dir().join(format!("Usque temporary path test {unique}"));
        let worker = crate::temp_relaunch_path(&temp, std::process::id());
        let dir = worker.parent().unwrap();
        std::fs::create_dir_all(dir).unwrap();
        assert!(!is_staged_helper(&worker, &temp));
        std::fs::write(&worker, b"inert").unwrap();
        assert!(copy_to_new_directory(&std::env::current_exe().unwrap(), &worker).is_err());
        assert_eq!(std::fs::read(&worker).unwrap(), b"inert");
        let canonical = worker.canonicalize().unwrap();
        assert!(is_staged_helper(&canonical, &temp));
        assert!(!is_staged_helper(&canonical, temp.parent().unwrap()));
        let long: Vec<_> = temp.as_os_str().encode_wide().chain([0]).collect();
        let mut short = vec![0u16; 32_768];
        // SAFETY: the input is nul terminated and the output length is in WCHARs.
        let count =
            unsafe { GetShortPathNameW(long.as_ptr(), short.as_mut_ptr(), short.len() as u32) }
                as usize;
        if count > 0 && count < short.len() {
            let alias = PathBuf::from(std::ffi::OsString::from_wide(&short[..count]));
            assert!(is_staged_helper(&worker, &alias));
        }
        std::fs::remove_file(worker.as_path()).unwrap();
        std::fs::remove_dir(dir).unwrap();
        std::fs::remove_dir(temp).unwrap();
    }

    #[test]
    fn quiet_mode_refuses_to_detach_from_an_installed_path() {
        // The unit-test binary is not the staged helper. This must fail before
        // registry resolution, spawning a copy, or any Windows Installer call.
        assert!(matches!(
            run_quiet(None, false, None),
            Err(UninstallError::InvalidExecutionContext)
        ));
    }

    #[test]
    fn installer_success_codes_preserve_reboot_requirements() {
        assert!(successful_installer_exit(0));
        assert!(successful_installer_exit(1641));
        assert!(successful_installer_exit(3010));
        assert!(!successful_installer_exit(1602));
        assert_eq!(combine_success_codes(0, 0), 0);
        assert_eq!(combine_success_codes(3010, 0), 3010);
        assert_eq!(combine_success_codes(0, 1641), 1641);
    }

    #[test]
    fn executable_verification_lock_prevents_replacement_until_launch() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let fixture = std::env::temp_dir().join(format!(
            "UsqueExecutableLockTest-{}-{unique}.exe",
            std::process::id()
        ));
        std::fs::write(&fixture, b"inert fixture").expect("write fixture");
        let lock = lock_executable(&fixture).expect("read-only image lock");
        assert!(
            std::fs::OpenOptions::new()
                .write(true)
                .open(&fixture)
                .is_err()
        );
        assert!(std::fs::remove_file(&fixture).is_err());
        drop(lock);
        std::fs::remove_file(&fixture).expect("remove unlocked fixture");
    }

    #[test]
    fn one_verified_bundle_is_used_even_beside_an_unusable_variant_record() {
        let bundle = PathBuf::from(r"C:\inert-fixture\{bundle-id}\setup.exe");
        assert_eq!(
            select_bundle_cleanup(
                vec![bundle.clone()],
                Some(BundleSkipReason::CacheUnavailable)
            ),
            BundleCleanup::Ready(bundle.clone())
        );
        assert_eq!(
            select_bundle_cleanup(vec![], None),
            BundleCleanup::NotRegistered
        );
        assert_eq!(
            select_bundle_cleanup(vec![], Some(BundleSkipReason::RegistrationMissing)),
            BundleCleanup::Skipped(BundleSkipReason::RegistrationMissing)
        );
        assert_eq!(
            select_bundle_cleanup(vec![bundle.clone(), bundle], None),
            BundleCleanup::Skipped(BundleSkipReason::MultipleBundles)
        );
    }

    #[test]
    fn bundle_cleanup_requires_the_registered_bundle_id_directory() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "UsqueBundleCachePathTest-{}-{unique}",
            std::process::id()
        ));
        let bundle_id = "{11111111-1111-1111-1111-111111111111}";
        let bundle_directory = root.join("Redirected Burn Cache").join(bundle_id);
        std::fs::create_dir_all(&bundle_directory).expect("cache fixture");
        let bundle = bundle_directory.join("renamed installer.exe");
        std::fs::write(&bundle, b"fixture").expect("bundle fixture");

        assert_eq!(
            validate_bundle_cache_path(&bundle.to_string_lossy(), bundle_id).expect("valid path"),
            bundle.canonicalize().expect("canonical bundle")
        );
        assert!(
            validate_bundle_cache_path(
                &bundle.to_string_lossy(),
                "{22222222-2222-2222-2222-222222222222}"
            )
            .is_err()
        );

        std::fs::remove_dir_all(&root).expect("remove cache fixture");
    }
}
