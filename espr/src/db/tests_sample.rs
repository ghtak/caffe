//! Controller는 요청 전달, Service는 트랜잭션·업무 규칙, Repository는
//! 연결·SQL을 담당합니다. 실행: cargo test -p espr --lib db::tests_sample::

use espr::db::DbManager;

mod controller {
    use super::service::TransferUseCase;

    pub struct TransferRequest {
        pub sender: &'static str,
        pub recipient: &'static str,
        pub amount: i64,
    }

    pub struct TransferController<S> {
        service: S,
    }

    impl<S: TransferUseCase> TransferController<S> {
        pub fn new(service: S) -> Self { Self { service } }

        #[espr_derive::with_db]
        pub async fn transfer(&self, request: TransferRequest) -> espr::Result<()> {
            self.service
                .transfer(request.sender, request.recipient, request.amount)
                .await
        }
    }
}

mod service {
    pub trait TransferUseCase {
        async fn transfer(&self, sender: &str, recipient: &str, amount: i64) -> espr::Result<()>;
    }

    // 서비스가 필요한 저장소 계약을 정의하고, SQL 구현체를 주입받습니다.
    pub trait AccountRepository {
        async fn adjust_balance(&self, account: &str, delta: i64) -> espr::Result<()>;
    }

    pub struct TransferService<R> {
        repository: R,
    }

    impl<R: AccountRepository> TransferService<R> {
        pub fn new(repository: R) -> Self { Self { repository } }
    }

    impl<R: AccountRepository> TransferUseCase for TransferService<R> {
        // 기본 전파 속성은 Required. 서비스는 연결을 획득하거나 전달하지
        // 않습니다.
        #[espr_derive::with_tx]
        async fn transfer(&self, sender: &str, recipient: &str, amount: i64) -> espr::Result<()> {
            if amount <= 0 {
                return Err(espr::Error::InvalidParameter(
                    "Amount must be positive".into(),
                ));
            }
            self.repository.adjust_balance(sender, -amount).await?;
            self.repository.adjust_balance(recipient, amount).await?;
            Ok(())
        }
    }
}

mod repository {
    use super::DbManager;
    use super::service::AccountRepository;

    pub struct PgAccountRepository;

    impl AccountRepository for PgAccountRepository {
        async fn adjust_balance(&self, account: &str, delta: i64) -> espr::Result<()> {
            // 연결은 저장소 호출 안에서만 보유하고 반환 전에 해제합니다.
            let mut conn = DbManager::conn().await?;
            let result =
                sqlx::query("UPDATE sample_accounts SET balance = balance + $1 WHERE name = $2")
                    .bind(delta)
                    .bind(account)
                    .execute(&mut *conn)
                    .await?;
            if result.rows_affected() == 0 {
                return Err(espr::Error::NotFound("Account not found".into()));
            }
            Ok(())
        }
    }

    impl PgAccountRepository {
        pub async fn balance(&self, account: &str) -> espr::Result<i64> {
            let mut conn = DbManager::conn().await?;
            Ok(
                sqlx::query_scalar("SELECT balance FROM sample_accounts WHERE name = $1")
                    .bind(account)
                    .fetch_one(&mut *conn)
                    .await?,
            )
        }
    }
}

mod contract {
    use super::repository::PgAccountRepository;
    use super::service::TransferService;
    use super::{DbManager, controller};

    #[tokio::test]
    async fn controller_service_repository_commits_success_and_rolls_back_failure()
    -> espr::Result<()> {
        let config = crate::test_support::database_config(1);
        // 단일 연결을 재사용하므로 모든 호출에서 같은 임시 테이블을 봅니다.
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(config.max_connections)
            .connect(&config.url)
            .await?;
        sqlx::query(
            "CREATE TEMPORARY TABLE sample_accounts (\
                name TEXT PRIMARY KEY, balance BIGINT NOT NULL CHECK (balance >= 0)\
            )",
        )
        .execute(&pool)
        .await?;
        sqlx::query("INSERT INTO sample_accounts VALUES ('sender', 100), ('recipient', 0)")
            .execute(&pool)
            .await?;
        DbManager::init(pool.clone());

        // 조립 지점: 저장소 → 서비스 → 컨트롤러. 상위 계층은 trait에만
        // 의존합니다.
        let repository = PgAccountRepository;
        let service = TransferService::new(repository);
        let controller = controller::TransferController::new(service);
        let verification_repository = PgAccountRepository;

        let result = async {
            controller
                .transfer(controller::TransferRequest {
                    sender: "sender",
                    recipient: "recipient",
                    amount: 30,
                })
                .await?;
            // 서비스 종료 시 커밋되어 저장소의 새 연결에서도 잔액이 보입니다.
            assert_eq!(verification_repository.balance("sender").await?, 70);
            assert_eq!(verification_repository.balance("recipient").await?, 30);

            let failed = controller
                .transfer(controller::TransferRequest {
                    sender: "sender",
                    recipient: "missing",
                    amount: 20,
                })
                .await;
            // 수취인이 없으면 앞서 실행한 출금도 롤백됩니다.
            assert!(matches!(failed, Err(espr::Error::NotFound(_))));
            assert_eq!(verification_repository.balance("sender").await?, 70);
            assert_eq!(verification_repository.balance("recipient").await?, 30);
            espr::Result::Ok(())
        }
        .await;
        // 세션 종료 시 임시 테이블도 정리됩니다.
        pool.close().await;
        result
    }
}
