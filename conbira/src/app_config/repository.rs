use espr::sqlxdb::Handle;
use sqlx::Postgres;

use crate::error::ResultExt as _;

pub async fn find(
    handle: &mut Handle<'_, Postgres>,
    key: &str,
) -> crate::Result<Option<(String, Option<String>)>> {
    sqlx::query_as("SELECT value, dek_id FROM conbira_app_configs WHERE key = $1")
        .bind(key)
        .fetch_optional(handle.conn())
        .await
        .map_err_internal("Failed to find application config", crate::here!())
}

pub async fn save(
    handle: &mut Handle<'_, Postgres>,
    key: &str,
    value: &str,
    dek_id: Option<&str>,
) -> crate::Result<()> {
    sqlx::query("INSERT INTO conbira_app_configs (key, value, dek_id) VALUES ($1, $2, $3) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, dek_id = EXCLUDED.dek_id, updated_at = CURRENT_TIMESTAMP")
        .bind(key).bind(value).bind(dek_id).execute(handle.conn()).await
        .map_err_internal("Failed to save application config", crate::here!())?;
    Ok(())
}
