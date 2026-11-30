use espr::kms::{DataCipher, EncryptedPayload};
use espr::sqlxdb::Handle;
use sqlx::Postgres;
use zeroize::Zeroizing;

use super::repository;
use crate::error::ResultExt as _;
use crate::key_management::DekService;
use crate::{Code, Error, Result};

/// Expected protection of a configuration value.
#[derive(Clone, Copy)]
pub enum Protection<'a> {
    Plain,
    Encrypted(&'a str),
}

pub struct ConfigService<'a> {
    deks: &'a DekService,
}

impl<'a> ConfigService<'a> {
    pub fn new(deks: &'a DekService) -> Self { Self { deks } }

    pub async fn save(
        &self,
        handle: &mut Handle<'_, Postgres>,
        key: &str,
        value: &str,
        protection: Protection<'_>,
    ) -> Result<()> {
        if key.trim().is_empty() {
            return Err(
                Error::new(Code::InvalidRequest, "Configuration key must not be blank")
                    .at(crate::here!()),
            );
        }
        match protection {
            Protection::Plain => repository::save(handle, key, value, None).await,
            Protection::Encrypted(dek_id) => {
                let dek = self.deks.get(handle, dek_id).await?.ok_or_else(|| {
                    Error::new(Code::NotFound, "DEK not found").at(crate::here!())
                })?;
                let encrypted = DataCipher::encrypt(&dek, dek_id, value.as_bytes(), key.as_bytes())
                    .map_err_internal("Failed to encrypt application config", crate::here!())?;
                repository::save(handle, key, &encrypted.to_string(), Some(dek_id)).await
            }
        }
    }

    /// `encrypted` states the caller's policy, so a secret cannot be read as
    /// plaintext.
    pub async fn get(
        &self,
        handle: &mut Handle<'_, Postgres>,
        key: &str,
        encrypted: bool,
    ) -> Result<Option<Zeroizing<String>>> {
        let Some((value, dek_id)) = repository::find(handle, key).await? else {
            return Ok(None);
        };
        match (encrypted, dek_id) {
            (false, None) => Ok(Some(Zeroizing::new(value))),
            (true, Some(dek_id)) => {
                let payload: EncryptedPayload = value
                    .parse()
                    .map_err_internal("Invalid encrypted application config", crate::here!())?;
                if payload.key_id != dek_id {
                    return Err(
                        Error::internal("Application config DEK id mismatch").at(crate::here!())
                    );
                }
                let dek = self.deks.get(handle, &dek_id).await?.ok_or_else(|| {
                    Error::internal("Application config DEK not found").at(crate::here!())
                })?;
                let plain = DataCipher::decrypt(&dek, &payload, key.as_bytes())
                    .map_err_internal("Failed to decrypt application config", crate::here!())?;
                let text = std::str::from_utf8(&plain)
                    .map_err_internal("Invalid application config encoding", crate::here!())?;
                Ok(Some(Zeroizing::new(text.to_owned())))
            }
            _ => Err(Error::internal("Application config protection mismatch").at(crate::here!())),
        }
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use base64::Engine as _;
        use base64::engine::general_purpose::STANDARD;
        use espr::kms::{Config, KeyManagementService};

        use super::super::{ConfigService, Protection};
        use crate::key_management::DekService;

        #[tokio::test]
        async fn saves_and_reads_plain_and_encrypted_values() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(2, |context| async move {
                let key = STANDARD.encode([1; 32]);
                let deks = DekService::new(KeyManagementService::new(&Config::new(
                    format!("test-kek:{key}"),
                    "test-kek",
                ))?);
                let service = ConfigService::new(&deks);
                let mut conn = context.db.conn().await?;
                let mut handle = conn.handle();
                deks.create(&mut handle, "test-dek", None).await?;
                service
                    .save(&mut handle, "http.port", "8080", Protection::Plain)
                    .await?;
                service
                    .save(
                        &mut handle,
                        "secret.key",
                        "private",
                        Protection::Encrypted("test-dek"),
                    )
                    .await?;
                assert_eq!(
                    service
                        .get(&mut handle, "http.port", false)
                        .await?
                        .unwrap()
                        .as_str(),
                    "8080"
                );
                assert_eq!(
                    service
                        .get(&mut handle, "secret.key", true)
                        .await?
                        .unwrap()
                        .as_str(),
                    "private"
                );
                let (stored, id): (String, Option<String>) = sqlx::query_as(
                    "SELECT value, dek_id FROM conbira_app_configs WHERE key = 'secret.key'",
                )
                .fetch_one(handle.conn())
                .await?;
                assert!(!stored.contains("private"));
                assert_eq!(id.as_deref(), Some("test-dek"));
                assert!(service.get(&mut handle, "http.port", true).await.is_err());
                assert!(service.get(&mut handle, "secret.key", false).await.is_err());
                assert!(service.get(&mut handle, "absent", false).await?.is_none());
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn rejects_ciphertext_copied_to_another_config_key() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(2, |context| async move {
                let key = STANDARD.encode([1; 32]);
                let deks = DekService::new(KeyManagementService::new(&Config::new(format!("test-kek:{key}"), "test-kek"))?);
                let service = ConfigService::new(&deks);
                let mut conn = context.db.conn().await?;
                let mut handle = conn.handle();
                deks.create(&mut handle, "test-dek", None).await?;
                service.save(&mut handle, "secret.a", "private", Protection::Encrypted("test-dek")).await?;
                sqlx::query("INSERT INTO conbira_app_configs (key, value, dek_id) SELECT 'secret.b', value, dek_id FROM conbira_app_configs WHERE key = 'secret.a'").execute(handle.conn()).await?;
                assert!(service.get(&mut handle, "secret.b", true).await.is_err());
                Ok(())
            }).await
        }
    }
}
