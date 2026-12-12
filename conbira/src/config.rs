pub mod component;

use std::path::Path;

use component::Component;

use crate::app::db::DatabaseExt as _;
use crate::error::ResultExt as _;

#[derive(serde::Deserialize, Debug, Clone)]
pub struct Config {
    pub trace: espr::tracing::Config,
    pub database: espr::sqlxdb::Config,
    pub cache: espr::cache::Config,
    pub http: espr::http::Config,
    pub tls: Option<espr::tls::Base64Config>,
    pub jwt: espr::jwt::Config,
    pub ed25519: espr::jwt::ed25519::Base64Config,
    pub kms: crate::key_management::Config,
    pub argon2: espr::hash::argon2::Config,
    pub auth: crate::app::auth::Config,
    pub file_asset: crate::app::file_asset::config::Config,
}

#[derive(serde::Deserialize, Debug, Clone)]
pub struct BootstrapConfig {
    pub trace: espr::tracing::Config,
    pub database: espr::sqlxdb::Config,
    pub kms: crate::key_management::Config,
}

impl BootstrapConfig {
    pub fn load(path: &Path, env_file: Option<&Path>) -> crate::Result<Self> {
        load_env(env_file)?;
        let config: Self = espr::config::load(path, Some("CONBIRA"))
            .map_err_internal("Failed to load bootstrap configuration", crate::here!())?;
        config.kms.create_service()?;
        Ok(config)
    }

    /// Load required application components from the database.
    pub async fn load_database(self) -> crate::Result<Config> {
        let deks = self.kms.create_service()?;
        let db = espr::sqlxdb::Database::<sqlx::Postgres>::new(&self.database)
            .await
            .map_err_internal("Failed to initialize database", crate::here!())?;
        let service = crate::app_config::ConfigService::new(&deks);
        db.with_conn_here(crate::here!(), async |handle| {
            async fn read<T: serde::de::DeserializeOwned>(
                service: &crate::app_config::ConfigService<'_>,
                handle: &mut espr::sqlxdb::Handle<'_, sqlx::Postgres>,
                component: Component,
            ) -> crate::Result<Option<T>> {
                let key = component.as_str();
                match service.get(handle, key).await? {
                    Some(value) => espr::config::load_str(&value, config::FileFormat::Toml, None)
                        .map(Some)
                        .map_err_internal(
                            format!("Invalid stored configuration: {key}"),
                            crate::here!(),
                        ),
                    None if component.is_required() => Err(crate::Error::new(
                        crate::Code::InvalidConfiguration,
                        format!("Missing stored configuration: {key}"),
                    )
                    .at(crate::here!())),
                    None => Ok(None),
                }
            }
            macro_rules! required {
                ($component:ident) => {
                    read(&service, handle, Component::$component)
                        .await?
                        .ok_or_else(|| {
                            crate::Error::new(
                                crate::Code::InvalidConfiguration,
                                format!(
                                    "Missing stored configuration: {}",
                                    Component::$component.as_str()
                                ),
                            )
                            .at(crate::here!())
                        })?
                };
            }
            Ok(Config {
                trace: self.trace,
                database: self.database,
                kms: self.kms,
                cache: required!(Cache),
                http: required!(Http),
                tls: read(&service, handle, Component::Tls).await?,
                jwt: required!(Jwt),
                ed25519: required!(Ed25519),
                argon2: required!(Argon2),
                auth: required!(Auth),
                file_asset: required!(FileAsset),
            })
        })
        .await
    }
}

fn load_env(env_file: Option<&Path>) -> crate::Result<()> {
    let env_file = env_file.unwrap_or_else(|| Path::new(".env"));
    match dotenvy::from_path(env_file) {
        Ok(_) => Ok(()),
        Err(dotenvy::Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(crate::Error::internal("Failed to load environment file")
            .at(crate::here!())
            .cause(error)),
    }
}

impl Config {
    pub fn load(path: &Path, env_file: Option<&Path>) -> crate::Result<Self> {
        load_env(env_file)?;
        let config: Self = espr::config::load(path, Some("CONBIRA"))
            .map_err_internal("Failed to load configuration", crate::here!())?;
        config.kms.create_service()?;
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn tls_environment_settings_are_optional_and_decoded() {
        const MARKER: &str = "CAFFE_TLS_CONFIG_TEST";
        if let Ok(mode) = std::env::var(MARKER) {
            let path =
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/config.toml");
            let config = espr::config::load::<super::Config>(&path, Some("CONBIRA"));
            match mode.as_str() {
                "absent" => assert!(config.unwrap().tls.is_none()),
                "present" => {
                    let config = config.unwrap();
                    let crate::key_management::Config::Local(kms) = &config.kms;
                    assert_eq!(
                        &*kms.keys,
                        "test-kek-2026-01:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE="
                    );
                    assert_eq!(kms.primary_kek_id, "test-kek-2026-01");
                    assert!(!format!("{config:?}").contains(kms.keys.as_str()));
                    let keys = config.ed25519.load().unwrap();
                    assert_eq!(&*keys.private_key, b"private key");
                    assert_eq!(keys.public_key, b"public key");
                    let tls = config.tls.unwrap().load().unwrap();
                    assert_eq!(tls.cert_chain, b"certificate");
                    assert_eq!(&*tls.private_key, b"private key");
                }
                "partial" => assert!(config.is_err()),
                "missing_kms" => assert!(config.is_err()),
                "invalid_kms" => assert!(
                    super::Config::load(&path, Some(std::path::Path::new("missing.env"))).is_err()
                ),
                _ => unreachable!(),
            }
            return;
        }

        for mode in ["absent", "present", "partial", "missing_kms", "invalid_kms"] {
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            command.args([
                "--exact",
                "config::tests::tls_environment_settings_are_optional_and_decoded",
            ]);
            for (key, _) in std::env::vars_os() {
                if key.to_string_lossy().starts_with("CONBIRA_") {
                    command.env_remove(key);
                }
            }
            command.env(MARKER, mode);
            if mode != "missing_kms" {
                command.env("CONBIRA_KMS__PROVIDER", "local");
                command.env(
                    "CONBIRA_KMS__KEYS",
                    if mode == "invalid_kms" {
                        "invalid"
                    } else {
                        "test-kek-2026-01:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE="
                    },
                );
                command.env("CONBIRA_KMS__PRIMARY_KEK_ID", "test-kek-2026-01");
            }
            if matches!(mode, "present" | "partial") {
                command.env("CONBIRA_TLS__CERT_CHAIN", "Y2VydGlmaWNhdGU=");
            }
            if mode == "present" {
                command.env("CONBIRA_TLS__PRIVATE_KEY", "cHJpdmF0ZSBrZXk=");
                command.env("CONBIRA_ED25519__PRIVATE_KEY", "cHJpdmF0ZSBrZXk=");
                command.env("CONBIRA_ED25519__PUBLIC_KEY", "cHVibGljIGtleQ==");
            }
            // Configuration is loaded in a process with isolated environment
            // variables.
            assert!(command.status().unwrap().success(), "mode: {mode}");
        }
    }
}
