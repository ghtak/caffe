use std::future::Future;
use std::pin::Pin;

use conbira::app::db::DatabaseExt as _;
use conbira::error::ResultExt as _;
use espr::sqlxdb::Database;
use sqlx::Postgres;

use super::{Migration, Order};

pub(crate) struct InsertSamples;

impl Migration for InsertSamples {
    fn order(&self) -> Order { 2 }

    fn name(&self) -> &'static str { "insert sample data" }

    fn run<'a>(
        &'a self,
        database: &'a Database<Postgres>,
    ) -> Pin<Box<dyn Future<Output = conbira::Result<()>> + Send + 'a>> {
        Box::pin(async move {
            database
                .with_conn_here(conbira::here!(), async |handle| {
                    sqlx::query(
                        "INSERT INTO conbira_sample (name)
                 SELECT 'sample ' || n FROM generate_series(1, 10) AS n
                 WHERE NOT EXISTS (
                     SELECT 1 FROM conbira_sample WHERE name = 'sample ' || n
                 )",
                    )
                    .execute(handle.conn())
                    .await
                    .map_err_internal("Failed to insert sample data", conbira::here!())?;
                    Ok(())
                })
                .await
        })
    }
}
