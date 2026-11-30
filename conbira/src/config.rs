use std::path::Path;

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
    pub kms: Option<espr::kms::Config>,
    pub argon2: espr::hash::argon2::Config,
    pub auth: crate::app::auth::Config,
    pub file_asset: crate::app::file_asset::config::Config,
}

impl Config {
    pub fn load(path: &Path, env_file: Option<&Path>) -> crate::Result<Self> {
        let env_file = env_file.unwrap_or_else(|| Path::new(".env"));
        match dotenvy::from_path(env_file) {
            Ok(_) => Ok(()),
            Err(dotenvy::Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok(())
            }
            Err(error) => Err(crate::Error::internal("Failed to load environment file")
                .at(crate::here!())
                .cause(error)),
        }?;
        espr::config::load(path, Some("CONBIRA"))
            .map_err_internal("Failed to load configuration", crate::here!())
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
            let config = espr::config::load::<super::Config>(path, Some("CONBIRA"));
            match mode.as_str() {
                "absent" => assert!(config.unwrap().tls.is_none()),
                "present" => {
                    let config = config.unwrap();
                    let kms = config.kms.as_ref().unwrap();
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
                _ => unreachable!(),
            }
            return;
        }

        for mode in ["absent", "present", "partial"] {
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
            if mode != "absent" {
                command.env("CONBIRA_TLS__CERT_CHAIN", "Y2VydGlmaWNhdGU=");
            }
            if mode == "present" {
                command.env("CONBIRA_TLS__PRIVATE_KEY", "cHJpdmF0ZSBrZXk=");
                command.env("CONBIRA_ED25519__PRIVATE_KEY", "cHJpdmF0ZSBrZXk=");
                command.env("CONBIRA_ED25519__PUBLIC_KEY", "cHVibGljIGtleQ==");
                command.env(
                    "CONBIRA_KMS__KEYS",
                    "test-kek-2026-01:AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=",
                );
                command.env("CONBIRA_KMS__PRIMARY_KEK_ID", "test-kek-2026-01");
            }
            // Configuration is loaded in a process with isolated environment
            // variables.
            assert!(command.status().unwrap().success(), "mode: {mode}");
        }
    }
}
