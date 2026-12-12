use espr::validate::Validate as _;

use crate::error::ResultExt as _;
use crate::{Code, Error, Result};

/// Application components stored in the database; bootstrap settings are
/// external.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Component {
    Cache,
    Http,
    Tls,
    Jwt,
    Ed25519,
    Argon2,
    Auth,
    FileAsset,
}

impl Component {
    pub const ALL: [Self; 8] = [
        Self::Cache,
        Self::Http,
        Self::Jwt,
        Self::Ed25519,
        Self::Argon2,
        Self::Auth,
        Self::FileAsset,
        Self::Tls,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Tls => "tls",
            Self::Jwt => "jwt",
            Self::Ed25519 => "ed25519",
            Self::Cache => "cache",
            Self::Argon2 => "argon2",
            Self::Auth => "auth",
            Self::FileAsset => "file_asset",
        }
    }

    pub fn is_required(self) -> bool { !matches!(self, Self::Tls) }

    pub fn requires_encryption(self) -> bool {
        matches!(
            self,
            Self::Cache | Self::Tls | Self::Ed25519 | Self::Auth | Self::FileAsset
        )
    }

    pub fn validate(self, value: &str) -> Result<()> {
        fn parse<T: serde::de::DeserializeOwned>(value: &str) -> Result<T> {
            espr::config::load_str(value, config::FileFormat::Toml, None).map_err_code(
                Code::InvalidRequest,
                "Invalid component TOML configuration",
                crate::here!(),
            )
        }
        match self {
            Self::Http => {
                parse::<espr::http::Config>(value)?;
            }
            Self::Tls => {
                parse::<espr::tls::Base64Config>(value)?;
            }
            Self::Jwt => {
                parse::<espr::jwt::Config>(value)?;
            }
            Self::Ed25519 => {
                parse::<espr::jwt::ed25519::Base64Config>(value)?;
            }
            Self::Cache => {
                parse::<espr::cache::Config>(value)?;
            }
            Self::Argon2 => {
                parse::<espr::hash::argon2::Config>(value)?;
            }
            Self::Auth => {
                let config: crate::app::auth::Config = parse(value)?;
                if let Some(oidc) = config.google_oidc {
                    oidc.validate()?;
                }
            }
            Self::FileAsset => {
                parse::<crate::app::file_asset::config::Config>(value)?;
            }
        }
        Ok(())
    }
}

impl std::str::FromStr for Component {
    type Err = Error;
    fn from_str(key: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|component| component.as_str() == key)
            .ok_or_else(|| {
                Error::new(
                    Code::InvalidRequest,
                    format!("Unknown or external configuration key: {key}"),
                )
                .at(crate::here!())
            })
    }
}
