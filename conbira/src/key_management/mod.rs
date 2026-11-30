mod repository;
mod service;

pub use service::DekService;

/// Selects the provider responsible for protecting DEKs.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(tag = "provider", rename_all = "snake_case")]
pub enum Config {
    Local(espr::kms::Config),
}

impl Config {
    pub fn create_service(&self) -> crate::Result<DekService> {
        use crate::error::ResultExt as _;

        match self {
            Self::Local(config) => {
                let kms = espr::kms::LocalDataKeyProvider::new(config)
                    .map_err_internal("Failed to initialize KMS", crate::here!())?;
                Ok(DekService::new(kms))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_unknown_provider() {
        let config = espr::config::load_str::<super::Config>(
            "provider = 'unknown'",
            config::FileFormat::Toml,
            None,
        );
        assert!(config.is_err());
    }
}
