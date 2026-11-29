use serde::Deserialize;
use zeroize::Zeroizing;

/// KEK configuration for the key management service.
#[derive(Deserialize)]
pub struct Config {
    pub keys: Zeroizing<String>,
    pub primary_version: String,
}

impl Config {
    pub fn new(keys: String, primary_version: impl Into<String>) -> Self {
        Self {
            keys: Zeroizing::new(keys),
            primary_version: primary_version.into(),
        }
    }
}
