use crate::{ControlService, ControlServiceError};
use usque_ipc::v1;
use usque_transport::firefox::{CommandRequest, CommandResponse, MAX_INPUT_BYTES};
use zeroize::Zeroizing;

impl ControlService {
    pub(crate) async fn firefox_region_command(
        &self,
        mut request: v1::FirefoxRegionRequest,
    ) -> Result<v1::FirefoxRegionResponse, ControlServiceError> {
        let input = Zeroizing::new(std::mem::take(&mut request.sensitive_input));
        if input.len() > MAX_INPUT_BYTES {
            return Ok(v1::FirefoxRegionResponse {
                metadata_json: serde_json::to_string(&CommandResponse {
                    error: Some("firefox_invalid_request".into()),
                    ..Default::default()
                })
                .map_err(ControlServiceError::configuration)?,
            });
        }
        let Some(manager) = self.firefox_manager.clone() else {
            return Ok(v1::FirefoxRegionResponse {
                metadata_json: serde_json::to_string(&CommandResponse {
                    error: Some("firefox_account_unavailable".into()),
                    ..Default::default()
                })
                .map_err(ControlServiceError::configuration)?,
            });
        };
        let command = match CommandRequest::parse(&request.command_json) {
            Ok(cmd) => cmd,
            Err(code) => {
                return Ok(v1::FirefoxRegionResponse {
                    metadata_json: serde_json::to_string(&CommandResponse {
                        error: Some(code.into()),
                        ..Default::default()
                    })
                    .map_err(ControlServiceError::configuration)?,
                });
            }
        };
        let response = manager.handle_command(command, input).await;
        Ok(v1::FirefoxRegionResponse {
            metadata_json: serde_json::to_string(&response)
                .map_err(ControlServiceError::configuration)?,
        })
    }
}
