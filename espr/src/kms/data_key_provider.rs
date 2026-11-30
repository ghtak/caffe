use super::PlainDek;

/// Provides data keys; each provider owns the wrapped key representation.
#[async_trait::async_trait]
pub trait DataKeyProvider: Send + Sync {
    async fn generate(&self) -> crate::Result<(PlainDek, String)>;
    async fn decrypt(&self, wrapped: &str) -> crate::Result<PlainDek>;
    async fn rewrap(&self, wrapped: &str) -> crate::Result<String>;
}
