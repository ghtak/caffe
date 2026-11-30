use espr::sqlxdb::Handle;
use sqlx::Postgres;

use crate::error::ResultExt as _;

type DbHandle<'a> = Handle<'a, Postgres>;

pub async fn insert(
    handle: &mut DbHandle<'_>,
    id: &str,
    wrapped: &str,
    description: Option<&str>,
) -> crate::Result<()> {
    sqlx::query("INSERT INTO conbira_deks (id, wrapped_dek, description) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(wrapped)
        .bind(description)
        .execute(handle.conn())
        .await
        .map_err_internal("Failed to insert DEK", crate::here!())?;
    Ok(())
}

pub async fn find(handle: &mut DbHandle<'_>, id: &str) -> crate::Result<Option<String>> {
    sqlx::query_scalar("SELECT wrapped_dek FROM conbira_deks WHERE id = $1")
        .bind(id)
        .fetch_optional(handle.conn())
        .await
        .map_err_internal("Failed to find DEK", crate::here!())
}

pub async fn replace(
    handle: &mut DbHandle<'_>,
    id: &str,
    previous: &str,
    wrapped: &str,
) -> crate::Result<bool> {
    let result =
        sqlx::query("UPDATE conbira_deks SET wrapped_dek = $3 WHERE id = $1 AND wrapped_dek = $2")
            .bind(id)
            .bind(previous)
            .bind(wrapped)
            .execute(handle.conn())
            .await
            .map_err_internal("Failed to update DEK", crate::here!())?;
    Ok(result.rows_affected() == 1)
}
