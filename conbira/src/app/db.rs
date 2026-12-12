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
