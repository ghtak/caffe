use std::path::PathBuf;

use anyhow::Context;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Deserialize;
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct Config {
    pub private_key: Zeroizing<Vec<u8>>,
    pub public_key: Vec<u8>,
}

impl Config {
    pub fn new(private_key: impl Into<Zeroizing<Vec<u8>>>, public_key: impl Into<Vec<u8>>) -> Self {
        Self {
            private_key: private_key.into(),
            public_key: public_key.into(),
        }
    }

    pub fn generate() -> crate::Result<Self> {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519)
            .context("failed to generate Ed25519 key pair")?;
        let private_key = Zeroizing::new(key.serialize_pem());
        Ok(Self::new(
            Zeroizing::new(private_key.as_bytes().to_vec()),
            key.public_key_pem().into_bytes(),
        ))
    }
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("private_key", &"<REDACTED>")
            .field("public_key_len", &self.public_key.len())
            .finish()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct FileConfig {
    pub key_path: PathBuf,
    pub public_key_path: PathBuf,
}

impl FileConfig {
    pub fn new(key_path: impl Into<PathBuf>, public_key_path: impl Into<PathBuf>) -> Self {
        Self {
            key_path: key_path.into(),
            public_key_path: public_key_path.into(),
        }
    }

    pub fn load(&self) -> crate::Result<Config> {
        let private_key = Zeroizing::new(std::fs::read(&self.key_path)?);
        let public_key = std::fs::read(&self.public_key_path)?;
        Ok(Config::new(private_key, public_key))
    }

    pub fn save(&self, config: &Config) -> crate::Result<()> {
        if self.key_path == self.public_key_path {
            return Err(crate::Error::InvalidParameter(
                "private and public key paths must differ".into(),
            ));
        }
        for path in [&self.key_path, &self.public_key_path] {
            if let Some(parent) = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
            {
                std::fs::create_dir_all(parent)?;
            }
        }
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut private_key = options.open(&self.key_path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            private_key.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        use std::io::Write;
        private_key.write_all(&config.private_key)?;
        std::fs::write(&self.public_key_path, &config.public_key)?;
        Ok(())
    }
}

impl TryFrom<FileConfig> for Config {
    type Error = crate::Error;
    fn try_from(config: FileConfig) -> Result<Self, Self::Error> { config.load() }
}

#[derive(Clone, Deserialize)]
pub struct Base64Config {
    pub private_key: Zeroizing<String>,
    pub public_key: String,
}

impl Base64Config {
    pub fn new(private_key: impl Into<String>, public_key: impl Into<String>) -> Self {
        Self {
            private_key: Zeroizing::new(private_key.into()),
            public_key: public_key.into(),
        }
    }

    pub fn load(&self) -> crate::Result<Config> {
        let private_key = Zeroizing::new(
            STANDARD
                .decode(self.private_key.trim())
                .context("failed to decode base64 Ed25519 private key")?,
        );
        let public_key = STANDARD
            .decode(self.public_key.trim())
            .context("failed to decode base64 Ed25519 public key")?;
        Ok(Config::new(private_key, public_key))
    }

    pub fn from_config(config: &Config) -> Self {
        Self {
            private_key: Zeroizing::new(STANDARD.encode(&*config.private_key)),
            public_key: STANDARD.encode(&config.public_key),
        }
    }
}

impl std::fmt::Debug for Base64Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Base64Config")
            .field("private_key", &"<REDACTED>")
            .field("public_key_len", &self.public_key.len())
            .finish()
    }
}

impl TryFrom<Base64Config> for Config {
    type Error = crate::Error;
    fn try_from(config: Base64Config) -> Result<Self, Self::Error> { config.load() }
}

#[cfg(test)]
mod tests {
    mod contract {
        use super::super::*;

        #[test]
        fn loads_private_key_path() {
            let config: FileConfig = crate::config::load_str(
                "key_path = 'private.pem'\npublic_key_path = 'public.pem'",
                config::FileFormat::Toml,
                None,
            )
            .unwrap();
            assert_eq!(config.key_path, std::path::Path::new("private.pem"));
        }

        #[test]
        fn generates_matching_ed25519_pem_keys() {
            let dir = crate::test_support::TestDir::new("ed25519").unwrap();
            let files = FileConfig::new(
                dir.path().join("private.pem"),
                dir.path().join("public.pem"),
            );
            std::fs::write(&files.key_path, "old private key").unwrap();
            std::fs::write(&files.public_key_path, "old public key").unwrap();
            let generated = Config::generate().unwrap();
            files.save(&generated).unwrap();
            let loaded = files.load().unwrap();
            let private_pem = std::str::from_utf8(&loaded.private_key).unwrap();
            let key = rcgen::KeyPair::from_pem(private_pem).unwrap();
            // Existing files contain the generated matching PEM keys.
            assert_eq!(key.algorithm(), &rcgen::PKCS_ED25519);
            assert_eq!(key.public_key_pem().as_bytes(), loaded.public_key);
            assert_eq!(*loaded.private_key, *generated.private_key);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    std::fs::metadata(&files.key_path)
                        .unwrap()
                        .permissions()
                        .mode()
                        & 0o777,
                    0o600
                );
            }
        }

        #[test]
        fn rejects_identical_key_paths() {
            let files = FileConfig::new("key.pem", "key.pem");
            assert!(matches!(
                files.save(&Config::generate().unwrap()),
                Err(crate::Error::InvalidParameter(_))
            ));
        }

        #[test]
        fn base64_round_trip_and_debug_redact_private_key() {
            let key = Config::generate().unwrap();
            let encoded = Base64Config::from_config(&key);
            let loaded = encoded.load().unwrap();
            assert_eq!(*loaded.private_key, *key.private_key);
            assert_eq!(loaded.public_key, key.public_key);
            assert!(!format!("{key:?}").contains(std::str::from_utf8(&key.private_key).unwrap()));
            assert!(!format!("{encoded:?}").contains(encoded.private_key.as_str()));
        }
    }

    mod edge {
        use super::super::*;
        #[test]
        fn rejects_invalid_base64_keys() {
            assert!(Base64Config::new("!", "a2V5").load().is_err());
            assert!(Base64Config::new("a2V5", "!").load().is_err());
        }
    }
}
