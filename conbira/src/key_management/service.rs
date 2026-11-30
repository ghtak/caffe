use espr::kms::{DataKeyProvider, PlainDek};
use espr::sqlxdb::Handle;
use sqlx::Postgres;

use super::repository;
use crate::error::ResultExt as _;
use crate::{Code, Error, Result};

/// Persists wrapped DEKs and retrieves plaintext keys using the supplied KMS.
pub struct DekService {
    kms: Box<dyn DataKeyProvider>,
}

impl DekService {
    pub fn new(kms: impl DataKeyProvider + 'static) -> Self { Self { kms: Box::new(kms) } }

    pub async fn create(
        &self,
        handle: &mut Handle<'_, Postgres>,
        id: &str,
        description: Option<&str>,
    ) -> Result<PlainDek> {
        if id.is_empty() || id.contains(':') {
            return Err(Error::new(Code::InvalidRequest, "Invalid DEK id").at(crate::here!()));
        }
        let (plain, wrapped) = self
            .kms
            .generate()
            .await
            .map_err_internal("Failed to generate DEK", crate::here!())?;
        repository::insert(handle, id, &wrapped, description).await?;
        Ok(plain)
    }

    pub async fn get(
        &self,
        handle: &mut Handle<'_, Postgres>,
        id: &str,
    ) -> Result<Option<PlainDek>> {
        let Some(stored) = repository::find(handle, id).await? else {
            return Ok(None);
        };
        let plain = self
            .kms
            .decrypt(&stored)
            .await
            .map_err_internal("Failed to decrypt DEK", crate::here!())?;
        Ok(Some(plain))
    }

    /// Rewraps a DEK under the primary KEK; returns false when the ID does not
    /// exist.
    pub async fn rewrap(&self, handle: &mut Handle<'_, Postgres>, id: &str) -> Result<bool> {
        let Some(stored) = repository::find(handle, id).await? else {
            return Ok(false);
        };
        let rewrapped = self
            .kms
            .rewrap(&stored)
            .await
            .map_err_internal("Failed to rewrap DEK", crate::here!())?;
        if !repository::replace(handle, id, &stored, &rewrapped).await? {
            return Err(Error::new(Code::Busy, "DEK changed during rewrap").at(crate::here!()));
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use base64::Engine as _;
        use base64::engine::general_purpose::STANDARD;
        use espr::kms::{Config, LocalDataKeyProvider};

        use super::super::DekService;

        #[tokio::test]
        async fn creates_reads_and_rewraps_dek_without_changing_plaintext() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(2, |context| async move {
                let old = STANDARD.encode([1; 32]);
                let new = STANDARD.encode([2; 32]);
                let initial = DekService::new(LocalDataKeyProvider::new(&Config::new(
                    format!("test-kek-2026-01:{old}"),
                    "test-kek-2026-01",
                ))?);
                let rotated = DekService::new(LocalDataKeyProvider::new(&Config::new(
                    format!("test-kek-2026-01:{old},test-kek-2026-02:{new}"),
                    "test-kek-2026-02",
                ))?);
                let mut conn = context.db.conn().await?;
                let mut handle = conn.handle();
                let plain = initial
                    .create(&mut handle, "test-dek-2026-01", Some("test config"))
                    .await?;
                let before: (String, Option<String>) = sqlx::query_as(
                    "SELECT wrapped_dek, description FROM conbira_deks WHERE id = $1",
                )
                .bind("test-dek-2026-01")
                .fetch_one(handle.conn())
                .await?;
                assert!(before.0.starts_with("enc:test-kek-2026-01:"));
                assert_eq!(before.1.as_deref(), Some("test config"));
                assert_eq!(
                    initial
                        .get(&mut handle, "test-dek-2026-01")
                        .await?
                        .unwrap()
                        .as_bytes(),
                    plain.as_bytes()
                );
                assert!(rotated.rewrap(&mut handle, "test-dek-2026-01").await?);
                let after: String =
                    sqlx::query_scalar("SELECT wrapped_dek FROM conbira_deks WHERE id = $1")
                        .bind("test-dek-2026-01")
                        .fetch_one(handle.conn())
                        .await?;
                // The new KEK wraps the same DEK, preserving its identifier.
                assert!(after.starts_with("enc:test-kek-2026-02:"));
                assert_eq!(
                    rotated
                        .get(&mut handle, "test-dek-2026-01")
                        .await?
                        .unwrap()
                        .as_bytes(),
                    plain.as_bytes()
                );
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn missing_and_duplicate_ids_do_not_replace_existing_dek() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(2, |context| async move {
                let key = STANDARD.encode([1; 32]);
                let service = DekService::new(LocalDataKeyProvider::new(&Config::new(
                    format!("test-kek-2026-01:{key}"),
                    "test-kek-2026-01",
                ))?);
                let mut conn = context.db.conn().await?;
                let mut handle = conn.handle();
                assert!(service.get(&mut handle, "missing").await?.is_none());
                assert!(!service.rewrap(&mut handle, "missing").await?);
                let first = service
                    .create(&mut handle, "test-dek-2026-01", None)
                    .await?;
                assert!(
                    service
                        .create(&mut handle, "test-dek-2026-01", None)
                        .await
                        .is_err()
                );
                // A duplicate request never replaces the stored key.
                assert_eq!(
                    service
                        .get(&mut handle, "test-dek-2026-01")
                        .await?
                        .unwrap()
                        .as_bytes(),
                    first.as_bytes()
                );
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn accepts_an_alternative_protector_with_its_own_storage_format() -> anyhow::Result<()>
        {
            struct TestProtector;

            #[async_trait::async_trait]
            impl espr::kms::DataKeyProvider for TestProtector {
                async fn generate(&self) -> espr::Result<(espr::kms::PlainDek, String)> {
                    Ok((
                        zeroize::Zeroizing::new(vec![7; 32]).try_into().unwrap(),
                        "test-wrapped".into(),
                    ))
                }

                async fn decrypt(&self, wrapped: &str) -> espr::Result<espr::kms::PlainDek> {
                    assert!(matches!(wrapped, "test-wrapped" | "test-rewrapped"));
                    Ok(zeroize::Zeroizing::new(vec![7; 32]).try_into().unwrap())
                }

                async fn rewrap(&self, wrapped: &str) -> espr::Result<String> {
                    assert_eq!(wrapped, "test-wrapped");
                    Ok("test-rewrapped".into())
                }
            }

            crate::test_support::TestContext::run(2, |context| async move {
                let service = DekService::new(TestProtector);
                let mut conn = context.db.conn().await?;
                let mut handle = conn.handle();
                service.create(&mut handle, "test-dek", None).await?;
                assert_eq!(
                    service
                        .get(&mut handle, "test-dek")
                        .await?
                        .unwrap()
                        .as_bytes(),
                    &[7; 32]
                );
                assert!(service.rewrap(&mut handle, "test-dek").await?);
                let stored: String = sqlx::query_scalar(
                    "SELECT wrapped_dek FROM conbira_deks WHERE id = 'test-dek'",
                )
                .fetch_one(handle.conn())
                .await?;
                assert_eq!(stored, "test-rewrapped");
                assert_eq!(
                    service
                        .get(&mut handle, "test-dek")
                        .await?
                        .unwrap()
                        .as_bytes(),
                    &[7; 32]
                );
                Ok(())
            })
            .await
        }
    }
}
