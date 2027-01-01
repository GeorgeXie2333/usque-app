use crate::{ControlService, ControlServiceError};
use usque_core::exit_region::cover::{
    MAX_COVER_FILE_BYTES, RegionCoverStore, clear_cover_references, handle_cover_command,
};
use usque_ipc::v1;
use zeroize::Zeroizing;

impl ControlService {
    pub(crate) async fn region_cover_command(
        &self,
        mut request: v1::RegionCoverRequest,
    ) -> Result<v1::RegionCoverResponse, ControlServiceError> {
        let bytes = Zeroizing::new(std::mem::take(&mut request.file_bytes));
        if bytes.len() > MAX_COVER_FILE_BYTES {
            return Ok(v1::RegionCoverResponse {
                response_json: r#"{"error":"REGION_COVER_TOO_LARGE"}"#.to_owned(),
            });
        }
        let _mutation = self.mutation_lock.lock().await;
        let profile_dir = self.profile_dir.clone();
        let command_json = request.command_json;
        let (response_json, deleted_id) = tokio::task::spawn_blocking(move || {
            let store = RegionCoverStore::new(&profile_dir);
            handle_cover_command(&store, &command_json, &bytes)
        })
        .await
        .map_err(|error| ControlServiceError::PersistenceWorker(error.to_string()))?;

        if let Some(deleted_id) = deleted_id {
            let _ = self
                .update_config(move |config| {
                    clear_cover_references(config, deleted_id);
                    Ok(())
                })
                .await;
        }
        Ok(v1::RegionCoverResponse { response_json })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::MemoryVault;
    use std::sync::Arc;
    use usque_core::exit_region::{ExitRegionSettings, RegionCarrierMode};
    use usque_core::storage::ConfigStore;
    use uuid::Uuid;

    #[tokio::test]
    async fn region_cover_rpc_imports_deletes_clears_references_and_wipes_on_clear_data() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().join("config.json"));
        let svc = ControlService::open_with_vault(store.clone(), Arc::new(MemoryVault::default()))
            .unwrap();

        let imported = svc
            .region_cover_command(v1::RegionCoverRequest {
                command_json: r#"{"action":"import","name":"warm.hex"}"#.into(),
                file_bytes: b"repeat=2\n15:deadbeef\n".to_vec(),
            })
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_str(&imported.response_json).unwrap();
        let id = Uuid::parse_str(value["cover"]["id"].as_str().unwrap()).unwrap();
        assert_eq!(value["cover"]["display_name"], "warm.hex");
        assert_eq!(value["cover"]["packet_count"], 1);
        assert_eq!(value["cover"]["duration_ms"], 30);

        // Attach cover_id to network exit_region, then delete it and verify reference clears.
        svc.update_config(move |config| {
            config.network.exit_region = Some(Box::new(ExitRegionSettings {
                enabled: true,
                country: "US".into(),
                carrier: RegionCarrierMode::AutoH2Fallback,
                near_edge_pin: false,
                grease_probes: 3,
                cover_id: Some(id),
                ..Default::default()
            }));
            Ok(())
        })
        .await
        .unwrap();

        let deleted = svc
            .region_cover_command(v1::RegionCoverRequest {
                command_json: format!(r#"{{"action":"delete","id":"{id}"}}"#),
                file_bytes: Vec::new(),
            })
            .await
            .unwrap();
        assert!(deleted.response_json.contains(r#""deleted":true"#));
        let config = svc.config_snapshot().await;
        assert_eq!(config.network.exit_region.as_ref().unwrap().cover_id, None);

        // Import another cover and verify clear_all_data removes the cover store.
        let again = svc
            .region_cover_command(v1::RegionCoverRequest {
                command_json: r#"{"action":"import","name":"wipe.bin"}"#.into(),
                file_bytes: vec![1, 2, 3, 4],
            })
            .await
            .unwrap();
        assert!(again.response_json.contains("wipe.bin"));
        assert!(RegionCoverStore::new(dir.path()).root().exists());
        svc.clear_all_data(true).await.unwrap();
        assert!(!RegionCoverStore::new(dir.path()).root().exists());
    }
}
