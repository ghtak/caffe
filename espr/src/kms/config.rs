use serde::Deserialize;
use zeroize::Zeroizing;

/// KEK configuration for the key management service.
#[derive(Clone, Deserialize)]
pub struct Config {
    pub keys: Zeroizing<String>,
    pub primary_kek_id: String,
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("keys", &"<REDACTED>")
            .field("primary_kek_id", &self.primary_kek_id)
            .finish()
    }
}

impl Config {
    pub fn new(keys: String, primary_kek_id: impl Into<String>) -> Self {
        Self {
            keys: Zeroizing::new(keys),
            primary_kek_id: primary_kek_id.into(),
        }
    }
}
