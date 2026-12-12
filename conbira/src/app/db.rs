use crate::error::ResultExt as _;

pub type Database = espr::sqlxdb::Database<sqlx::Postgres>;
pub type Conn = espr::sqlxdb::Conn<sqlx::Postgres>;
pub type Tx<'a> = espr::sqlxdb::Tx<'a, sqlx::Postgres>;
pub type Handle<'a> = espr::sqlxdb::Handle<'a, sqlx::Postgres>;
pub type QueryBuilder = sqlx::QueryBuilder<sqlx::Postgres>;

#[allow(async_fn_in_trait)]
pub trait DatabaseExt {
    async fn conn_here(&self, at: &'static str) -> crate::Result<Conn>;
    async fn tx_here(&self, at: &'static str) -> crate::Result<Tx<'static>>;

    async fn with_conn_here<T>(
        &self,
        at: &'static str,
        operation: impl AsyncFnOnce(&mut Handle<'_>) -> crate::Result<T>,
    ) -> crate::Result<T>;

    async fn with_tx_here<T>(
        &self,
        at: &'static str,
        operation: impl AsyncFnOnce(&mut Handle<'_>) -> crate::Result<T>,
    ) -> crate::Result<T>;
}

impl DatabaseExt for Database {
    async fn conn_here(&self, at: &'static str) -> crate::Result<Conn> {
        self.conn()
            .await
            .map_err_internal("Failed to get db connection", at)
    }

    async fn tx_here(&self, at: &'static str) -> crate::Result<Tx<'static>> {
        self.tx()
            .await
            .map_err_internal("Failed to begin db transaction", at)
    }

    async fn with_conn_here<T>(
        &self,
        at: &'static str,
        operation: impl AsyncFnOnce(&mut Handle<'_>) -> crate::Result<T>,
    ) -> crate::Result<T> {
        let mut conn = self.conn_here(at).await?;
        operation(&mut conn.handle()).await
    }

    async fn with_tx_here<T>(
        &self,
        at: &'static str,
        operation: impl AsyncFnOnce(&mut Handle<'_>) -> crate::Result<T>,
    ) -> crate::Result<T> {
        let mut tx = self.tx_here(at).await?;
        let result = operation(&mut tx.handle()).await?;
        tx.commit_here(at).await?;
        Ok(result)
    }
}

#[allow(async_fn_in_trait)]
pub trait TxExt {
    async fn commit_here(self, at: &'static str) -> crate::Result<()>;
}

impl TxExt for Tx<'_> {
    async fn commit_here(self, at: &'static str) -> crate::Result<()> {
        self.commit()
            .await
            .map_err_internal("Failed to commit db transaction", at)
    }
}
