//! Bounded JNI channel for Firefox IP Protection Smart helper accounts.
//! Secrets arrive in a byte array that is copied into Zeroizing memory and wiped immediately.
use super::*;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use usque_transport::firefox::{CommandRequest, CommandResponse, FirefoxManager, MAX_INPUT_BYTES};
use zeroize::Zeroizing;

type Slot = Option<(PathBuf, Arc<FirefoxManager>)>;
static MANAGER: OnceLock<Mutex<Slot>> = OnceLock::new();
static RUNTIME: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();

fn runtime() -> Result<&'static tokio::runtime::Runtime, String> {
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .thread_name("usque-firefox-region")
                .build()
                .map_err(|_| "FIREFOX_UNAVAILABLE".to_owned())
        })
        .as_ref()
        .map_err(Clone::clone)
}

fn manager(path: &Path) -> Result<Arc<FirefoxManager>, String> {
    let dir = path.parent().ok_or("FIREFOX_UNAVAILABLE")?;
    let mut slot = MANAGER
        .get_or_init(|| Mutex::new(None))
        .lock()
        .map_err(|_| "FIREFOX_UNAVAILABLE")?;
    if slot.is_none() {
        let cipher = crate::chain_exit::profile_cipher()?;
        *slot = Some((
            dir.to_path_buf(),
            Arc::new(FirefoxManager::new(dir.to_path_buf(), cipher)),
        ));
    }
    let (current, manager) = slot.as_ref().ok_or("FIREFOX_UNAVAILABLE")?;
    if current != dir {
        return Err("FIREFOX_UNAVAILABLE".into());
    }
    Ok(manager.clone())
}

pub(crate) fn clear_all() {
    if let Some(slot) = MANAGER.get()
        && let Ok(slot) = slot.lock()
        && let Some((_, manager)) = &*slot
    {
        manager.clear_all();
    }
}

#[cfg(target_os = "android")]
pub(crate) fn bind_for_runtime(
    profile_dir: &Path,
    profile_id: uuid::Uuid,
    protector: Arc<dyn usque_transport::SocketProtector>,
    identity: &mut usque_transport::MasqueTlsIdentity,
) {
    let config_path = profile_dir.join("profiles-v2.json");
    let Ok(mgr) = manager(&config_path) else {
        return;
    };
    mgr.set_socket_protector(Some(protector));
    if let Ok(rt) = runtime() {
        let mgr_clone = mgr.clone();
        rt.block_on(async move {
            mgr_clone.ensure_hydrated(profile_id).await;
        });
    }
    mgr.bind_identity(profile_id, identity);
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeFirefoxRegion<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    config_path: JString<'local>,
    command_json: JString<'local>,
    sensitive_input: JByteArray<'local>,
) -> jstring {
    with_jni_env(&mut environment, |env| {
        let result = (|| -> Result<String, String> {
            let length = sensitive_input
                .len(env)
                .map_err(|_| "FIREFOX_INPUT_INVALID")?;
            if length > MAX_INPUT_BYTES {
                return Err("FIREFOX_INPUT_INVALID".into());
            }
            let input = Zeroizing::new(
                env.convert_byte_array(&sensitive_input)
                    .map_err(|_| "FIREFOX_INPUT_INVALID")?,
            );
            sensitive_input
                .set_region(env, 0, &vec![0i8; length])
                .map_err(|_| "FIREFOX_INPUT_INVALID")?;
            let path = PathBuf::from(
                config_path
                    .try_to_string(env)
                    .map_err(|_| "FIREFOX_REQUEST_INVALID")?,
            );
            if !path.is_absolute()
                || path.file_name().and_then(|s| s.to_str()) != Some("profiles-v2.json")
            {
                return Err("FIREFOX_REQUEST_INVALID".into());
            }
            let raw_cmd = command_json
                .try_to_string(env)
                .map_err(|_| "FIREFOX_REQUEST_INVALID")?;
            let request = match CommandRequest::parse(&raw_cmd) {
                Ok(req) => req,
                Err(code) => {
                    return serde_json::to_string(&CommandResponse {
                        error: Some(code.into()),
                        ..Default::default()
                    })
                    .map_err(|_| "FIREFOX_UNAVAILABLE".into());
                }
            };
            let mgr = manager(&path)?;
            let rt = runtime()?;
            let response = rt.block_on(async move { mgr.handle_command(request, input).await });
            serde_json::to_string(&response).map_err(|_| "FIREFOX_UNAVAILABLE".into())
        })();
        let payload = match result {
            Ok(json) => json,
            Err(_) => serde_json::to_string(&CommandResponse {
                error: Some("firefox_account_unavailable".into()),
                ..Default::default()
            })
            .unwrap_or_else(|_| r#"{"error":"firefox_account_unavailable"}"#.to_owned()),
        };
        env.new_string(payload)
            .map(JString::into_raw)
            .unwrap_or_default()
    })
}
