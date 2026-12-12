use std::sync::Arc;

use crate::app::auth::entity::{Provider, UserInfo};
use crate::app::auth::repository::{identity, user};
use crate::app::auth::service::password_hash::PasswordHashService;
use crate::app::db::{Database, DatabaseExt as _, Handle};
use crate::app::rbac::repository::{role, user_role};

pub struct Command {
    pub nickname: String,
    pub email: String,
    pub password: String,
    pub role_codes: Vec<String>,
    pub status: crate::app::auth::entity::UserStatus,
}

#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
    password_hasher: Arc<PasswordHashService>,
}

impl UseCase {
    pub fn new(db: Arc<Database>, password_hasher: Arc<PasswordHashService>) -> Self {
        Self {
            db,
            password_hasher,
        }
    }

    pub async fn execute(&self, command: Command) -> crate::Result<UserInfo> {
        let nickname = command.nickname.trim().to_owned();
        let email = command.email.trim().to_ascii_lowercase();
        let password_hash = self.password_hasher.hash(command.password).await?;

        let user = self
            .db
            .with_tx_here(crate::here!(), async |handle| {
                let user = user::insert(
                    handle,
                    &user::NewUser {
                        nickname,
                        status: command.status,
                    },
                )
                .await?;
                identity::insert(
                    handle,
                    &identity::NewIdentity {
                        user_id: user.id,
                        provider: Provider::Local,
                        provider_subject: user.id.to_string(),
                        email: email.clone(),
                        password_hash: Some(password_hash),
                    },
                )
                .await?;
                assign_roles(handle, user.id, &command.role_codes).await?;
                Ok(user)
            })
            .await?;

        Ok(UserInfo {
            id: user.id,
            nickname: user.nickname,
            status: user.status,
            email,
            created_at: user.created_at,
        })
    }
}

async fn assign_roles(
    handle: &mut Handle<'_>,
    user_id: i64,
    role_codes: &[String],
) -> crate::Result<()> {
    if role_codes.is_empty() {
        return Ok(());
    }
    let roles = role::find_by_codes(handle, role_codes).await?;
    let found: std::collections::HashSet<_> = roles.iter().map(|role| &role.code).collect();
    if let Some(code) = role_codes.iter().find(|code| !found.contains(*code)) {
        return Err(
            crate::Error::new(crate::Code::NotFound, format!("Role not found: {code}"))
                .at(crate::here!()),
        );
    }
    let role_ids: Vec<_> = roles.iter().map(|role| role.id).collect();
    user_role::insert_many(handle, user_id, &role_ids).await
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::auth::entity::UserInfo;
    use crate::app::http::extract::ApiJson;
    use crate::app::http::response::ApiResult;

    #[derive(serde::Deserialize)]
    pub struct RequestBody {
        pub nickname: String,
        pub email: String,
        pub password: String,
    }

    impl espr::validate::Validate for RequestBody {
        type Error = crate::Error;

        fn validate(&self) -> crate::Result<()> {
            if self.nickname.trim().is_empty()
                || self.email.trim().is_empty()
                || self.password.is_empty()
            {
                return Err(crate::Error::new(
                    crate::Code::InvalidRequest,
                    "Nickname, email and password are required",
                )
                .at(crate::here!()));
            }
            Ok(())
        }
    }

    impl From<RequestBody> for super::Command {
        fn from(request: RequestBody) -> Self {
            Self {
                nickname: request.nickname,
                email: request.email,
                password: request.password,
                role_codes: Vec::new(),
                status: crate::app::auth::entity::UserStatus::Registered,
            }
        }
    }

    pub type ResponseData = UserInfo;

    pub async fn handler(
        State(create_user): State<super::UseCase>,
        ApiJson(request): ApiJson<RequestBody>,
    ) -> ApiResult<ResponseData> {
        let mut command: super::Command = request.into();
        command.role_codes = vec!["user".to_owned()];
        let user = create_user.execute(command).await?;
        Ok(user.into())
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use std::sync::Arc;

        use espr::hash::PasswordHasher as _;
        use espr::validate::Validate as _;

        use super::super::endpoint::RequestBody;
        use super::super::{Command, UseCase};
        use crate::app::auth::entity::{Provider, UserStatus};
        use crate::app::auth::repository::identity;
        use crate::app::db::Database;

        #[test]
        fn rejects_empty_required_fields() {
            for (nickname, email, password) in [
                ("  ", "user@example.com", "password"),
                ("user", "  ", "password"),
                ("user", "user@example.com", ""),
            ] {
                let request = RequestBody {
                    nickname: nickname.into(),
                    email: email.into(),
                    password: password.into(),
                };
                // 필수 입력값이 비어 있으면 요청 오류를 반환한다.
                assert!(
                    matches!(request.validate(), Err(error) if error.code == crate::Code::InvalidRequest)
                );
            }
            let request = RequestBody {
                nickname: "user".into(),
                email: "user@example.com".into(),
                password: "password".into(),
            };
            assert!(request.validate().is_ok());
        }

        #[test]
        fn local_user_request_defaults_to_registered_status() {
            let request: RequestBody = serde_json::from_str(
                r#"{"nickname":"user","email":"user@example.com","password":"secret"}"#,
            )
            .unwrap();
            let command: Command = request.into();
            // 로컬 사용자 생성은 등록 상태로 시작한다.
            assert_eq!(command.status, UserStatus::Registered);
        }

        async fn setup(
            context: &crate::test_support::TestContext,
        ) -> anyhow::Result<(
            Arc<Database>,
            Arc<espr::hash::argon2::Hasher>,
            Arc<crate::app::auth::service::password_hash::PasswordHashService>,
        )> {
            let db = Arc::clone(&context.db);
            let hasher = Arc::new(espr::hash::argon2::Hasher::new(&Default::default())?);
            let password_service =
                crate::app::auth::service::password_hash::PasswordHashService::new(
                    Arc::clone(&hasher),
                    &crate::app::auth::service::password_hash::Config {
                        max_concurrency: 4,
                        wait_timeout_seconds: 5,
                    },
                )?;
            Ok((db, hasher, Arc::new(password_service)))
        }

        #[tokio::test]
        async fn http_uses_registered_status_and_user_role() -> anyhow::Result<()> {
            use axum::body::{Body, to_bytes};
            use axum::http::{Request, StatusCode, header};
            use tower::ServiceExt as _;

            crate::test_support::TestContext::run(4, |context| async move {
                let container = Arc::new(context.container().await?);
                let router = crate::app::http::router(Arc::clone(&container))?;
                let response = router.oneshot(
                    Request::post("/api/auth/users/local")
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(r#"{"nickname":" Alice ","email":" Alice@Example.com ","password":"secret","status":"active","role_codes":["admin"]}"#))?
                ).await?;
                assert_eq!(response.status(), StatusCode::OK);
                let body: serde_json::Value = serde_json::from_slice(&to_bytes(response.into_body(), 4096).await?)?;
                assert_eq!(body["code"], "OK");
                assert_eq!(body["data"]["status"], "registered");
                assert_eq!(body["data"]["nickname"], "Alice");
                assert_eq!(body["data"]["email"], "alice@example.com");
                let id = body["data"]["id"].as_i64().unwrap();
                let mut connection = container.db.conn().await?;
                let roles = crate::app::rbac::repository::user_role::list_by_user_id(&mut connection.handle(), id).await?;
                assert_eq!(roles.len(), 1);
                assert_eq!(roles[0].code, "user");
                Ok(())
            }).await
        }

        #[tokio::test]
        async fn creates_local_user_with_hash_and_distinct_roles() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, move |context| async move {
                let (db, hasher, password_service) = setup(&context).await?;
                let result = UseCase::new(Arc::clone(&db), password_service)
                    .execute(Command {
                        nickname: "Alice".into(),
                        email: " Alice@Example.com ".into(),
                        password: "correct password".into(),
                        role_codes: vec!["user".into(), "admin".into(), "user".into()],
                        status: UserStatus::Active,
                    })
                    .await?;

                let mut connection = db.conn().await?;
                let mut handle = connection.handle();
                let identity = identity::find_local_by_email(&mut handle, "alice@example.com")
                    .await?
                    .unwrap();
                // 생성 결과와 식별 정보가 연결되고 비밀번호는 검증 가능한
                // 해시로 저장된다.
                assert_eq!(result.nickname, "Alice");
                assert_eq!(result.email, "alice@example.com");
                assert_eq!(result.status, UserStatus::Active);
                assert_eq!(
                    crate::app::auth::repository::user::find_by_id(&mut handle, result.id)
                        .await?
                        .unwrap()
                        .status,
                    UserStatus::Active
                );
                assert_eq!(identity.user_id, result.id);
                assert_eq!(identity.provider, Provider::Local);
                assert_eq!(identity.provider_subject, result.id.to_string());
                assert!(hasher.verify(
                    "correct password",
                    identity.password_hash.as_deref().unwrap()
                )?);
                assert!(
                    !hasher.verify("wrong password", identity.password_hash.as_deref().unwrap())?
                );
                let roles = crate::app::rbac::repository::user_role::list_by_user_id(
                    &mut handle,
                    result.id,
                )
                .await?;
                assert_eq!(roles.len(), 2);
                assert!(roles.iter().any(|role| role.code == "user"));
                assert!(roles.iter().any(|role| role.code == "admin"));
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn duplicate_email_rolls_back_user_creation() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, move |context| async move {
                let (db, _, password_service) = setup(&context).await?;
                let create_user = UseCase::new(Arc::clone(&db), password_service);
                create_user
                    .execute(Command {
                        nickname: "Original".into(),
                        email: "alice@example.com".into(),
                        password: "password".into(),
                        role_codes: vec!["user".into()],
                        status: UserStatus::Registered,
                    })
                    .await?;
                assert!(
                    create_user
                        .execute(Command {
                            nickname: "Duplicate".into(),
                            email: "alice@example.com".into(),
                            password: "another password".into(),
                            role_codes: vec!["user".into()],
                            status: UserStatus::Registered,
                        })
                        .await
                        .is_err()
                );
                let mut connection = db.conn().await?;
                let count: i64 = sqlx::query_scalar("SELECT count(*) FROM conbira_auth_users")
                    .fetch_one(connection.handle().conn())
                    .await?;
                // 중복 이메일 요청은 추가 사용자를 남기지 않는다.
                assert_eq!(count, 1);
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn missing_role_rolls_back_user_creation() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, move |context| async move {
                let (db, _, password_service) = setup(&context).await?;
                let error = UseCase::new(Arc::clone(&db), password_service)
                    .execute(Command {
                        nickname: "Missing role".into(),
                        email: "missing@example.com".into(),
                        password: "password".into(),
                        role_codes: vec!["user".into(), "missing".into()],
                        status: UserStatus::Registered,
                    })
                    .await
                    .unwrap_err();
                assert_eq!(error.code, crate::Code::NotFound);
                let mut connection = db.conn().await?;
                let count: i64 = sqlx::query_scalar("SELECT count(*) FROM conbira_auth_users")
                    .fetch_one(connection.handle().conn())
                    .await?;
                // 없는 역할이 포함되면 생성한 사용자도 롤백한다.
                assert_eq!(count, 0);
                Ok(())
            })
            .await
        }
    }
}
