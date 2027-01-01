use crate::ConfigError;
use serde::{Deserialize, Serialize};
use std::{net::SocketAddr, path::PathBuf};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct StorageApiConfig {
    pub enabled: bool,
    pub bind_address: SocketAddr,
    pub content: bool,
    pub player_summaries: bool,
    pub credentials_file: PathBuf,
}
impl Default for StorageApiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            bind_address: SocketAddr::from(([127, 0, 0, 1], 8082)),
            content: false,
            player_summaries: false,
            credentials_file: "state/storage-api/clients.toml".into(),
        }
    }
}
impl StorageApiConfig {
    pub fn validate(&self) -> Result<(), ConfigError> {
        if !self.bind_address.ip().is_loopback()
            || self.bind_address.port() == 0
            || self.credentials_file.as_os_str().is_empty()
            || (self.enabled && !self.content && !self.player_summaries)
        {
            return Err(ConfigError::Invalid(
                "storage API requires loopback, a port, a credential file and an enabled resource",
            ));
        }
        Ok(())
    }
}
