//! Android Keystore codec bound once in each native-owning process.
use super::*;
use std::path::Path;
use std::sync::{Mutex, OnceLock};
use usque_core::chain_exit::{ImportError, store::ProfileCipher};
use uuid::Uuid;

static CIPHER: OnceLock<AndroidCipher> = OnceLock::new();
static PROTON_SELECTION: OnceLock<Mutex<usque_core::proton_vpn::ConnectionSelection>> =
    OnceLock::new();

/// Shared by every session of this process, so recovery can return to the
/// node that worked and skip the ones that did not.
fn node_history() -> &'static usque_core::vpngate::country::NodeHistory {
    static HISTORY: OnceLock<usque_core::vpngate::country::NodeHistory> = OnceLock::new();
    HISTORY.get_or_init(Default::default)
}

fn proton_selection() -> &'static Mutex<usque_core::proton_vpn::ConnectionSelection> {
    PROTON_SELECTION.get_or_init(Default::default)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeResetExitSelection<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
) {
    with_jni_env(&mut environment, |_| {
        *proton_selection()
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Default::default();
        node_history().begin_connection();
    });
}

#[cfg(feature = "wireguard")]
pub(crate) fn profile_cipher() -> Result<Arc<dyn ProfileCipher>, String> {
    struct Shared(&'static AndroidCipher);
    impl ProfileCipher for Shared {
        fn seal(&self, id: Uuid, value: &[u8]) -> Result<Vec<u8>, ImportError> {
            self.0.seal(id, value)
        }
        fn open(&self, id: Uuid, value: &[u8]) -> Result<Zeroizing<Vec<u8>>, ImportError> {
            self.0.open(id, value)
        }
    }
    Ok(Arc::new(Shared(
        CIPHER.get().ok_or("CHAIN_CRYPTO_UNAVAILABLE")?,
    )))
}
struct AndroidCipher {
    vm: JavaVM,
    object: Global<JObject<'static>>,
}
impl AndroidCipher {
    fn crypt(&self, id: Uuid, value: &[u8], seal: bool) -> Result<Zeroizing<Vec<u8>>, ImportError> {
        self.vm
            .attach_current_thread(|env| -> jni::errors::Result<_> {
                let id = env.new_string(id.to_string())?;
                let bytes = env.byte_array_from_slice(value)?;
                let method = if seal {
                    jni_str!("seal")
                } else {
                    jni_str!("open")
                };
                let result = env.call_method(
                    &self.object,
                    method,
                    jni_sig!("(Ljava/lang/String;[B)[B"),
                    &[JValue::Object(id.as_ref()), JValue::Object(bytes.as_ref())],
                );
                // Clear a provider/authentication exception before making any
                // further JNI call. CheckJNI rejects array writes while an
                // exception is pending, including our secret-buffer cleanup.
                if env.exception_check() {
                    env.exception_clear();
                }
                let zeros = vec![0i8; value.len()];
                bytes.set_region(env, 0, &zeros)?;
                let result = match result {
                    Ok(value) => value.l()?,
                    Err(error) => return Err(error),
                };
                let array = env.cast_local::<JByteArray>(result)?;
                let output = Zeroizing::new(env.convert_byte_array(&array)?);
                array.set_region(env, 0, &vec![0i8; output.len()])?;
                Ok(output)
            })
            .map_err(|_| ImportError::new(0, "storage", "secure_storage_failed"))
    }
}
impl ProfileCipher for AndroidCipher {
    fn seal(&self, id: Uuid, value: &[u8]) -> Result<Vec<u8>, ImportError> {
        self.crypt(id, value, true).map(|v| v.to_vec())
    }
    fn open(&self, id: Uuid, value: &[u8]) -> Result<Zeroizing<Vec<u8>>, ImportError> {
        self.crypt(id, value, false)
    }
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeInitializeChainCrypto<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    codec: JObject<'local>,
) -> jboolean {
    with_jni_env(&mut environment, |env| {
        if CIPHER.get().is_some() {
            return JNI_TRUE;
        }
        let Ok(vm) = env.get_java_vm() else {
            return JNI_FALSE;
        };
        let Ok(object) = env.new_global_ref(codec) else {
            return JNI_FALSE;
        };
        if CIPHER.set(AndroidCipher { vm, object }).is_ok() {
            JNI_TRUE
        } else {
            JNI_FALSE
        }
    })
}
pub(crate) fn prepare(
    parent: &Path,
    profile: &Profile,
) -> Result<Option<usque_transport::GateSelection>, String> {
    if profile.chain_enabled()
        && profile.custom_chain().is_none()
        && let Some(country) = &profile.vpn_gate.country
    {
        return Ok(Some(usque_transport::GateSelection::Country(Box::new(
            usque_transport::CountrySelection {
                target: usque_core::vpngate::country::CountryTarget {
                    country: country.clone(),
                    data_plane: profile.data_plane,
                    history: node_history().clone(),
                },
                store: usque_core::vpngate::CatalogueStore::new(parent),
            },
        ))));
    }
    Ok(prepare_node(parent, profile)?.map(Into::into))
}

/// One exit with its configuration and credentials.
pub(crate) fn prepare_node(
    parent: &Path,
    profile: &Profile,
) -> Result<
    Option<(
        usque_core::vpngate::ServerSummary,
        usque_core::vpngate::PreparedProfile,
    )>,
    String,
> {
    if !profile.chain_enabled() {
        return Ok(None);
    }
    if profile.custom_chain().is_none() {
        return profile
            .vpn_gate
            .selection
            .as_ref()
            .ok_or_else(|| "Missing chain selection".to_owned())
            .and_then(|s| {
                usque_core::vpngate::CatalogueStore::new(parent)
                    .load_selection(s)
                    .map_err(|_| "Invalid chain selection".to_owned())
            })
            .and_then(|(server, prepared)| {
                if prepared.supports_data_plane(profile.data_plane) {
                    Ok(Some((server, prepared)))
                } else {
                    Err("Selected chain protocol is unavailable in this mode".to_owned())
                }
            });
    }
    let cipher = CIPHER.get().ok_or("Chain secure storage is unavailable")?;
    let result = usque_core::chain_exit::prepare_selection(parent, profile, cipher)
        .map_err(|e| e.to_string())?;
    #[cfg(feature = "wireguard")]
    let result = {
        let mut result = result;
        if let Some((_, prepared)) = result.as_mut() {
            prepared.proton_selection = proton_selection()
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            usque_transport::proton_vpn::attach(parent, profile_cipher()?, prepared)
                .map_err(|_| "Proton encrypted session unavailable")?;
        }
        result
    };
    if !cfg!(feature = "wireguard")
        && result.as_ref().is_some_and(|(_, p)| {
            p.summary
                .as_ref()
                .is_some_and(|s| s.protocol == usque_core::chain_exit::ChainProtocol::Wireguard)
        })
    {
        return Err("WireGuard is unavailable".into());
    }
    Ok(result)
}
pub(crate) fn command(
    path: &Path,
    request: usque_core::chain_exit::ChainProfileRequest,
    status: &usque_core::vpngate::GateStatus,
) -> Result<String, String> {
    let parent = path.parent().ok_or("Invalid configuration path")?;
    let config_store = usque_core::storage::ConfigStore::new(path);
    // Serialize retained-reference inspection with settings commits in both
    // Android processes. Lock ordering is always configuration then library.
    let _guard = config_store
        .lock_exclusive()
        .map_err(|_| "Configuration is busy")?;
    let config = config_store.load().map_err(|_| "Invalid configuration")?;
    let mut retained = usque_core::scenarios::retained_chain_profiles(&config);
    if let Some(profile) = &status.current_profile {
        retained.push(profile.id);
    }
    let cipher = CIPHER.get().ok_or("Chain secure storage is unavailable")?;
    let result = usque_core::chain_exit::profile_command(parent, cipher, request, &retained);
    serde_json::to_string(&result).map_err(|_| "Chain response failed".into())
}

pub(crate) fn scenario_dependency_revision(
    parent: &Path,
    selection: &usque_core::chain_exit::ChainExitSettings,
) -> Result<String, String> {
    let cipher = CIPHER.get().ok_or("SCENARIO_DEPENDENCY_UNAVAILABLE")?;
    selected_dependency_revision(
        &usque_core::chain_exit::store::ChainProfileStore::new(parent, cipher),
        selection,
    )
}

fn selected_dependency_revision(
    store: &usque_core::chain_exit::store::ChainProfileStore<'_>,
    selection: &usque_core::chain_exit::ChainExitSettings,
) -> Result<String, String> {
    let (profile, _, _) = store
        .load(selection)
        .map_err(|_| "SCENARIO_DEPENDENCY_UNAVAILABLE")?;
    let metadata = (profile.id, profile.revision, profile.edit_revision);
    serde_json::to_string(&metadata).map_err(|_| "SCENARIO_DEPENDENCY_UNAVAILABLE".into())
}

#[cfg(test)]
mod scenario_tests {
    use super::*;
    use usque_core::chain_exit::{ChainSource, ImportSecrets, store::ChainProfileStore};

    struct Cipher {
        unreadable: Option<Uuid>,
    }
    impl ProfileCipher for Cipher {
        fn seal(&self, _: Uuid, value: &[u8]) -> Result<Vec<u8>, ImportError> {
            Ok(value.to_vec())
        }
        fn open(&self, id: Uuid, value: &[u8]) -> Result<Zeroizing<Vec<u8>>, ImportError> {
            if Some(id) == self.unreadable {
                return Err(ImportError::new(0, "storage", "unreadable"));
            }
            Ok(Zeroizing::new(value.to_vec()))
        }
    }

    #[test]
    fn scene_dependency_ignores_unrelated_unreadable_exit_but_checks_selected_revision() {
        let directory = tempfile::tempdir().unwrap();
        let cipher = Cipher { unreadable: None };
        let store = ChainProfileStore::new(directory.path(), &cipher);
        let secrets = || ImportSecrets {
            proxy: Some(
                serde_json::from_value(serde_json::json!({
                    "host":"proxy.example", "port":1080, "auth_mode":"none",
                    "dns_servers":["1.1.1.1"], "dns_transport":"auto"
                }))
                .unwrap(),
            ),
            configuration: String::new(),
            username: String::new(),
            password: String::new(),
            private_key_password: String::new(),
        };
        let selected = store
            .import(ChainSource::HttpProxy, "Selected", secrets())
            .unwrap();
        let other = store
            .import(ChainSource::HttpProxy, "Other", secrets())
            .unwrap();
        let expected = selected_dependency_revision(&store, &selected.selection()).unwrap();
        let broken_other = Cipher {
            unreadable: Some(other.id),
        };
        let partial = ChainProfileStore::new(directory.path(), &broken_other);
        assert!(partial.list().is_err());
        assert_eq!(
            selected_dependency_revision(&partial, &selected.selection()).unwrap(),
            expected
        );
        assert!(selected_dependency_revision(&partial, &other.selection()).is_err());
        let renamed = store
            .rename(selected.id, selected.edit_revision, "Changed")
            .unwrap();
        assert_ne!(
            selected_dependency_revision(&store, &renamed.selection()).unwrap(),
            expected
        );
        let mut stale = renamed.selection();
        stale.revision = Some(Uuid::new_v4());
        assert!(selected_dependency_revision(&store, &stale).is_err());
    }
}
