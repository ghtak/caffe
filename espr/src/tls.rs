use std::path::PathBuf;

use anyhow::Context;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct Config {
    pub cert_chain: Vec<u8>,
    pub private_key: Zeroizing<Vec<u8>>,
}

impl Config {
    pub fn new(cert_chain: impl Into<Vec<u8>>, private_key: impl Into<Zeroizing<Vec<u8>>>) -> Self {
        Self {
            cert_chain: cert_chain.into(),
            private_key: private_key.into(),
        }
    }

    pub fn generate_self_signed(subject_alt_names: &[&str]) -> crate::Result<Self> {
        let names: Vec<String> = subject_alt_names.iter().map(|s| s.to_string()).collect();
        let rcgen::CertifiedKey { cert, signing_key } =
            rcgen::generate_simple_self_signed(names)
                .context("failed to generate TLS certificate")?;

        Ok(Self::new(
            cert.pem().into_bytes(),
            signing_key.serialize_pem().into_bytes(),
        ))
    }
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("cert_chain_len", &self.cert_chain.len())
            .field("private_key", &"<REDACTED>")
            .finish()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct FileConfig {
    pub cert_path: PathBuf,
    pub key_path: PathBuf,
}

impl FileConfig {
    pub fn new(cert_path: impl Into<PathBuf>, key_path: impl Into<PathBuf>) -> Self {
        Self {
            cert_path: cert_path.into(),
            key_path: key_path.into(),
        }
    }

    /// 파일에서 읽어 Config 변환
    pub fn load(&self) -> crate::Result<Config> {
        let cert = std::fs::read(&self.cert_path)?;
        let key = std::fs::read(&self.key_path)?;
        Ok(Config::new(cert, key))
    }

    pub fn save(&self, config: &Config) -> crate::Result<()> {
        if self.cert_path == self.key_path {
            return Err(crate::Error::InvalidParameter(
                "certificate and private key paths must differ".into(),
            ));
        }
        if let Some(parent) = self.cert_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if let Some(parent) = self.key_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        std::fs::write(&self.cert_path, &config.cert_chain)?;

        #[cfg(unix)]
        {
            use std::io::Write;
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&self.key_path)?;
            file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            file.write_all(&config.private_key)?;
        }

        #[cfg(not(unix))]
        {
            std::fs::write(&self.key_path, &*config.private_key)?;
        }

        Ok(())
    }
}

impl TryFrom<FileConfig> for Config {
    type Error = crate::Error;

    fn try_from(file_cfg: FileConfig) -> Result<Self, Self::Error> { file_cfg.load() }
}

#[derive(Clone, Deserialize)]
pub struct Base64Config {
    pub cert_chain: String,
    pub private_key: Zeroizing<String>,
}

impl Base64Config {
    pub fn new(cert_chain: impl Into<String>, private_key: impl Into<String>) -> Self {
        Self {
            cert_chain: cert_chain.into(),
            private_key: Zeroizing::new(private_key.into()),
        }
    }

    pub fn load(&self) -> crate::Result<Config> {
        let cert = STANDARD
            .decode(self.cert_chain.trim())
            .context("failed to decode base64 cert_chain")?;

        let key = Zeroizing::new(
            STANDARD
                .decode(self.private_key.trim())
                .context("failed to decode base64 private_key")?,
        );

        Ok(Config::new(cert, key))
    }

    pub fn from_config(config: &Config) -> Self {
        Self {
            cert_chain: STANDARD.encode(&config.cert_chain),
            private_key: Zeroizing::new(STANDARD.encode(&*config.private_key)),
        }
    }
}

impl std::fmt::Debug for Base64Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Base64Config")
            .field("cert_chain_len", &self.cert_chain.len())
            .field("private_key", &"<REDACTED>")
            .finish()
    }
}

impl TryFrom<Base64Config> for Config {
    type Error = crate::Error;

    fn try_from(b64_cfg: Base64Config) -> Result<Self, Self::Error> { b64_cfg.load() }
}

#[cfg(test)]
mod tests {
    mod contract {
        use super::super::*;

        #[test]
        fn generates_and_overwrites_pem_files() {
            let dir = crate::test_support::TestDir::new("tls").unwrap();
            let files = FileConfig::new(dir.path().join("cert.pem"), dir.path().join("key.pem"));
            std::fs::write(&files.cert_path, "old certificate").unwrap();
            std::fs::write(&files.key_path, "old key").unwrap();

            let config = Config::generate_self_signed(&["localhost", "127.0.0.1"]).unwrap();
            files.save(&config).unwrap();
            // Existing files contain the generated certificate and private key.
            assert!(
                std::fs::read_to_string(&files.cert_path)
                    .unwrap()
                    .contains("BEGIN CERTIFICATE")
            );
            assert!(
                std::fs::read_to_string(&files.key_path)
                    .unwrap()
                    .contains("BEGIN PRIVATE KEY")
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                // The private key remains restricted to its owner.
                assert_eq!(
                    std::fs::metadata(&files.key_path)
                        .unwrap()
                        .permissions()
                        .mode()
                        & 0o777,
                    0o600
                );
            }
            let loaded = files.load().unwrap();
            assert_eq!(loaded.cert_chain, config.cert_chain);
            assert_eq!(*loaded.private_key, *config.private_key);
        }

        #[test]
        fn base64_round_trip_preserves_certificate_and_key() {
            let config = Config::generate_self_signed(&["localhost"]).unwrap();
            let encoded = Base64Config::from_config(&config);
            let decoded = encoded.load().unwrap();
            // Decoding restores both original PEM values.
            assert_eq!(decoded.cert_chain, config.cert_chain);
            assert_eq!(*decoded.private_key, *config.private_key);
        }

        #[test]
        fn debug_output_redacts_private_keys() {
            let config = Config::new(b"cert".to_vec(), b"secret-key".to_vec());
            let encoded = Base64Config::from_config(&config);
            // Debug output never includes the plaintext or encoded private key.
            assert!(!format!("{config:?}").contains("secret-key"));
            assert!(!format!("{encoded:?}").contains(encoded.private_key.as_str()));
        }
    }

    mod edge {
        use super::super::*;

        #[test]
        fn rejects_identical_file_paths_without_overwriting() {
            let dir = crate::test_support::TestDir::new("tls-same-path").unwrap();
            let path = dir.path().join("tls.pem");
            std::fs::write(&path, "original").unwrap();
            let files = FileConfig::new(&path, &path);
            let config = Config::new(b"cert".to_vec(), b"key".to_vec());
            // Identical paths are rejected before modifying the existing file.
            assert!(matches!(
                files.save(&config),
                Err(crate::Error::InvalidParameter(_))
            ));
            assert_eq!(std::fs::read_to_string(path).unwrap(), "original");
        }

        #[test]
        fn rejects_invalid_base64_certificate_or_key() {
            // Invalid input in either field cannot be loaded.
            assert!(Base64Config::new("!", "a2V5").load().is_err());
            assert!(Base64Config::new("Y2VydA==", "!").load().is_err());
        }
    }
}
