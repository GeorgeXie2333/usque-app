//! Confirmation helper launched from the Windows Apps uninstall entry.
//!
//! Settings does not show the MSI wizard. This binary owns the interactive
//! confirmation, native MSI progress, and completion pages, then removes any
//! hidden Burn registration that delivered the MSI. Quiet automation retains
//! its synchronous `msiexec` launcher. Preview never discovers installed state.

use thiserror::Error;

// Production copy belongs to the Windows-only dialog. Keep the pure locale
// tests available on other hosts without compiling unused UI data into them.
#[cfg(any(windows, test))]
mod l10n;

#[cfg(windows)]
mod windows;

pub mod paint;
pub mod state;
#[path = "tokens_generated.rs"]
pub mod tokens;

/// MSI `ERROR_INSTALL_USEREXIT`. Settings should keep the app listed.
pub const ERROR_INSTALL_USEREXIT: i32 = 1602;

const TEMP_COPY_PREFIX: &str = "UsqueUninstall-";
const HELPER_FILE_NAME: &str = "usque-uninstall.exe";

#[derive(Debug, Error)]
pub enum UninstallError {
    #[error("usque-uninstall can only show the confirmation dialog on Windows")]
    WindowsOnly,
    #[error("the Usque product code is missing; pass --product-code or install the MSI")]
    MissingProductCode,
    #[error("invalid product code {0:?}")]
    InvalidProductCode(String),
    #[error("invalid process id {0:?}")]
    InvalidProcessId(String),
    #[error("uninstall, dry-run, and quiet-copy staging/verification modes cannot be combined")]
    ConflictingArguments,
    #[error(
        "quiet uninstall must run from the verified temporary helper; use the registered QuietUninstallString"
    )]
    InvalidExecutionContext,
    #[error("unknown argument {0:?}")]
    UnknownArgument(String),
    #[error("{0}")]
    Detail(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    Interactive,
    DesktopConfirmation,
    Quiet,
    DryRun,
    StageQuiet(u32),
    VerifyQuiet(u32),
    MsiUserAction {
        owner: String,
        purge: bool,
        transaction: Option<String>,
    },
    Preview(state::Preview),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cli {
    pub mode: Mode,
    pub product_code: Option<String>,
    pub remove_user_data: bool,
    pub wait_for_pid: Option<u32>,
    pub preview_locale: Option<String>,
    pub preview_theme: Option<state::PreviewTheme>,
    /// Screen position of the setup window that handed off to this helper.
    pub window_origin: Option<(i32, i32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UninstallRequest {
    pub product_code: String,
    pub remove_user_data: bool,
}

pub(crate) fn valid_transaction_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

impl Cli {
    pub fn parse<I, S>(arguments: I) -> Result<Self, UninstallError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut dry_run = false;
        let mut quiet = false;
        let mut product_code = None;
        let mut remove_user_data = false;
        let mut waiting_for_product_code = false;
        let mut wait_for_pid = None;
        let mut waiting_for_pid = false;
        let mut exclusive_mode = None;
        let mut preview = None;
        let mut preview_locale = None;
        let mut preview_theme = None;
        let mut window_origin = None;

        for argument in arguments {
            let argument = argument.as_ref();
            if waiting_for_product_code {
                product_code = Some(normalize_product_code(argument)?);
                waiting_for_product_code = false;
                continue;
            }
            if waiting_for_pid {
                wait_for_pid = Some(normalize_process_id(argument)?);
                waiting_for_pid = false;
                continue;
            }
            match argument {
                "--dry-run" => dry_run = true,
                "--quiet" => quiet = true,
                "--preview" => preview = Some(state::Preview::Confirm),
                value if let Some(locale) = value.strip_prefix("--preview-locale=") => {
                    if locale.is_empty()
                        || locale.len() > 32
                        || !locale
                            .bytes()
                            .all(|byte| byte.is_ascii_alphabetic() || matches!(byte, b'-' | b'_'))
                    {
                        return Err(UninstallError::UnknownArgument(value.to_owned()));
                    }
                    preview_locale = Some(locale.to_owned());
                }
                value if let Some(theme) = value.strip_prefix("--preview-theme=") => {
                    preview_theme = Some(
                        state::PreviewTheme::parse(theme)
                            .ok_or_else(|| UninstallError::UnknownArgument(value.to_owned()))?,
                    );
                }
                value if let Some(origin) = value.strip_prefix("--window-origin=") => {
                    window_origin = Some(
                        parse_window_origin(origin)
                            .ok_or_else(|| UninstallError::UnknownArgument(value.to_owned()))?,
                    );
                }
                value if let Some(scenario) = value.strip_prefix("--preview=") => {
                    preview = Some(
                        state::Preview::parse(scenario)
                            .ok_or_else(|| UninstallError::UnknownArgument(value.to_owned()))?,
                    );
                }
                "--remove-user-data" => remove_user_data = true,
                "--product-code" => waiting_for_product_code = true,
                "--wait-for-pid" => waiting_for_pid = true,
                "--desktop-confirmation" => {
                    if exclusive_mode.replace(Mode::DesktopConfirmation).is_some() {
                        return Err(UninstallError::ConflictingArguments);
                    }
                }
                value
                    if value.starts_with("--msi-purge-user-data=")
                        || value.starts_with("--msi-remove-startup=") =>
                {
                    let (operation, target) = value.split_once('=').expect("checked prefix");
                    // MSI leaves the optional property empty for a standalone
                    // maintenance operation. Only the staged UI creates it.
                    let (owner, id) = target.split_once(':').unwrap_or((target, ""));
                    if !id.is_empty() && !valid_transaction_id(id) {
                        return Err(UninstallError::ConflictingArguments);
                    }
                    if owner.len() > 184
                        || !owner.starts_with("S-1-")
                        || !owner[4..].bytes().all(|b| b == b'-' || b.is_ascii_digit())
                        || owner.ends_with('-')
                        || exclusive_mode
                            .replace(Mode::MsiUserAction {
                                owner: owner.to_owned(),
                                transaction: (!id.is_empty()).then(|| id.to_owned()),
                                purge: operation == "--msi-purge-user-data",
                            })
                            .is_some()
                    {
                        return Err(UninstallError::ConflictingArguments);
                    }
                }
                value if let Some(pid) = value.strip_prefix("--stage-quiet=") => {
                    if exclusive_mode
                        .replace(Mode::StageQuiet(normalize_process_id(pid)?))
                        .is_some()
                    {
                        return Err(UninstallError::ConflictingArguments);
                    }
                }
                value if let Some(pid) = value.strip_prefix("--verify-quiet=") => {
                    if exclusive_mode
                        .replace(Mode::VerifyQuiet(normalize_process_id(pid)?))
                        .is_some()
                    {
                        return Err(UninstallError::ConflictingArguments);
                    }
                }
                value if let Some(code) = value.strip_prefix("--product-code=") => {
                    product_code = Some(normalize_product_code(code)?);
                }
                value if let Some(pid) = value.strip_prefix("--wait-for-pid=") => {
                    wait_for_pid = Some(normalize_process_id(pid)?);
                }
                value => return Err(UninstallError::UnknownArgument(value.to_owned())),
            }
        }
        if waiting_for_product_code {
            return Err(UninstallError::InvalidProductCode(String::new()));
        }
        if waiting_for_pid {
            return Err(UninstallError::InvalidProcessId(String::new()));
        }
        if dry_run && (quiet || wait_for_pid.is_some()) {
            return Err(UninstallError::ConflictingArguments);
        }
        if preview.is_some()
            && (dry_run
                || quiet
                || product_code.is_some()
                || remove_user_data
                || wait_for_pid.is_some()
                || exclusive_mode.is_some())
        {
            return Err(UninstallError::ConflictingArguments);
        }
        if preview.is_none() && (preview_locale.is_some() || preview_theme.is_some()) {
            return Err(UninstallError::ConflictingArguments);
        }
        // Only a visible window can open at the setup window's position.
        if window_origin.is_some() && (dry_run || quiet || exclusive_mode.is_some()) {
            return Err(UninstallError::ConflictingArguments);
        }
        if exclusive_mode.is_some()
            && (dry_run
                || quiet
                || product_code.is_some()
                || remove_user_data
                || wait_for_pid.is_some())
        {
            return Err(UninstallError::ConflictingArguments);
        }
        let mode =
            preview
                .map(Mode::Preview)
                .or(exclusive_mode)
                .unwrap_or(match (dry_run, quiet) {
                    (true, _) => Mode::DryRun,
                    (false, true) => Mode::Quiet,
                    (false, false) => Mode::Interactive,
                });
        Ok(Self {
            mode,
            product_code,
            remove_user_data,
            wait_for_pid,
            preview_locale,
            preview_theme,
            window_origin,
        })
    }
}

/// Parses `X,Y` screen coordinates. Values are bounded; the window is later
/// clamped into the work area of the monitor nearest to that point.
fn parse_window_origin(value: &str) -> Option<(i32, i32)> {
    let (x, y) = value.split_once(',')?;
    let coordinate = |text: &str| {
        text.parse::<i32>()
            .ok()
            .filter(|value| value.unsigned_abs() <= 100_000)
    };
    Some((coordinate(x)?, coordinate(y)?))
}

impl UninstallRequest {
    pub fn command_line(&self) -> String {
        format!(
            "msiexec /x {} USQUE_REMOVE_USER_DATA={} /qb /norestart",
            self.product_code,
            if self.remove_user_data { "1" } else { "0" }
        )
    }

    pub fn arguments(&self, quiet: bool) -> Vec<String> {
        vec![
            "/x".to_owned(),
            self.product_code.clone(),
            format!(
                "USQUE_REMOVE_USER_DATA={}",
                if self.remove_user_data { "1" } else { "0" }
            ),
            if quiet { "/qn" } else { "/qb" }.to_owned(),
            "/norestart".to_owned(),
        ]
    }
}

pub fn normalize_product_code(value: &str) -> Result<String, UninstallError> {
    let trimmed = value.trim();
    let body = trimmed
        .strip_prefix('{')
        .and_then(|item| item.strip_suffix('}'))
        .unwrap_or(trimmed);
    if !is_guid_body(body) {
        return Err(UninstallError::InvalidProductCode(trimmed.to_owned()));
    }
    Ok(format!("{{{}}}", body.to_ascii_uppercase()))
}

fn normalize_process_id(value: &str) -> Result<u32, UninstallError> {
    let value = value.trim();
    let process_id = value
        .parse::<u32>()
        .map_err(|_| UninstallError::InvalidProcessId(value.to_owned()))?;
    if process_id == 0 {
        return Err(UninstallError::InvalidProcessId(value.to_owned()));
    }
    Ok(process_id)
}

pub fn is_temp_relaunch_path(current_exe: &std::path::Path, temp_root: &std::path::Path) -> bool {
    let parent = current_exe.parent();
    let file_name = current_exe.file_name().and_then(|name| name.to_str());
    let folder = parent
        .and_then(|path| path.file_name())
        .and_then(|name| name.to_str());
    let Some(parent) = parent else {
        return false;
    };
    file_name == Some(HELPER_FILE_NAME)
        && folder.is_some_and(is_temp_copy_directory_name)
        && parent.parent() == Some(temp_root)
}

pub fn temp_relaunch_path(temp_root: &std::path::Path, pid: u32) -> std::path::PathBuf {
    temp_root
        .join(format!("{TEMP_COPY_PREFIX}{pid}"))
        .join(HELPER_FILE_NAME)
}

/// Directory name of a temporary helper copy (`UsqueUninstall-<pid>`). A
/// running helper cannot delete its own image, so later runs sweep these.
pub fn is_temp_copy_directory_name(name: &str) -> bool {
    name.strip_prefix(TEMP_COPY_PREFIX)
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit()))
}

/// Why a hidden Burn registration was left in place. The registration only
/// records how the EXE delivered the MSI; Burn marks a related bundle whose
/// cache is missing as non-plannable, so a later install is not blocked. The
/// numeric code appears in saved details.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BundleSkipReason {
    RegistryUnreadable = 1,
    RegistrationMissing = 2,
    ProviderMismatch = 3,
    CacheUnavailable = 4,
    CachePathMismatch = 5,
    SignerMismatch = 6,
    MultipleBundles = 7,
}

impl BundleSkipReason {
    pub fn code(self) -> u32 {
        self as u32
    }
}

/// Hidden Burn registration cleanup after MSI removal. Resolution never
/// blocks the MSI transaction; it only decides whether a verified cached
/// bundle is executed afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BundleCleanup {
    NotRegistered,
    Ready(std::path::PathBuf),
    Skipped(BundleSkipReason),
}

impl BundleCleanup {
    /// Untranslated technical line for saved details, like the MSI counters.
    pub fn details_line(&self) -> Option<String> {
        match self {
            Self::Skipped(reason) => Some(format!(
                "Installer record cleanup: skipped ({})",
                reason.code()
            )),
            Self::NotRegistered | Self::Ready(_) => None,
        }
    }
}

// WinUser.h message-box styles and replies used by the MSI external UI.
const MB_OKCANCEL: u32 = 0x1;
const MB_ABORTRETRYIGNORE: u32 = 0x2;
const MB_YESNOCANCEL: u32 = 0x3;
const MB_YESNO: u32 = 0x4;
const MB_RETRYCANCEL: u32 = 0x5;
const MB_TYPEMASK: u32 = 0xF;
const IDOK: i32 = 1;
const IDCANCEL: i32 = 2;
const IDABORT: i32 = 3;
const IDRETRY: i32 = 4;
const IDIGNORE: i32 = 5;
const IDNO: i32 = 7;

/// MSI 1611 follows Restart Manager's automatic close request. Acknowledge
/// only a confirmed exit and only with a button offered by this prompt.
#[cfg(any(windows, test))]
fn close_prompt_response(style: u32, released: bool) -> i32 {
    match (style & MB_TYPEMASK, released) {
        (MB_OKCANCEL, true) => IDOK,
        (MB_RETRYCANCEL | MB_ABORTRETRYIGNORE, true) => IDRETRY,
        (MB_ABORTRETRYIGNORE, false) => IDABORT,
        _ => IDCANCEL,
    }
}

/// MSI error 1921: a service could not be stopped.
const MSI_ERROR_SERVICE_STOP: i32 = 1921;
/// Each retry lets Windows Installer wait for the Agent again.
pub const SERVICE_STOP_RETRIES: u8 = 3;

/// Automatic answer to an MSI error or warning prompt during uninstall.
///
/// A service that will not stop is retried and then aborted: the recovery
/// actions that follow must never race a live Agent. Any other
/// Abort/Retry/Ignore prompt is ignored, leaving a file, registry value or
/// shortcut behind instead of rolling the whole removal back. Remaining
/// prompts keep their previous fail-closed answers.
pub fn uninstall_prompt_response(error: i32, style: u32, service_stop_retries: &mut u8) -> i32 {
    let buttons = style & MB_TYPEMASK;
    if error == MSI_ERROR_SERVICE_STOP && matches!(buttons, MB_ABORTRETRYIGNORE | MB_RETRYCANCEL) {
        if *service_stop_retries < SERVICE_STOP_RETRIES {
            *service_stop_retries += 1;
            return IDRETRY;
        }
        return if buttons == MB_ABORTRETRYIGNORE {
            IDABORT
        } else {
            IDCANCEL
        };
    }
    match buttons {
        MB_ABORTRETRYIGNORE => IDIGNORE,
        MB_RETRYCANCEL | MB_OKCANCEL => IDCANCEL,
        MB_YESNO | MB_YESNOCANCEL => IDNO,
        _ => IDOK,
    }
}

pub fn resolve_product_code(
    explicit: Option<String>,
    installed: impl FnOnce() -> Result<String, UninstallError>,
) -> Result<String, UninstallError> {
    if let Some(code) = explicit {
        return normalize_product_code(&code);
    }
    normalize_product_code(&installed()?)
}

pub fn run<I, S>(arguments: I) -> Result<i32, UninstallError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let cli = Cli::parse(arguments)?;
    match cli.mode {
        Mode::DryRun => {
            attach_parent_console();
            let product_code = resolve_product_code(cli.product_code, read_installed_product_code)?;
            let request = UninstallRequest {
                product_code,
                remove_user_data: cli.remove_user_data,
            };
            println!("{}", request.command_line());
            Ok(0)
        }
        Mode::Interactive => {
            run_interactive(cli.product_code, cli.wait_for_pid, cli.window_origin, false)
        }
        Mode::DesktopConfirmation => run_interactive(None, None, None, true),
        Mode::Quiet => run_quiet(cli.product_code, cli.remove_user_data, cli.wait_for_pid),
        Mode::StageQuiet(pid) => prepare_quiet_copy(pid, false),
        Mode::VerifyQuiet(pid) => prepare_quiet_copy(pid, true),
        Mode::MsiUserAction {
            owner,
            purge,
            transaction,
        } => {
            #[cfg(windows)]
            return windows::run_user_action(&owner, purge, transaction.as_deref());
            #[cfg(not(windows))]
            {
                let _ = (owner, purge, transaction);
                Err(UninstallError::WindowsOnly)
            }
        }
        Mode::Preview(scenario) => run_preview(
            scenario,
            cli.preview_locale.as_deref(),
            cli.preview_theme,
            cli.window_origin,
        ),
    }
}

fn run_preview(
    scenario: state::Preview,
    locale: Option<&str>,
    theme: Option<state::PreviewTheme>,
    origin: Option<(i32, i32)>,
) -> Result<i32, UninstallError> {
    #[cfg(windows)]
    {
        windows::run_preview(scenario, locale, theme, origin)
    }
    #[cfg(not(windows))]
    {
        let _ = (scenario, locale, theme, origin);
        Err(UninstallError::WindowsOnly)
    }
}

pub fn emit_error(error: &UninstallError, show_dialog: bool) {
    attach_parent_console();
    eprintln!("{error}");
    #[cfg(windows)]
    if show_dialog {
        windows::show_error_message(error);
    }
    #[cfg(not(windows))]
    {
        let _ = show_dialog;
    }
}

fn run_interactive(
    product_code: Option<String>,
    wait_for_pid: Option<u32>,
    origin: Option<(i32, i32)>,
    desktop_confirmation: bool,
) -> Result<i32, UninstallError> {
    #[cfg(windows)]
    {
        windows::run_interactive(product_code, wait_for_pid, origin, desktop_confirmation)
    }
    #[cfg(not(windows))]
    {
        let _ = (product_code, wait_for_pid, origin, desktop_confirmation);
        Err(UninstallError::WindowsOnly)
    }
}

fn run_quiet(
    product_code: Option<String>,
    remove_user_data: bool,
    wait_for_pid: Option<u32>,
) -> Result<i32, UninstallError> {
    #[cfg(windows)]
    {
        windows::run_quiet(product_code, remove_user_data, wait_for_pid)
    }
    #[cfg(not(windows))]
    {
        let _ = (product_code, remove_user_data, wait_for_pid);
        Err(UninstallError::WindowsOnly)
    }
}

fn prepare_quiet_copy(pid: u32, verify_only: bool) -> Result<i32, UninstallError> {
    #[cfg(windows)]
    {
        windows::prepare_quiet_copy(pid, verify_only)
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, verify_only);
        Err(UninstallError::WindowsOnly)
    }
}

fn read_installed_product_code() -> Result<String, UninstallError> {
    #[cfg(windows)]
    {
        windows::read_installed_product_code()
    }
    #[cfg(not(windows))]
    {
        Err(UninstallError::MissingProductCode)
    }
}

fn attach_parent_console() {
    #[cfg(windows)]
    {
        windows::attach_parent_console();
    }
}

fn is_guid_body(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes[8] == b'-'
        && bytes[13] == b'-'
        && bytes[18] == b'-'
        && bytes[23] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| matches!(index, 8 | 13 | 18 | 23) || byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn automatic_close_never_ignores_an_unconfirmed_holder() {
        assert_eq!(close_prompt_response(MB_OKCANCEL | 0x30, true), IDOK);
        assert_eq!(close_prompt_response(MB_RETRYCANCEL, true), IDRETRY);
        assert_eq!(close_prompt_response(MB_ABORTRETRYIGNORE, true), IDRETRY);
        assert_eq!(close_prompt_response(MB_ABORTRETRYIGNORE, false), IDABORT);
        assert_eq!(close_prompt_response(MB_OKCANCEL, false), IDCANCEL);
        assert_eq!(close_prompt_response(MB_RETRYCANCEL, false), IDCANCEL);
    }

    #[test]
    fn desktop_handoff_cannot_forward_a_deletion_or_an_uninstall_target() {
        let desktop = "--desktop-confirmation";
        assert_eq!(
            Cli::parse([desktop]).unwrap().mode,
            Mode::DesktopConfirmation
        );
        for other in [
            desktop,
            "--quiet",
            "--remove-user-data",
            "--dry-run",
            "--preview",
            "--stage-quiet=1",
            "--msi-remove-startup=S-1-5-21-1-2-3-1000",
            "--product-code={076CF387-E447-4666-9153-2DA16049A390}",
        ] {
            assert!(Cli::parse([desktop, other]).is_err());
        }
    }

    #[test]
    fn maintenance_actions_accept_only_a_single_owner_and_no_paths_or_other_modes() {
        let startup = "--msi-remove-startup=S-1-5-21-1-2-3-1000";
        let purge = "--msi-purge-user-data=S-1-5-21-1-2-3-1000";
        for (argument, delete) in [(startup, false), (purge, true)] {
            let id = "a10c5d0f513146a78037475061144200";
            assert_eq!(
                Cli::parse([format!("{argument}:")]).unwrap(),
                Cli::parse([argument]).unwrap()
            );
            assert!(
                matches!(Cli::parse([format!("{argument}:{id}")]).unwrap().mode,
                Mode::MsiUserAction {transaction:Some(ref transaction),purge,..} if transaction==id && purge==delete)
            );
            assert_eq!(
                Cli::parse([argument]).unwrap().mode,
                Mode::MsiUserAction {
                    owner: "S-1-5-21-1-2-3-1000".into(),
                    transaction: None,
                    purge: delete
                }
            );
            for other in [
                startup,
                purge,
                "--quiet",
                "--remove-user-data",
                "--dry-run",
                "--preview",
                "--stage-quiet=7",
                "--wait-for-pid=8",
                "--window-origin=0,0",
            ] {
                assert!(Cli::parse([argument, other]).is_err());
            }
        }
        for invalid in [
            "--msi-purge-user-data=",
            "--msi-purge-user-data=C:\\data",
            "--msi-remove-startup=S-1-5-21 extra",
            "--msi-remove-startup=S-1-5-21-1:hello",
            "--msi-purge-user-data=S-1-5-21-1:abcdefabcdefabcdefabcdefabcdefab:other",
        ] {
            assert!(Cli::parse([invalid]).is_err());
        }
    }

    #[test]
    fn stopped_service_is_retried_then_aborted_never_ignored() {
        let mut retries = 0;
        for _ in 0..SERVICE_STOP_RETRIES {
            assert_eq!(
                uninstall_prompt_response(1921, MB_ABORTRETRYIGNORE, &mut retries),
                IDRETRY
            );
        }
        assert_eq!(
            uninstall_prompt_response(1921, MB_ABORTRETRYIGNORE, &mut retries),
            IDABORT
        );
        let mut retries = SERVICE_STOP_RETRIES;
        assert_eq!(
            uninstall_prompt_response(1921, MB_RETRYCANCEL, &mut retries),
            IDCANCEL
        );
    }

    #[test]
    fn other_prompts_finish_removal_or_keep_fail_closed_answers() {
        let mut retries = 0;
        // Style flags above the button mask do not change the decision.
        assert_eq!(
            uninstall_prompt_response(1910, MB_ABORTRETRYIGNORE | 0x30, &mut retries),
            IDIGNORE
        );
        assert_eq!(
            uninstall_prompt_response(1722, MB_ABORTRETRYIGNORE, &mut retries),
            IDIGNORE
        );
        assert_eq!(
            uninstall_prompt_response(1310, MB_RETRYCANCEL, &mut retries),
            IDCANCEL
        );
        assert_eq!(
            uninstall_prompt_response(0, MB_OKCANCEL, &mut retries),
            IDCANCEL
        );
        assert_eq!(uninstall_prompt_response(0, MB_YESNO, &mut retries), IDNO);
        assert_eq!(uninstall_prompt_response(1722, 0, &mut retries), IDOK);
        assert_eq!(retries, 0);
    }

    #[test]
    fn only_skipped_bundle_cleanup_adds_a_details_line() {
        assert_eq!(BundleCleanup::NotRegistered.details_line(), None);
        assert_eq!(
            BundleCleanup::Ready(Path::new(r"C:\cache\setup.exe").to_path_buf()).details_line(),
            None
        );
        assert_eq!(
            BundleCleanup::Skipped(BundleSkipReason::CacheUnavailable)
                .details_line()
                .as_deref(),
            Some("Installer record cleanup: skipped (4)")
        );
    }

    #[test]
    fn sweep_matches_only_numbered_helper_directories() {
        assert!(is_temp_copy_directory_name("UsqueUninstall-1234"));
        for name in [
            "UsqueUninstall-",
            "UsqueUninstall-12a",
            "UsqueUninstall-1234-old",
            "usqueuninstall-1234",
            "Other-1234",
        ] {
            assert!(!is_temp_copy_directory_name(name), "{name}");
        }
    }

    #[test]
    fn setup_hand_off_origin_is_bounded_and_only_for_visible_windows() {
        let cli = Cli::parse(["--wait-for-pid=7", "--window-origin=-1920,40"]).unwrap();
        assert_eq!(cli.mode, Mode::Interactive);
        assert_eq!(cli.window_origin, Some((-1920, 40)));
        let preview = Cli::parse(["--preview=confirm", "--window-origin=10,20"]).unwrap();
        assert_eq!(preview.window_origin, Some((10, 20)));
        for value in ["1", "1,", ",2", "a,b", "1,2,3", "100001,0", "0,-100001"] {
            assert!(
                Cli::parse([format!("--window-origin={value}")]).is_err(),
                "{value} must be rejected"
            );
        }
        for mode in ["--quiet", "--dry-run", "--stage-quiet=4"] {
            assert!(matches!(
                Cli::parse([mode, "--window-origin=0,0"]),
                Err(UninstallError::ConflictingArguments)
            ));
        }
    }

    #[test]
    fn dry_run_command_preserves_user_data_by_default() {
        let cli = Cli::parse([
            "--dry-run",
            "--product-code",
            "{076cf387-e447-4666-9153-2da16049a390}",
        ])
        .expect("parse");
        assert_eq!(cli.mode, Mode::DryRun);
        assert!(!cli.remove_user_data);
        let request = UninstallRequest {
            product_code: cli.product_code.expect("code"),
            remove_user_data: cli.remove_user_data,
        };
        assert_eq!(
            request.command_line(),
            "msiexec /x {076CF387-E447-4666-9153-2DA16049A390} USQUE_REMOVE_USER_DATA=0 /qb /norestart"
        );
        assert!(request.command_line().contains("/qb"));
        assert!(!request.command_line().contains("USQUE_REMOVE_USER_DATA=1"));
    }

    #[test]
    fn dry_run_command_can_request_user_data_removal() {
        let cli = Cli::parse([
            "--dry-run",
            "--remove-user-data",
            "--product-code=076cf387-e447-4666-9153-2da16049a390",
        ])
        .expect("parse");
        let request = UninstallRequest {
            product_code: cli.product_code.expect("code"),
            remove_user_data: cli.remove_user_data,
        };
        assert_eq!(
            request.command_line(),
            "msiexec /x {076CF387-E447-4666-9153-2DA16049A390} USQUE_REMOVE_USER_DATA=1 /qb /norestart"
        );
    }

    #[test]
    fn missing_product_code_fails_resolution() {
        let error = resolve_product_code(None, || Err(UninstallError::MissingProductCode))
            .expect_err("missing");
        assert!(matches!(error, UninstallError::MissingProductCode));
    }

    #[test]
    fn invalid_product_code_is_rejected() {
        assert!(Cli::parse(["--product-code", "not-a-guid"]).is_err());
    }

    #[test]
    fn quiet_mode_and_parent_wait_are_explicit() {
        let quiet = Cli::parse(["--quiet"]).expect("quiet");
        assert_eq!(quiet.mode, Mode::Quiet);
        let child = Cli::parse([
            "--quiet",
            "--wait-for-pid=42",
            "--product-code={076CF387-E447-4666-9153-2DA16049A390}",
        ])
        .expect("child");
        assert_eq!(child.mode, Mode::Quiet);
        assert_eq!(child.wait_for_pid, Some(42));
    }

    #[test]
    fn dry_run_rejects_child_flags_and_invalid_process_ids() {
        assert!(matches!(
            Cli::parse(["--dry-run", "--quiet"]),
            Err(UninstallError::ConflictingArguments)
        ));
        assert!(matches!(
            Cli::parse(["--wait-for-pid", "0"]),
            Err(UninstallError::InvalidProcessId(_))
        ));
        assert!(Cli::parse(["--unknown"]).is_err());
    }

    #[test]
    fn quiet_copy_modes_cannot_start_an_uninstall() {
        assert_eq!(
            Cli::parse(["--stage-quiet=42"]).expect("stage").mode,
            Mode::StageQuiet(42)
        );
        assert_eq!(
            Cli::parse(["--verify-quiet=42"]).expect("verify").mode,
            Mode::VerifyQuiet(42)
        );
        for flag in ["--stage-quiet=42", "--verify-quiet=42"] {
            for conflicting in [
                "--quiet",
                "--dry-run",
                "--remove-user-data",
                "--wait-for-pid=43",
                "--stage-quiet=43",
            ] {
                assert!(matches!(
                    Cli::parse([flag, conflicting]),
                    Err(UninstallError::ConflictingArguments)
                ));
            }
        }
        assert!(Cli::parse(["--stage-quiet=0"]).is_err());
        assert!(Cli::parse(["--verify-quiet=invalid"]).is_err());
    }

    #[test]
    fn preview_never_accepts_live_operation_arguments() {
        assert_eq!(
            Cli::parse(["--preview"]).unwrap().mode,
            Mode::Preview(state::Preview::Confirm)
        );
        for argument in [
            "--quiet",
            "--remove-user-data",
            "--dry-run",
            "--wait-for-pid=1",
            "--stage-quiet=1",
            "--product-code={076CF387-E447-4666-9153-2DA16049A390}",
        ] {
            assert!(matches!(
                Cli::parse(["--preview", argument]),
                Err(UninstallError::ConflictingArguments)
            ));
        }
        assert!(Cli::parse(["--preview=unknown"]).is_err());
        assert!(Cli::parse(["--preview-theme=dark"]).is_err());
        assert!(Cli::parse(["--preview-locale=zh-CN", "--quiet"]).is_err());
        let preview = Cli::parse([
            "--preview",
            "--preview-theme=dark",
            "--preview-locale=ar-SA",
        ])
        .unwrap();
        assert_eq!(preview.preview_theme, Some(state::PreviewTheme::Dark));
        assert_eq!(preview.preview_locale.as_deref(), Some("ar-SA"));
    }

    #[test]
    fn temp_copy_paths_are_detected() {
        let temp = Path::new(r"C:\Users\Public\AppData\Local\Temp");
        let copy = temp.join("UsqueUninstall-4242").join("usque-uninstall.exe");
        assert!(is_temp_relaunch_path(&copy, temp));
        assert!(!is_temp_relaunch_path(
            &temp_relaunch_path(&temp.join("nested"), 1),
            temp
        ));
        assert!(!is_temp_relaunch_path(
            &temp_relaunch_path(&temp.with_file_name("TempMore"), 1),
            temp
        ));
        assert!(!is_temp_relaunch_path(
            Path::new(r"C:\Program Files\Usque\usque-uninstall.exe"),
            temp
        ));
        assert!(!is_temp_relaunch_path(
            &temp.join("other").join("usque-uninstall.exe"),
            temp
        ));
    }

    #[test]
    fn process_arguments_avoid_shell_parsing() {
        let request = UninstallRequest {
            product_code: "{076CF387-E447-4666-9153-2DA16049A390}".to_owned(),
            remove_user_data: false,
        };
        assert_eq!(
            request.arguments(false),
            [
                "/x",
                "{076CF387-E447-4666-9153-2DA16049A390}",
                "USQUE_REMOVE_USER_DATA=0",
                "/qb",
                "/norestart",
            ]
        );
        assert_eq!(request.arguments(true)[3], "/qn");
    }

    #[test]
    fn interactive_mode_is_windows_only_on_other_targets() {
        if cfg!(windows) {
            return;
        }
        let error = run(["--product-code", "{076CF387-E447-4666-9153-2DA16049A390}"])
            .expect_err("non-windows interactive");
        assert!(matches!(error, UninstallError::WindowsOnly));
    }
}
