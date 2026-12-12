use std::sync::Arc;

use crate::app::DatabaseExt;
use crate::app::auth::repository::identity;
use crate::app::auth::service::login_tokens::{self, LoginTokens};
use crate::app::auth::service::password_hash::PasswordHashService;
use crate::app::auth::service::refresh_token::RefreshTokenService;
use crate::app::container::db::Database;

pub struct Command {
    pub email: String,
    pub password: String,
}

#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
    password_hasher: Arc<PasswordHashService>,
    dummy_password_hash: Arc<str>,
    jwt_token_service: Arc<espr::jwt::TokenService>,
    refresh_token_service: Arc<RefreshTokenService>,
}
impl UseCase {
    pub fn new(
        db: Arc<Database>,
        password_hasher: Arc<PasswordHashService>,
        dummy_password_hash: Arc<str>,
        jwt_token_service: Arc<espr::jwt::TokenService>,
        refresh_token_service: Arc<RefreshTokenService>,
    ) -> Self {
        Self {
            db,
            password_hasher,
            dummy_password_hash,
            jwt_token_service,
            refresh_token_service,
        }
    }
    pub async fn execute(&self, command: Command) -> crate::Result<LoginTokens> {
        let unauthorized = |at| {
            crate::Error::new(
                crate::Code::Unauthorized,
                "Invalid credentials or user status",
            )
            .at(at)
        };
        let email = command.email.trim().to_ascii_lowercase();

        let identity = {
            let mut connection = self.db.acquire_conn(crate::here!()).await?;
            identity::find_local_by_email(&mut connection.handle(), &email).await?
        };

        let hash = identity
            .as_ref()
            .and_then(|identity| identity.password_hash.as_deref())
            .unwrap_or(&self.dummy_password_hash)
            .to_owned();

        let valid = self.password_hasher.verify(command.password, hash).await?;
        if !valid
            || identity
                .as_ref()
                .is_none_or(|identity| identity.password_hash.is_none())
        {
            return Err(unauthorized(crate::here!()));
        }
        let identity = identity.ok_or_else(|| unauthorized(crate::here!()))?;
        login_tokens::issue(
            &self.db,
            &self.jwt_token_service,
            &self.refresh_token_service,
            identity.user_id,
        )
        .await
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::http::extract::ApiJson;
    use crate::app::http::response::ApiResult;

    #[derive(serde::Deserialize)]
    pub struct RequestBody {
        pub email: String,
        pub password: String,
    }

    impl espr::validate::Validate for RequestBody {
        type Error = crate::Error;

        fn validate(&self) -> crate::Result<()> {
            if self.email.trim().is_empty() || self.password.is_empty() {
                return Err(crate::Error::new(
                    crate::Code::InvalidRequest,
                    "Email and password are required",
                )
                .at(crate::here!()));
            }
            Ok(())
        }
    }

    pub type ResponseData = crate::app::auth::service::login_tokens::LoginTokens;

    pub async fn handler(
        State(usecase): State<super::UseCase>,
        ApiJson(request): ApiJson<RequestBody>,
    ) -> ApiResult<ResponseData> {
        let tokens = usecase
            .execute(super::Command {
                email: request.email,
                password: request.password,
            })
            .await?;
        Ok(tokens.into())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use espr::hash::PasswordHasher as _;

    use super::Command;

    async fn execute(
        db: &Arc<Database>,
        password_service: &Arc<auth::service::password_hash::PasswordHashService>,
        dummy_hash: &str,
        jwt: &Arc<espr::jwt::TokenService>,
        refresh: &Arc<auth::service::refresh_token::RefreshTokenService>,
        command: Command,
    ) -> crate::Result<auth::service::login_tokens::LoginTokens> {
        super::UseCase::new(
            Arc::clone(db),
            Arc::clone(password_service),
            Arc::from(dummy_hash),
            Arc::clone(jwt),
            Arc::clone(refresh),
        )
        .execute(command)
        .await
    }
    use crate::app::auth::feature::user_create_local;
    use crate::app::auth::{self};
    use crate::app::container::db::Database;

    struct LoginFixture {
        db: Arc<Database>,
        password_service: Arc<auth::service::password_hash::PasswordHashService>,
        dummy_hash: String,
        jwt: Arc<espr::jwt::TokenService>,
        refresh: Arc<auth::service::refresh_token::RefreshTokenService>,
    }

    impl LoginFixture {
        async fn new(context: &crate::test_support::TestContext) -> anyhow::Result<Self> {
            let db = Arc::clone(&context.db);
            let jwt = crate::test_support::jwt_service("test", "test", 900)?;
            let refresh = auth::service::refresh_token::RefreshTokenService::new(
                auth::service::refresh_token::Config {
                    ttl_seconds: 604800,
                    absolute_ttl_seconds: 2592000,
                },
            );
            let hasher = Arc::new(espr::hash::argon2::Hasher::new(&Default::default())?);
            let password_service =
                crate::app::auth::service::password_hash::PasswordHashService::new(
                    Arc::clone(&hasher),
                    &crate::app::auth::service::password_hash::Config {
                        max_concurrency: 4,
                        wait_timeout_seconds: 5,
                    },
                )?;
            let dummy_hash = hasher.hash("dummy login password")?;
            Ok(Self {
                db,
                password_service: Arc::new(password_service),
                dummy_hash,
                jwt: Arc::new(jwt),
                refresh: Arc::new(refresh),
            })
        }

        async fn create_user(
            &self,
            status: auth::entity::UserStatus,
        ) -> anyhow::Result<auth::entity::UserInfo> {
            Ok(user_create_local::UseCase::new(
                Arc::clone(&self.db),
                Arc::clone(&self.password_service),
            )
            .execute(user_create_local::Command {
                nickname: "Alice".into(),
                email: "alice@example.com".into(),
                password: "secret".into(),
                role_codes: vec!["user".into()],
                status,
            })
            .await?)
        }

        async fn refresh_token_count(&self) -> anyhow::Result<i64> {
            let mut connection = self.db.conn().await?;
            Ok(
                sqlx::query_scalar("SELECT count(*) FROM conbira_auth_refresh_tokens")
                    .fetch_one(connection.handle().conn())
                    .await?,
            )
        }
    }

    mod contract {
        use auth::entity::UserStatus;

        use super::*;

        #[tokio::test]
        async fn refresh_rejects_expired_token_and_inactive_user() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, move |context| async move {
            let fixture = LoginFixture::new(&context).await?;
            fixture.create_user(UserStatus::Active).await?;
            let tokens = execute(
                &fixture.db,
                &fixture.password_service,
                &fixture.dummy_hash,
                &fixture.jwt,
                &fixture.refresh,
                Command {
                    email: "alice@example.com".into(),
                    password: "secret".into(),
                },
            )
            .await?;
            let refresh = || async {
                crate::app::auth::feature::user_token_refresh::UseCase::new(
                    Arc::clone(&fixture.db), Arc::clone(&fixture.jwt), Arc::clone(&fixture.refresh),
                ).execute(&tokens.refresh_token).await
            };
            let mut conn = fixture.db.conn().await?;
            sqlx::query("UPDATE conbira_auth_refresh_tokens SET expires_at = CURRENT_TIMESTAMP - INTERVAL '1 second'").execute(conn.handle().conn()).await?;
            drop(conn);
            assert_eq!(
                refresh().await.err().unwrap().code,
                crate::Code::Unauthorized
            );
            let mut conn = fixture.db.conn().await?;
            sqlx::query("UPDATE conbira_auth_refresh_tokens SET expires_at = CURRENT_TIMESTAMP + INTERVAL '1 day'").execute(conn.handle().conn()).await?;
            sqlx::query("UPDATE conbira_auth_users SET status = 'inactive'")
                .execute(conn.handle().conn())
                .await?;
            drop(conn);
            assert_eq!(
                refresh().await.err().unwrap().code,
                crate::Code::Unauthorized
            );
            assert_eq!(fixture.refresh_token_count().await?, 1);
            Ok(())

}).await
        }

        #[tokio::test]
        async fn refresh_extends_same_token_only_near_expiration() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, move |context| async move {
            let fixture = LoginFixture::new(&context).await?;
            fixture.create_user(UserStatus::Active).await?;
            let tokens = execute(
                &fixture.db,
                &fixture.password_service,
                &fixture.dummy_hash,
                &fixture.jwt,
                &fixture.refresh,
                Command {
                    email: "alice@example.com".into(),
                    password: "secret".into(),
                },
            )
            .await?;
            let mut conn = fixture.db.conn().await?;
            let four_days_later = jiff::Timestamp::from_second(jiff::Timestamp::now().as_second() + 4 * 86400)?;
            sqlx::query("UPDATE conbira_auth_refresh_tokens SET expires_at = $1")
                .bind(jiff_sqlx::Timestamp::from(four_days_later))
                .execute(conn.handle().conn()).await?;
            drop(conn);
            let refresh = || async {
                crate::app::auth::feature::user_token_refresh::UseCase::new(
                    Arc::clone(&fixture.db), Arc::clone(&fixture.jwt), Arc::clone(&fixture.refresh),
                ).execute(&tokens.refresh_token).await
            };
            assert_eq!(refresh().await?.refresh_token, tokens.refresh_token);
            let mut conn = fixture.db.conn().await?;
            let remaining: f64 = sqlx::query_scalar("SELECT EXTRACT(EPOCH FROM expires_at)::float8 FROM conbira_auth_refresh_tokens")
                .fetch_one(conn.handle().conn()).await?;
            let remaining = remaining - jiff::Timestamp::now().as_second() as f64;
            // 연장 전에는 4일 부근이며 처리 시간과 초 정밀도 차이는 5분까지 허용한다.
            assert!((4.0 * 86400.0 - 300.0..=4.0 * 86400.0 + 300.0).contains(&remaining), "remaining: {remaining}");
            // 갱신 기준인 3일보다 충분히 짧게 설정한다.
            let two_days_later = jiff::Timestamp::from_second(jiff::Timestamp::now().as_second() + 2 * 86400)?;
            sqlx::query("UPDATE conbira_auth_refresh_tokens SET expires_at = $1")
                .bind(jiff_sqlx::Timestamp::from(two_days_later))
                .execute(conn.handle().conn()).await?;
            drop(conn);
            let first = refresh().await?.refresh_token;
            let second = refresh().await?.refresh_token;
            assert_eq!(first, tokens.refresh_token);
            assert_eq!(second, tokens.refresh_token);
            assert_eq!(fixture.refresh_token_count().await?, 1);
            let mut conn = fixture.db.conn().await?;
            let remaining: f64 = sqlx::query_scalar("SELECT EXTRACT(EPOCH FROM expires_at)::float8 FROM conbira_auth_refresh_tokens")
                .fetch_one(conn.handle().conn()).await?;
            let remaining = remaining - jiff::Timestamp::now().as_second() as f64;
            // 갱신 후에는 7일 부근이며 미갱신 값인 2일과 구분한다.
            assert!((7.0 * 86400.0 - 300.0..=7.0 * 86400.0 + 300.0).contains(&remaining), "remaining: {remaining}");
            drop(conn);
            crate::app::auth::feature::user_logout::UseCase::new(
                Arc::clone(&fixture.db), Arc::clone(&fixture.refresh),
            ).execute(&tokens.refresh_token)
            .await?;
            assert_eq!(
                refresh().await.err().unwrap().code,
                crate::Code::Unauthorized
            );
            Ok(())

}).await
        }

        #[tokio::test]
        async fn refresh_is_capped_at_absolute_expiration_and_rejected_afterward()
        -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, move |context| async move {
            let fixture = LoginFixture::new(&context).await?;
            fixture.create_user(UserStatus::Active).await?;
            let tokens = execute(
                &fixture.db,
                &fixture.password_service,
                &fixture.dummy_hash,
                &fixture.jwt,
                &fixture.refresh,
                Command {
                    email: "alice@example.com".into(),
                    password: "secret".into(),
                },
            )
            .await?;
            let mut conn = fixture.db.conn().await?;
            sqlx::query("UPDATE conbira_auth_refresh_tokens SET expires_at = CURRENT_TIMESTAMP + INTERVAL '1 day', absolute_expires_at = CURRENT_TIMESTAMP + INTERVAL '2 days'")
                .execute(conn.handle().conn()).await?;
            drop(conn);
            let refresh = || async {
                crate::app::auth::feature::user_token_refresh::UseCase::new(
                    Arc::clone(&fixture.db), Arc::clone(&fixture.jwt), Arc::clone(&fixture.refresh),
                ).execute(&tokens.refresh_token).await
            };
            assert_eq!(refresh().await?.refresh_token, tokens.refresh_token);
            let mut conn = fixture.db.conn().await?;
            let capped: bool = sqlx::query_scalar(
                "SELECT expires_at = absolute_expires_at FROM conbira_auth_refresh_tokens",
            )
            .fetch_one(conn.handle().conn())
            .await?;
            assert!(capped);
            sqlx::query("UPDATE conbira_auth_refresh_tokens SET absolute_expires_at = CURRENT_TIMESTAMP - INTERVAL '1 second', expires_at = CURRENT_TIMESTAMP + INTERVAL '1 day'")
                .execute(conn.handle().conn()).await?;
            drop(conn);
            assert_eq!(
                refresh().await.err().unwrap().code,
                crate::Code::Unauthorized
            );
            Ok(())

}).await
        }

        #[tokio::test]
        async fn refresh_session_matches_new_access_token_claims() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, move |context| async move {
                let fixture = LoginFixture::new(&context).await?;
                fixture.create_user(UserStatus::Active).await?;
                let tokens = execute(
                    &fixture.db,
                    &fixture.password_service,
                    &fixture.dummy_hash,
                    &fixture.jwt,
                    &fixture.refresh,
                    Command {
                        email: "alice@example.com".into(),
                        password: "secret".into(),
                    },
                )
                .await?;
                let refreshed = crate::app::auth::feature::user_token_refresh::UseCase::new(
                    Arc::clone(&fixture.db),
                    Arc::clone(&fixture.jwt),
                    Arc::clone(&fixture.refresh),
                )
                .execute(&tokens.refresh_token)
                .await?;
                let verified = fixture.jwt.verify(&refreshed.access_token)?;
                // 응답 세션은 새 access token에 서명된 클레임과 같다.
                assert_eq!(refreshed.expires_at, verified.exp);
                assert_eq!(
                    serde_json::to_value(refreshed.claims)?,
                    serde_json::Value::Object(verified.user)
                );
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn allowed_accounts_receive_tokens_without_role_claims() -> anyhow::Result<()> {
            for (status, status_claim) in [
                (UserStatus::Registered, "registered"),
                (UserStatus::Active, "active"),
            ] {
                crate::test_support::TestContext::run(4, move |context| async move {
let fixture = LoginFixture::new(&context).await?;
                let user = fixture.create_user(status).await?;
                let tokens = execute(
                    &fixture.db,
                    &fixture.password_service,
                    &fixture.dummy_hash,
                    &fixture.jwt,
                    &fixture.refresh,
                    Command {
                        email: " Alice@Example.com ".into(),
                        password: "secret".into(),
                    },
                )
                .await?;

                let mut connection = fixture.db.conn().await?;
                sqlx::query("DELETE FROM conbira_rbac_user_roles WHERE user_id = $1")
                    .bind(user.id)
                    .execute(connection.handle().conn())
                    .await?;
                drop(connection);

                let claims = fixture.jwt.verify(&tokens.access_token)?;
                // 발급된 JWT는 역할을 회수한 뒤에도 발급 시점의 역할과 권한을
                // 담고, 사용자 응답은 같은 사용자를 가리킨다.
                assert_eq!(claims.sub, user.id.to_string());
                let mut user_claims = claims.user;
                assert!(user_claims.remove("family_id").is_none());
                assert_eq!(
                    serde_json::Value::Object(user_claims),
                    serde_json::json!({"id": user.id, "status": status_claim, "permissions": []})
                );
                let new_tokens = execute(
                    &fixture.db,
                    &fixture.password_service,
                    &fixture.dummy_hash,
                    &fixture.jwt,
                    &fixture.refresh,
                    Command {
                        email: "alice@example.com".into(),
                        password: "secret".into(),
                    },
                )
                .await?;
                let new_claims = fixture.jwt.verify(&new_tokens.access_token)?;
                // 역할을 회수한 후 발급한 토큰에는 역할과 권한이 없다.
                assert!(new_claims.user.get("roles").is_none());
                assert_eq!(new_claims.user["permissions"], serde_json::json!([]));

                let mut connection = fixture.db.conn().await?;
                let mut tx = connection.begin().await?;
                let stored_user_id = fixture
                    .refresh
                    .find_valid(&mut tx.handle(), &tokens.refresh_token)
                    .await?
                    .map(|record| record.user_id);
                tx.rollback().await?;
                drop(connection);
                // 재로그인 후에도 첫 리프레시 토큰은 같은 사용자를 가리킨다.
                assert_eq!(stored_user_id, Some(user.id));
                assert_eq!(fixture.refresh_token_count().await?, 2);
Ok(())
}).await?;
            }
            Ok(())
        }
        #[tokio::test]
        async fn inactive_or_withdrawn_accounts_cannot_log_in() -> anyhow::Result<()> {
            for status in [UserStatus::Inactive, UserStatus::Withdrawn] {
                crate::test_support::TestContext::run(4, move |context| async move {
                    let fixture = LoginFixture::new(&context).await?;
                    fixture.create_user(status).await?;
                    let result = execute(
                        &fixture.db,
                        &fixture.password_service,
                        &fixture.dummy_hash,
                        &fixture.jwt,
                        &fixture.refresh,
                        Command {
                            email: " Alice@Example.com ".into(),
                            password: "secret".into(),
                        },
                    )
                    .await;
                    // 비활성·탈퇴 계정은 401에 해당하는 오류를 반환하고 토큰을
                    // 저장하지 않는다.
                    assert!(
                        matches!(result, Err(error) if error.code == crate::Code::Unauthorized)
                    );
                    assert_eq!(fixture.refresh_token_count().await?, 0);
                    Ok(())
                })
                .await?;
            }
            Ok(())
        }
        #[tokio::test]
        async fn invalid_credentials_do_not_issue_tokens() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, move |context| async move {
                let fixture = LoginFixture::new(&context).await?;
                fixture.create_user(UserStatus::Active).await?;
                for (email, password) in [
                    ("missing@example.com", "secret"),
                    ("missing@example.com", "dummy login password"),
                    ("alice@example.com", "wrong"),
                ] {
                    let result = execute(
                        &fixture.db,
                        &fixture.password_service,
                        &fixture.dummy_hash,
                        &fixture.jwt,
                        &fixture.refresh,
                        Command {
                            email: email.into(),
                            password: password.into(),
                        },
                    )
                    .await;
                    // 등록되지 않은 이메일과 잘못된 비밀번호에 같은 인증 오류를
                    // 반환한다.
                    assert!(
                        matches!(result, Err(error) if error.code == crate::Code::Unauthorized),
                        "{email}"
                    );
                }
                // 실패한 로그인은 리프레시 토큰을 저장하지 않는다.
                assert_eq!(fixture.refresh_token_count().await?, 0);
                Ok(())
            })
            .await
        }
    }

    mod edge {
        use super::*;

        #[tokio::test]
        async fn malformed_dummy_hash_returns_an_internal_error() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, move |context| async move {
                let fixture = LoginFixture::new(&context).await?;
                let result = execute(
                    &fixture.db,
                    &fixture.password_service,
                    "invalid hash",
                    &fixture.jwt,
                    &fixture.refresh,
                    Command {
                        email: "missing@example.com".into(),
                        password: "secret".into(),
                    },
                )
                .await;
                // 존재하지 않는 계정의 검증에 사용하는 해시가 잘못되면 내부
                // 오류를 반환한다.
                assert!(matches!(result, Err(error) if error.code == crate::Code::Internal));
                assert_eq!(fixture.refresh_token_count().await?, 0);
                Ok(())
            })
            .await
        }
    }
}
