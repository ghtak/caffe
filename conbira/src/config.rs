use std::path::Path;

use crate::error::ResultExt as _;

#[derive(serde::Deserialize, Debug, Clone)]
pub struct Config {
    pub trace: espr::tracing::Config,
    pub database: espr::sqlxdb::Config,
    pub cache: espr::cache::Config,
    pub http: espr::http::Config,
    pub tls: Option<espr::tls::Base64Config>,
    pub auth: crate::app::auth::Config,
    pub file_asset: crate::app::file_asset::config::Config,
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
        config.auth.validate()?;
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use super::super::Config;

        #[test]
        fn session_only_deployment_loads_secrets_without_database_or_keys() -> anyhow::Result<()> {
            const MARKER: &str = "CAFFE_DEPLOY_CONFIG_TEST";
            if std::env::var_os(MARKER).is_some() {
                let dir = tempfile::tempdir()?;
                let path = dir.path().join("config.toml");
                let env = dir.path().join("settings.env");
                let mut settings: toml::Table = toml::from_str(include_str!("../config.toml"))?;
                settings["auth"].as_table_mut().unwrap().remove("jwt");
                std::fs::write(&path, toml::to_string(&settings)?)?;
                std::fs::write(
                    &env,
                    "CONBIRA_HTTP__BIND_ADDR=127.0.0.1:19090\nCONBIRA_FILE_ASSET__S3__SECRET_ACCESS_KEY=test-secret\n",
                )?;
                let config = Config::load(&path, Some(&env))?;

                // Process values override the env file, which overrides TOML.
                assert_eq!(config.http.bind_addr.to_string(), "127.0.0.1:19091");
                assert_eq!(
                    config.file_asset.s3.secret_access_key.as_str(),
                    "test-secret"
                );
                assert!(config.auth.jwt.is_none());
                assert!(config.auth.session.is_some());
                println!("verified deployment configuration");
                return Ok(());
            }

            let mut command = std::process::Command::new(std::env::current_exe()?);
            for (key, _) in std::env::vars_os() {
                if key.to_string_lossy().starts_with("CONBIRA_") {
                    command.env_remove(key);
                }
            }
            let output = command.args(["--exact", "config::tests::contract::session_only_deployment_loads_secrets_without_database_or_keys", "--nocapture"])
            .env(MARKER, "1")
            .env("CONBIRA_HTTP__BIND_ADDR", "127.0.0.1:19091")
            .output()?;
            // Confirm the isolated process executed the assertions.
            assert!(
                output.status.success()
                    && String::from_utf8_lossy(&output.stdout)
                        .contains("verified deployment configuration"),
                "{output:?}"
            );
            Ok(())
        }

        #[test]
        fn tls_environment_settings_are_optional_and_decoded() {
            const MARKER: &str = "CAFFE_TLS_CONFIG_TEST";
            if let Ok(mode) = std::env::var(MARKER) {
                let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures/config.toml");
                let config = Config::load(&path, Some(std::path::Path::new("missing.env")));
                match mode.as_str() {
                    "absent" => assert!(config.unwrap().tls.is_none()),
                    "present" => {
                        let config = config.unwrap();
                        let keys = config.auth.jwt.unwrap().ed25519.load().unwrap();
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
                    "config::tests::contract::tls_environment_settings_are_optional_and_decoded",
                ]);
                for (key, _) in std::env::vars_os() {
                    if key.to_string_lossy().starts_with("CONBIRA_") {
                        command.env_remove(key);
                    }
                }
                command.env(MARKER, mode);
                if matches!(mode, "present" | "partial") {
                    command.env("CONBIRA_TLS__CERT_CHAIN", "Y2VydGlmaWNhdGU=");
                }
                if mode == "present" {
                    command.env("CONBIRA_TLS__PRIVATE_KEY", "cHJpdmF0ZSBrZXk=");
                    command.env(
                        "CONBIRA_AUTH__JWT__ED25519__PRIVATE_KEY",
                        "cHJpdmF0ZSBrZXk=",
                    );
                    command.env("CONBIRA_AUTH__JWT__ED25519__PUBLIC_KEY", "cHVibGljIGtleQ==");
                }
                // Configuration is loaded in a process with isolated
                // environment variables.
                assert!(command.status().unwrap().success(), "mode: {mode}");
            }
        }
    }
}
