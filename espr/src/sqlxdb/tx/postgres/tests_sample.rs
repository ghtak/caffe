//! Trait-based assembly: controller owns service, service owns repository.
//! Only the controller starts the transaction; only the repository borrows it.
//!
//! This sample demonstrates a controlled trade-off. See crate::sqlxdb::tx for
//! the design rationale and required application rules.

use std::future::Future;

use sqlx::Postgres;

use super::{DatabaseTxExt, TxContext};
use crate::{Result, sqlxdb};

mod repository {
    use super::*;

    pub trait ItemRepository: Sync {
        fn insert(&self, id: i32) -> impl Future<Output = Result<()>> + Send;
    }

    pub struct PgItemRepository;

    impl ItemRepository for PgItemRepository {
        async fn insert(&self, id: i32) -> Result<()> {
            let mut conn = TxContext::conn().await?;
            insert_with_handle(&mut conn.handle(), id).await
        }
    }

    // Existing repositories accepting sqlxdb::Handle can be reused here.
    async fn insert_with_handle(handle: &mut sqlxdb::Handle<'_, Postgres>, id: i32) -> Result<()> {
        sqlx::query("INSERT INTO tx_layer_sample (id) VALUES ($1)")
            .bind(id)
            .execute(handle.conn())
            .await?;
        Ok(())
    }
}

mod service {
    use super::repository::ItemRepository;
    use super::*;

    pub trait ItemService: Sync {
        fn create_pair(&self, first: i32, second: i32) -> impl Future<Output = Result<()>> + Send;
    }

    pub struct DefaultItemService<R> {
        pub repository: R,
    }

    impl<R: ItemRepository> ItemService for DefaultItemService<R> {
        async fn create_pair(&self, first: i32, second: i32) -> Result<()> {
            self.repository.insert(first).await?;
            self.repository.insert(second).await?;
            Ok(())
        }
    }
}

mod controller {
    use super::service::ItemService;
    use super::*;

    pub trait ItemController {
        fn create_pair(&self, first: i32, second: i32) -> impl Future<Output = Result<()>> + Send;
    }

    pub struct DefaultItemController<'a, S> {
        pub database: &'a sqlxdb::Database<Postgres>,
        pub service: S,
    }

    impl<S: ItemService> ItemController for DefaultItemController<'_, S> {
        async fn create_pair(&self, first: i32, second: i32) -> Result<()> {
            self.database
                .with_tx(self.service.create_pair(first, second))
                .await
        }
    }
}

mod contract {
    use super::controller::{DefaultItemController, ItemController};
    use super::repository::PgItemRepository;
    use super::service::DefaultItemService;
    use super::*;
    use crate::Error;

    async fn database() -> Result<sqlxdb::Database<Postgres>> {
        let db = sqlxdb::Database::new(&crate::test_support::database_config(1)).await?;
        let mut conn = db.conn().await?;
        sqlx::query("CREATE TEMPORARY TABLE tx_layer_sample (id INTEGER PRIMARY KEY)")
            .execute(conn.handle().conn())
            .await?;
        drop(conn);
        Ok(db)
    }

    async fn rows(db: &sqlxdb::Database<Postgres>) -> Result<Vec<i32>> {
        let mut conn = db.conn().await?;
        Ok(
            sqlx::query_scalar("SELECT id FROM tx_layer_sample ORDER BY id")
                .fetch_all(conn.handle().conn())
                .await?,
        )
    }

    #[tokio::test]
    async fn controller_commits_service_repository_writes() -> Result<()> {
        let db = database().await?;
        let controller = DefaultItemController {
            database: &db,
            service: DefaultItemService {
                repository: PgItemRepository,
            },
        };

        controller.create_pair(1, 2).await?;

        // Both repository calls participate in the controller's transaction.
        assert_eq!(rows(&db).await?, vec![1, 2]);
        // Check scope cleanup only; do not use try_conn as a database fallback.
        assert!(TxContext::try_conn().await?.is_none());
        Ok(())
    }

    #[tokio::test]
    async fn controller_rolls_back_first_write_when_second_repository_call_fails() -> Result<()> {
        let db = database().await?;
        let controller = DefaultItemController {
            database: &db,
            service: DefaultItemService {
                repository: PgItemRepository,
            },
        };

        let result = controller.create_pair(1, 1).await;

        // A duplicate key in the second call also rolls back the first write.
        assert!(matches!(result, Err(Error::DatabaseError(_))));
        assert!(rows(&db).await?.is_empty());
        // Check scope cleanup only; do not use try_conn as a database fallback.
        assert!(TxContext::try_conn().await?.is_none());
        Ok(())
    }
}
