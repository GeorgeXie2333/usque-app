//! Bounded JNI channel for app-scoped exit-region cover packet sequences.

use super::*;
use std::path::PathBuf;
use usque_core::exit_region::cover::{
    MAX_COVER_FILE_BYTES, RegionCoverStore, clear_cover_references, handle_cover_command,
};
use zeroize::Zeroizing;

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeRegionCover<'local>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    config_path: JString<'local>,
    command_json: JString<'local>,
    file_bytes: JByteArray<'local>,
) -> jstring {
    with_jni_env(&mut environment, |env| {
        let result = (|| -> Result<String, &'static str> {
            let length = file_bytes
                .len(env)
                .map_err(|_| "REGION_COVER_INVALID_REQUEST")?;
            if length > MAX_COVER_FILE_BYTES {
                return Err("REGION_COVER_TOO_LARGE");
            }
            let input = Zeroizing::new(
                env.convert_byte_array(&file_bytes)
                    .map_err(|_| "REGION_COVER_INVALID_REQUEST")?,
            );
            if length > 0 {
                let _ = file_bytes.set_region(env, 0, &vec![0i8; length]);
            }
            let path = PathBuf::from(
                config_path
                    .try_to_string(env)
                    .map_err(|_| "REGION_COVER_INVALID_REQUEST")?,
            );
            if !path.is_absolute()
                || path.file_name().and_then(|s| s.to_str()) != Some("profiles-v2.json")
            {
                return Err("REGION_COVER_INVALID_REQUEST");
            }
            let dir = path.parent().ok_or("REGION_COVER_INVALID_REQUEST")?;
            let raw_cmd = command_json
                .try_to_string(env)
                .map_err(|_| "REGION_COVER_INVALID_REQUEST")?;
            let store = RegionCoverStore::new(dir);
            let (response_json, deleted_id) = handle_cover_command(&store, &raw_cmd, &input);
            if let Some(deleted_id) = deleted_id {
                let config_store = ConfigStore::new(path);
                let _ =
                    config_store.update(|config| -> Result<(), usque_core::storage::StoreError> {
                        clear_cover_references(config, deleted_id);
                        Ok(())
                    });
            }
            Ok(response_json)
        })();
        let payload = match result {
            Ok(json) => json,
            Err(code) => format!(r#"{{"error":"{code}"}}"#),
        };
        env.new_string(payload)
            .map(JString::into_raw)
            .unwrap_or_default()
    })
}
