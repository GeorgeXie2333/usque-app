use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::Arc,
    time::Duration,
};

use tokio::sync::Semaphore;
use windows_sys::Win32::{
    Foundation::{CompareObjectHandles, WAIT_TIMEOUT},
    System::Threading::{GetProcessId, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
};

use super::{
    Preflight, RoutePolicies,
    identity::{self, PinnedImage},
    probe_system_exports, route_policy,
};
use crate::{AuthenticatedCaller, windows::auth::AuthenticatedProcess};

// A cancelled or stalled probe continues to occupy its slot until the worker
// actually exits. No waiting queue of filesystem operations or child processes.
static PROBE: Semaphore = Semaphore::const_new(1);
const PROBE_TIMEOUT: Duration = Duration::from_secs(6);

/// No image paths, network settings dumps, process IDs or account names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PreflightError {
    #[error("application owner is unavailable")]
    Owner,
    #[error("application identity could not be pinned")]
    Image,
    #[error("Windows connection policy is unsupported")]
    Unsupported,
    #[error("Windows connection policy preflight is unavailable")]
    Unavailable,
    #[error("active route policies are not confirmed for both address families")]
    RoutePolicies(RoutePolicies),
}

/// A live Agent connection and the handles protecting one application image.
///
/// Holding this object is **not** an ingress grant. It does not prove that an
/// application owns a particular flow, is safe to exclude or is not a shared
/// process. Keep it alive through revocation. Recheck before any publication.
#[must_use]
pub struct PinnedApplication<'a> {
    owner: &'a AuthenticatedProcess,
    image: Arc<PinnedImage>,
}

/// A bounded group of images owned by one authenticated pipe. Query the
/// active stores once per group, never once per item supplied by a client.
pub(in crate::windows) struct Selection {
    owner: Arc<AuthenticatedProcess>,
    images: Vec<Arc<PinnedImage>>,
    protected: Vec<Arc<PinnedImage>>,
}

impl Selection {
    pub(in crate::windows) async fn open(
        owner: Arc<AuthenticatedProcess>,
        paths: Vec<String>,
        protected_paths: Vec<String>,
    ) -> Result<Self, PreflightError> {
        verify_owner(&owner)?;
        let max = super::steering::MAX_IMAGES;
        if paths.is_empty()
            || paths.len() > max
            || protected_paths.len() > max
            || paths
                .iter()
                .chain(&protected_paths)
                .map(String::len)
                .sum::<usize>()
                > usque_platform::app_ingress::MAX_IMAGE_PATH_BYTES
        {
            return Err(PreflightError::Image);
        }
        let mut caller = owner.caller().clone();
        caller.process_handle = None;
        let (images, protected) = run_probe(move || {
            let system = route_policy::system_netsh().ok_or(PreflightError::Unavailable)?;
            let windows = system
                .parent()
                .and_then(|p| p.parent())
                .and_then(|p| p.to_str())
                .ok_or(PreflightError::Unavailable)?;
            let direct = paths.len();
            let mut images: Vec<Arc<PinnedImage>> =
                Vec::with_capacity(direct + protected_paths.len());
            for path in paths.into_iter().chain(protected_paths) {
                if !selectable(&path, windows) {
                    return Err(PreflightError::Image);
                }
                let image = PinnedImage::open(&path, &caller).ok_or(PreflightError::Image)?;
                let current = image.image();
                if images.iter().any(|held| {
                    let previous = held.image();
                    previous.app_id.eq_ignore_ascii_case(current.app_id)
                        || (previous.volume, previous.file_id) == (current.volume, current.file_id)
                }) {
                    return Err(PreflightError::Image);
                }
                images.push(Arc::new(image));
            }
            check_system()?;
            let protected = images.split_off(direct);
            Ok((images, protected))
        })
        .await?;
        verify_owner(&owner)?;
        Ok(Self {
            owner,
            images,
            protected,
        })
    }

    pub(in crate::windows) fn verify_protected(&self) -> bool {
        self.protected
            .iter()
            .all(|image| image.recheck(&self.owner.caller().user_sid).is_some())
    }

    pub(in crate::windows) fn owner(&self) -> &AuthenticatedProcess {
        &self.owner
    }

    pub(in crate::windows) fn image_count(&self) -> usize {
        self.images.len()
    }

    pub(in crate::windows) fn pins(&self) -> Vec<PinnedApplication<'_>> {
        self.images
            .iter()
            .map(|image| PinnedApplication {
                owner: &self.owner,
                image: Arc::clone(image),
            })
            .collect()
    }
}

fn selectable(path: &str, windows: &str) -> bool {
    let Some(path) = identity::candidate(path) else {
        return false;
    };
    if path
        .to_ascii_lowercase()
        .starts_with(&format!("{}\\", windows.to_ascii_lowercase()))
    {
        return false;
    }
    let Some((_, file)) = path.rsplit_once('\\') else {
        return false;
    };
    // System services, command interpreters and shared runtimes may host
    // unrelated clients. File identity cannot distinguish those clients.
    let name = file.to_ascii_lowercase();
    !matches!(
        name.as_str(),
        "cmd.exe"
            | "powershell.exe"
            | "pwsh.exe"
            | "msiexec.exe"
            | "rundll32.exe"
            | "svchost.exe"
            | "dllhost.exe"
            | "wscript.exe"
            | "cscript.exe"
            | "mshta.exe"
            | "wsl.exe"
            | "node.exe"
            | "dotnet.exe"
            | "java.exe"
            | "javaw.exe"
            | "bash.exe"
            | "msedgewebview2.exe"
            | "usque-agent.exe"
            | "usque-engine.exe"
            | "usque.exe"
    ) && !name.starts_with("python")
}

/// Only the authenticated pipe connection can supply the owner. A draft,
/// caller-supplied SID or PID cannot construct this result. This is an opt-in
/// check and never writes global settings or installs a connection policy.
pub async fn preflight<'a>(
    owner: &'a AuthenticatedProcess,
    candidate: &str,
) -> Result<PinnedApplication<'a>, PreflightError> {
    verify_owner(owner)?;
    let path = identity::candidate(candidate).ok_or(PreflightError::Image)?;
    let mut caller = owner.caller().clone();
    // The worker may finish after the connection has been dropped. It must
    // never hold or dereference a copied value of the connection's handle.
    caller.process_handle = None;
    let image = run_probe(move || {
        let pin = PinnedImage::open(&path, &caller).ok_or(PreflightError::Image)?;
        check_system()?;
        pin.recheck(&caller.user_sid).ok_or(PreflightError::Image)?;
        Ok(Arc::new(pin))
    })
    .await?;
    verify_owner(owner)?;
    Ok(PinnedApplication { owner, image })
}

impl PinnedApplication<'_> {
    pub(super) fn share_image(&self) -> Arc<PinnedImage> {
        Arc::clone(&self.image)
    }

    pub(crate) fn caller(&self) -> &AuthenticatedCaller {
        self.owner.caller()
    }

    /// Move this guard into the blocking operation itself. Dropping the async
    /// request cannot release the image handles while that worker still runs.
    /// This retains no pipe or process handle and carries no authorization.
    #[must_use]
    pub(crate) fn keep_alive(&self) -> impl Send + 'static + use<> {
        Arc::clone(&self.image)
    }

    /// A snapshot of the prerequisites only. On failure the owner must
    /// invalidate any dependent operation before releasing the held image.
    pub async fn recheck(&self) -> Result<(), PreflightError> {
        verify_owner(self.owner)?;
        let image = Arc::clone(&self.image);
        let sid = self.caller().user_sid.clone();
        run_probe(move || {
            check_system()?;
            image.recheck(&sid).ok_or(PreflightError::Image)
        })
        .await?;
        verify_owner(self.owner)
    }
}

pub(in crate::windows) fn verify_owner(owner: &AuthenticatedProcess) -> Result<(), PreflightError> {
    let caller = owner.caller();
    let handle = owner.process_handle();
    if handle.is_null()
        || caller.process_id == 0
        || caller.process_handle != Some(handle as usize)
        || !identity::account_sid(&caller.user_sid)
        // SAFETY: the live AuthenticatedProcess owns this kernel handle.
        || unsafe { GetProcessId(handle) } != caller.process_id
    {
        return Err(PreflightError::Owner);
    }
    // Authentication grants query and duplication access, not SYNCHRONIZE.
    // Compare kernel objects so reopening the PID cannot select a successor.
    // SAFETY: this obtains a new non-inheritable process handle or null.
    let probe = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, caller.process_id) };
    if probe.is_null() {
        return Err(PreflightError::Owner);
    }
    // SAFETY: the fresh handle has exactly one owner from here on.
    let probe = unsafe { OwnedHandle::from_raw_handle(probe) };
    // SAFETY: both process objects remain live and the wait handle has
    // SYNCHRONIZE access. A zero timeout never blocks the runtime.
    if unsafe {
        CompareObjectHandles(handle, probe.as_raw_handle()) != 0
            && WaitForSingleObject(probe.as_raw_handle(), 0) == WAIT_TIMEOUT
    } {
        Ok(())
    } else {
        Err(PreflightError::Owner)
    }
}

fn check_system() -> Result<(), PreflightError> {
    let exports = probe_system_exports().map_err(|_| PreflightError::Unavailable)?;
    require_prerequisites(exports, route_policy::read)
}

fn require_prerequisites(
    exports: Preflight,
    query: impl FnOnce() -> RoutePolicies,
) -> Result<(), PreflightError> {
    if exports != Preflight::ExportsOnly {
        return Err(PreflightError::Unsupported);
    }
    let state = query();
    if !state.both_enabled() {
        return Err(PreflightError::RoutePolicies(state));
    }
    Ok(())
}

pub(super) async fn run_probe<T: Send + 'static>(
    probe: impl FnOnce() -> Result<T, PreflightError> + Send + 'static,
) -> Result<T, PreflightError> {
    let slot = PROBE
        .try_acquire()
        .map_err(|_| PreflightError::Unavailable)?;
    let worker = tokio::task::spawn_blocking(move || {
        let _slot = slot;
        probe()
    });
    tokio::time::timeout(PROBE_TIMEOUT, worker)
        .await
        .map_err(|_| PreflightError::Unavailable)?
        .map_err(|_| PreflightError::Unavailable)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::wfp::connection_policy::RoutePolicyStatus::*;

    #[test]
    fn system_processes_and_shared_runtimes_are_not_application_identities() {
        let windows = r"C:\Windows";
        for file in [
            r"C:\WINDOWS\System32\sample.exe",
            r"C:\Programs\msedgewebview2.exe",
            r"C:\Programs\Python311.exe",
            r"C:\Programs\PowerShell.exe",
            r"C:\Programs\Usque-Engine.exe",
            r"\\server\share\app.exe",
        ] {
            assert!(!selectable(file, windows));
        }
        assert!(selectable(r"C:\Program Files\Vendor\Browser.exe", windows));
    }

    #[test]
    fn missing_exports_never_spawn_the_reader() {
        for missing in [Preflight::MissingAdd, Preflight::MissingDelete] {
            assert_eq!(
                require_prerequisites(missing, || panic!("unexpected query")),
                Err(PreflightError::Unsupported)
            );
        }
    }

    #[test]
    fn require_positive_confirmation_for_both_families() {
        for ipv4 in [Enabled, Disabled, Unknown] {
            for ipv6 in [Enabled, Disabled, Unknown] {
                let state = RoutePolicies { ipv4, ipv6 };
                let actual = require_prerequisites(Preflight::ExportsOnly, || state);
                let expected = if ipv4 == Enabled && ipv6 == Enabled {
                    Ok(())
                } else {
                    Err(PreflightError::RoutePolicies(state))
                };
                assert_eq!(actual, expected);
            }
        }
    }

    #[test]
    fn pinned_application_can_cross_agent_worker_threads() {
        fn assert_worker_safe<T: Send + Sync>() {}
        assert_worker_safe::<PinnedApplication<'_>>();
    }

    #[tokio::test]
    async fn cancelling_a_request_cannot_start_a_second_worker() {
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (release, wait) = tokio::sync::oneshot::channel();
        let request = tokio::spawn(run_probe(move || {
            let _ = entered.send(());
            let _ = wait.blocking_recv();
            Ok(())
        }));
        ready.await.unwrap();
        request.abort();
        assert!(request.await.unwrap_err().is_cancelled());
        assert_eq!(run_probe(|| Ok(())).await, Err(PreflightError::Unavailable));
        release.send(()).unwrap();
        let slot = tokio::time::timeout(PROBE_TIMEOUT, PROBE.acquire())
            .await
            .expect("the cancelled worker eventually releases its slot")
            .unwrap();
        drop(slot);
    }
}
