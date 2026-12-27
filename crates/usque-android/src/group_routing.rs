//! All writes happen in the VPN host, using the same settings transaction as
//! interactive edits. The app process cannot supply a filesystem path for an MRS.
use serde_json::json;
use std::path::Path;
use std::sync::OnceLock;
use usque_core::storage::ConfigStore;
use usque_transport::group_routing::Library;

pub(super) fn library() -> &'static Library {
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    LIBRARY.get_or_init(Library::default)
}

pub(super) fn command(path: &str, request: &str) -> Result<String, String> {
    let path = Path::new(path);
    if !path.is_absolute()
        || path.file_name().and_then(|p| p.to_str()) != Some("profiles-v2.json")
        || request.len() > 256 * 1024
    {
        return Err("MRS_INVALID_REQUEST".into());
    }
    let root = path.parent().ok_or("MRS_INVALID_REQUEST")?;
    #[cfg(target_os = "android")]
    if let Ok(usque_transport::group_routing::Preparation::Release) = serde_json::from_str(request)
    {
        crate::android_runtime::release_prepared();
        return Ok(json!({"prepared":false}).to_string());
    }
    crate::record_config_dir(root);
    let store = ConfigStore::new(path);
    let cfg = store
        .load_read_only_or_default()
        .map_err(|_| "MRS_STORAGE_UNAVAILABLE")?;
    let mut profile = cfg
        .active_profile()
        .unwrap_or_else(|| cfg.network.hydrate(&usque_core::Account::default_account()));
    #[cfg(target_os = "android")]
    let warp = crate::android_runtime::internal_networks()
        .map(|(_, warp)| warp)
        .or_else(crate::android_runtime::prepared_network);
    #[cfg(not(target_os = "android"))]
    let warp: Option<usque_transport::InternalNetwork> = None;
    #[cfg(feature = "wireguard")]
    let cipher = crate::chain_exit::profile_cipher().ok();
    #[cfg(not(feature = "wireguard"))]
    let cipher: Option<std::sync::Arc<dyn usque_core::chain_exit::store::ProfileCipher>> = None;
    let service = library();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "MRS_UNAVAILABLE")?;
    if request.is_empty() {
        runtime.block_on(service.maintain(&store));
        // Internal service tick only. A regular UI command cannot select this
        // branch. Returning a patch does not change the durable revision.
        if let (Some(cipher), Some(warp)) = (cipher.as_deref(), warp.as_ref())
            && let Some(next) = runtime.block_on(service.due(&profile, root, cipher, warp))
        {
            profile.group_routing = Some(next);
            let values = super::android_profile_value(
                &profile,
                cfg.identity_bindings.get(&profile.id),
                cfg.account(profile.id)
                    .is_some_and(|a| a.managed_endpoint_ips.is_some()),
            );
            return Ok(
                json!({"operation_id":uuid::Uuid::new_v4(),"account_id":profile.id,
                "values":values,"changed_fields":["group_routing"]})
                .to_string(),
            );
        }
        return Ok(String::new());
    }
    let response = runtime
        .block_on(service.command(request, &profile, &store, cipher.as_deref(), warp.as_ref()))
        .unwrap_or_else(|code| json!({"error":code}));
    Ok(response.to_string())
}
