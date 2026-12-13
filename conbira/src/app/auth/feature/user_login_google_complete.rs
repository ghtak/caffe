use std::sync::Arc;

use super::user_login_google::state_key;
use crate::app::auth::entity::{Provider, UserStatus};
use crate::app::auth::google_oidc::GoogleOidcService;
use crate::app::auth::repository::{identity, user};
use crate::app::db::DatabaseExt as _;
use crate::app::rbac::repository::{role, user_role};
use crate::{Code, Error};

#[derive(serde::Deserialize)]
pub struct Command {
    pub code: String,
    pub state: String,
    pub browser_proof: String,
}
#[derive(Clone)]
pub struct UseCase {
    db: Arc<crate::app::db::Database>,
    cache: espr::cache::Cache,
    oidc: Option<Arc<GoogleOidcService>>,
}
impl UseCase {
    pub fn new(
        db: Arc<crate::app::db::Database>,
        cache: espr::cache::Cache,
        oidc: Option<Arc<GoogleOidcService>>,
    ) -> Self {
        Self { db, cache, oidc }
    }
    pub async fn execute(&self, command: Command) -> crate::Result<i64> {
        let oidc = self.oidc.as_ref().ok_or_else(|| {
            Error::new(Code::NotFound, "Google login is disabled").at(crate::here!())
        })?;
        let Command {
            code,
            state,
            browser_proof,
        } = command;
        let key = state_key(&state, &browser_proof);
        let value: String = self
            .cache
            .take(key)
            .await
            .map_err(|_| {
                Error::internal("Failed to consume Google login state").at(crate::here!())
            })?
            .ok_or_else(|| {
                Error::new(Code::Unauthorized, "Invalid Google login state").at(crate::here!())
            })?;
        let login = serde_json::from_str(&value).expect("valid cached Google login state");
        let profile = oidc.complete_login(code, state, login).await?;
        let identity = self
            .db
            .with_tx_here(crate::here!(), async |handle| {
                identity::lock_subject(handle, &profile.subject).await?;
                let identity = match identity::find_by_provider_subject(
                    handle,
                    Provider::Google,
                    &profile.subject,
                )
                .await?
                {
                    Some(identity) => identity,
                    None => {
                        if !profile.email_verified {
                            return Err(Error::new(
                                Code::Unauthorized,
                                "Google email is not verified",
                            )
                            .at(crate::here!()));
                        }
                        let user = user::insert(
                            handle,
                            &user::NewUser {
                                nickname: profile.nickname,
                                status: UserStatus::Registered,
                            },
                        )
                        .await?;
                        let identity = identity::insert(
                            handle,
                            &identity::NewIdentity {
                                user_id: user.id,
                                provider: Provider::Google,
                                provider_subject: profile.subject,
                                email: profile.email.trim().to_ascii_lowercase(),
                                password_hash: None,
                            },
                        )
                        .await?;
                        let role = role::find_by_code(handle, "user").await?.ok_or_else(|| {
                            Error::internal("User role not found").at(crate::here!())
                        })?;
                        user_role::insert(handle, user.id, role.id).await?;
                        identity
                    }
                };
                Ok(identity)
            })
            .await?;
        Ok(identity.user_id)
    }
}

impl espr::validate::Validate for Command {
    type Error = Error;
    fn validate(&self) -> crate::Result<()> {
        if self.code.trim().is_empty()
            || self.state.trim().is_empty()
            || self.browser_proof.trim().is_empty()
        {
            return Err(Error::new(
                Code::InvalidRequest,
                "Code, state and browser proof are required",
            )
            .at(crate::here!()));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use std::collections::HashMap;
        use std::sync::Arc;
        use std::time::Duration;

        use axum::body::{Body, to_bytes};
        use axum::http::{Request, StatusCode, header};
        use axum::{Form, Json, Router};
        use openidconnect::core::{
            CoreEdDsaPrivateSigningKey, CoreIdToken, CoreJsonWebKeySet, CoreJwsSigningAlgorithm,
        };
        use openidconnect::{JsonWebKeyId, PrivateSigningKey};
        use serde_json::{Value, json};
        use tower::ServiceExt as _;

        use crate::app::auth::feature::user_login_google::state_key;
        use crate::app::auth::google_oidc::test_service_with_key;

        #[tokio::test]
        async fn disabled_google_login_returns_not_found() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, |context| async move {
                let container = Arc::new(context.container().await?);
                let router = crate::app::http::router(container)?;
                for (path, body) in [
                    ("/api/auth/login/google", "{}"),
                    (
                        "/api/auth/jwt/login/google/complete",
                        r#"{"code":"code","state":"state","browser_proof":"proof"}"#,
                    ),
                    (
                        "/api/auth/jwt/web/login/google/complete",
                        r#"{"code":"code","state":"state","browser_proof":"proof"}"#,
                    ),
                ] {
                    let response = router
                        .clone()
                        .oneshot(
                            Request::post(path)
                                .header(header::CONTENT_TYPE, "application/json")
                                .header("x-conbira-request", "1")
                                .body(Body::from(body))?,
                        )
                        .await?;
                    assert_eq!(response.status(), StatusCode::NOT_FOUND);
                    let body: Value =
                        serde_json::from_slice(&to_bytes(response.into_body(), 4096).await?)?;
                    assert_eq!(body["code"], "NOT_FOUND");
                }
                Ok(())
            })
            .await
        }

        struct Fixture {
            signing_key: CoreEdDsaPrivateSigningKey,
            server: tokio::task::JoinHandle<std::io::Result<()>>,
            container: Arc<crate::app::Container>,
            router: Router,
        }

        impl Fixture {
            async fn new(context: &crate::test_support::TestContext) -> anyhow::Result<Self> {
                Self::with_config(&context.config).await
            }

            async fn with_config(config: &crate::config::Config) -> anyhow::Result<Self> {
                let pem = concat!(
                    "-----BEGIN PRIVATE KEY-----\n",
                    "MC4CAQAwBQYDK2VwBCIEID9fvP22Y4BWeCEB8aYApFGjC0filpMDrYsHXz70LRJG\n",
                    "-----END PRIVATE KEY-----",
                );
                let signing_key = CoreEdDsaPrivateSigningKey::from_ed25519_pem(
                    pem,
                    Some(JsonWebKeyId::new("test-key".into())),
                )
                .expect("valid test signing key");
                let keys = CoreJsonWebKeySet::new(vec![signing_key.as_verification_key()]);
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
                let token_url = format!("http://{}/token", listener.local_addr()?);
                let mock = Router::new().route("/token", axum::routing::post(exchange_token));
                let mut container =
                    crate::app::Container::new(config, espr::tracing::FilterHandle::disabled())
                        .await?;
                container.google_oidc_service =
                    Some(Arc::new(test_service_with_key(&token_url, keys)));
                container.auth.user_login_google =
                    crate::app::auth::feature::user_login_google::UseCase::new(
                        container.cache.clone(),
                        container.google_oidc_service.clone(),
                    );
                container.auth.user_login_google_complete =
                    crate::app::auth::feature::user_login_google_complete::UseCase::new(
                        Arc::clone(&container.db),
                        container.cache.clone(),
                        container.google_oidc_service.clone(),
                    );
                let container = Arc::new(container);
                let router = crate::app::http::router(container.clone())?;
                let server = tokio::spawn(async move { axum::serve(listener, mock).await });
                Ok(Fixture {
                    signing_key,
                    server,
                    container,
                    router,
                })
            }

            async fn start(&self) -> anyhow::Result<Value> {
                let response = self
                    .router
                    .clone()
                    .oneshot(Request::post("/api/auth/login/google").body(Body::empty())?)
                    .await?;
                assert_eq!(response.status(), StatusCode::OK);
                assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
                assert!(!response.headers().contains_key(header::SET_COOKIE));
                Ok(
                    serde_json::from_slice::<Value>(&to_bytes(response.into_body(), 16384).await?)?
                        ["data"]
                        .clone(),
                )
            }

            async fn complete(
                &self,
                data: &Value,
                code: &str,
            ) -> anyhow::Result<axum::response::Response> {
                self.complete_at("/api/auth/jwt/login/google/complete", data, code)
                    .await
            }

            async fn complete_at(
                &self,
                path: &str,
                data: &Value,
                code: &str,
            ) -> anyhow::Result<axum::response::Response> {
                let request = Request::post(path)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({
                            "state": data["state"],
                            "browser_proof": data["browser_proof"],
                            "code": code,
                        })
                        .to_string(),
                    ))?;
                Ok(self.router.clone().oneshot(request).await?)
            }

            fn signed_code(
                &self,
                data: &Value,
                subject: &str,
                verified: bool,
            ) -> anyhow::Result<String> {
                let url =
                    openidconnect::url::Url::parse(data["authorization_url"].as_str().unwrap())?;
                let nonce = url
                    .query_pairs()
                    .find_map(|(k, v)| (k == "nonce").then(|| v.into_owned()))
                    .unwrap();
                let now = jiff::Timestamp::now().as_second();
                let claims = serde_json::from_value(json!({
                    "iss": "https://accounts.google.com",
                    "aud": "example-client",
                    "sub": subject,
                    "iat": now,
                    "exp": now + 300,
                    "nonce": nonce,
                    "email": "same@example.com",
                    "email_verified": verified,
                    "name": "Google User",
                }))?;
                Ok(CoreIdToken::new(
                    claims,
                    &self.signing_key,
                    CoreJwsSigningAlgorithm::EdDsa,
                    None,
                    None,
                )?
                .to_string())
            }
        }

        async fn exchange_token(Form(params): Form<HashMap<String, String>>) -> Json<Value> {
            Json(json!({
                "access_token": "mock-access",
                "token_type": "Bearer",
                "id_token": params.get("code").expect("authorization code"),
            }))
        }

        impl Drop for Fixture {
            fn drop(&mut self) { self.server.abort(); }
        }

        #[tokio::test]
        async fn google_session_login_consumes_shared_proof_without_issuing_tokens()
        -> anyhow::Result<()> {
            crate::test_support::TestContext::run(1, |context| async move {
                let mut config = context.config.clone();
                config.auth.session = Some(crate::app::auth::session::Config { ttl_seconds: 60 });
                let fixture = Fixture::with_config(&config).await?;
                let data = fixture.start().await?;
                let code = fixture.signed_code(&data, "subject", true)?;
                let response = fixture
                    .complete_at("/api/auth/session/login/google/complete", &data, &code)
                    .await?;
                // 세션 발급 후 동일 증명으로 JWT를 발급할 수 없다.
                assert_eq!(response.status(), StatusCode::OK);
                let body: Value =
                    serde_json::from_slice(&to_bytes(response.into_body(), 4096).await?)?;
                let id = body["data"]["session_id"].as_str().unwrap();
                assert_eq!(body["data"].as_object().unwrap().len(), 1);
                assert_eq!(
                    fixture.complete(&data, &code).await?.status(),
                    StatusCode::UNAUTHORIZED
                );
                let response = fixture
                    .router
                    .clone()
                    .oneshot(
                        Request::get("/api/auth/session/me")
                            .header("Session-Id", id)
                            .body(Body::empty())?,
                    )
                    .await?;
                let body: Value =
                    serde_json::from_slice(&to_bytes(response.into_body(), 4096).await?)?;
                let mut conn = context.db.conn().await?;
                let count: i64 =
                    sqlx::query_scalar("SELECT count(*) FROM conbira_auth_refresh_tokens")
                        .fetch_one(conn.handle().conn())
                        .await?;
                // 신규 Google 사용자의 상태를 세션에서 확인하고 갱신 토큰이
                // 없음을 확인한다.
                assert_eq!(body["data"]["status"], "registered");
                assert_eq!(count, 0);
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn login_start_binds_state_and_browser_proof() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, |context| async move {
                let fixture = Fixture::new(&context).await?;
                // 로그인 URL의 state와 브라우저 증명을 바인딩한다.
                let first = fixture.start().await?;
                let authorization =
                    openidconnect::url::Url::parse(first["authorization_url"].as_str().unwrap())?;
                let params: std::collections::HashMap<_, _> =
                    authorization.query_pairs().into_owned().collect();
                assert_eq!(
                    params.get("redirect_uri").map(String::as_str),
                    Some("https://example.com/login/google/callback")
                );
                assert_eq!(
                    params.get("state").map(String::as_str),
                    first["state"].as_str()
                );
                assert!(
                    !authorization
                        .as_str()
                        .contains(first["browser_proof"].as_str().unwrap())
                );
                assert_ne!(first["state"], first["browser_proof"]);
                let code = fixture.signed_code(&first, "subject", true)?;
                let mut wrong = first.clone();
                wrong["browser_proof"] = json!("wrong-proof");
                assert_eq!(
                    fixture.complete(&wrong, &code).await?.status(),
                    StatusCode::UNAUTHORIZED
                );
                let mut shifted = first.clone();
                let proof = first["browser_proof"].as_str().unwrap();
                shifted["state"] = json!(format!(
                    "{}{}",
                    first["state"].as_str().unwrap(),
                    &proof[..1]
                ));
                shifted["browser_proof"] = json!(&proof[1..]);
                assert_eq!(
                    fixture.complete(&shifted, &code).await?.status(),
                    StatusCode::UNAUTHORIZED
                );
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn concurrent_logins_create_one_account_and_issue_tokens() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, |context| async move {
                let fixture = Fixture::new(&context).await?;
                let mut conn = fixture.container.db.conn().await?;
                sqlx::query("INSERT INTO conbira_auth_users (nickname) VALUES ('local')")
                    .execute(conn.handle().conn())
                    .await?;
                sqlx::query(
                    "INSERT INTO conbira_auth_user_identities
                        (user_id, provider, provider_subject, email, password_hash)
                     SELECT id, 'local', id::text, 'same@example.com', 'hash'
                     FROM conbira_auth_users WHERE nickname = 'local'",
                )
                .execute(conn.handle().conn())
                .await?;
                drop(conn);
                let first = fixture.start().await?;
                let code = fixture.signed_code(&first, "subject", true)?;
                // 동일 Google 계정의 동시 로그인은 하나의 계정으로 토큰을
                // 발급한다.
                let second = fixture.start().await?;
                let second_code = fixture.signed_code(&second, "subject", true)?;
                let (a, b) = tokio::join!(
                    fixture.complete(&first, &code),
                    fixture.complete(&second, &second_code)
                );
                let a = a?;
                let b = b?;
                assert_eq!(a.status(), StatusCode::OK);
                assert_eq!(b.status(), StatusCode::OK);
                assert_eq!(a.headers()[header::CACHE_CONTROL], "no-store");
                assert!(!a.headers().contains_key(header::SET_COOKIE));
                let first_body: Value =
                    serde_json::from_slice(&to_bytes(a.into_body(), 16384).await?)?;
                let second_body: Value =
                    serde_json::from_slice(&to_bytes(b.into_body(), 16384).await?)?;
                let google_id = first_body["data"]["claims"]["id"].as_i64().unwrap();
                assert_eq!(second_body["data"]["claims"]["id"], google_id);
                assert_eq!(first_body["data"]["claims"]["status"], "registered");
                assert!(first_body["data"]["refresh_token"].as_str().is_some());
                let mut conn = fixture.container.db.conn().await?;
                let rows: Vec<(i64, String, String)> = sqlx::query_as(
                    "SELECT user_id, provider, email
                 FROM conbira_auth_user_identities ORDER BY provider",
                )
                .fetch_all(conn.handle().conn())
                .await?;
                assert_eq!(rows.len(), 2);
                assert_eq!(rows[0].1, "google");
                assert_eq!(rows[0].0, google_id);
                assert_ne!(rows[0].0, rows[1].0);
                assert_eq!(rows[0].2, rows[1].2);
                drop(conn);
                let token = first_body["data"]["access_token"].as_str().unwrap();
                let me = fixture
                    .router
                    .clone()
                    .oneshot(
                        Request::get("/api/auth/jwt/me")
                            .header(header::AUTHORIZATION, format!("Bearer {token}"))
                            .body(Body::empty())?,
                    )
                    .await?;
                assert_eq!(me.status(), StatusCode::OK);
                let me: Value = serde_json::from_slice(&to_bytes(me.into_body(), 16384).await?)?;
                assert_eq!(me["data"]["sub"], google_id.to_string());
                assert!(me["data"]["user"].get("roles").is_none());
                assert_eq!(
                    fixture.complete(&first, &code).await?.status(),
                    StatusCode::UNAUTHORIZED
                );
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn existing_identity_allows_unverified_email() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, |context| async move {
                let fixture = Fixture::new(&context).await?;
                let first = fixture.start().await?;
                let code = fixture.signed_code(&first, "subject", true)?;
                assert_eq!(
                    fixture.complete(&first, &code).await?.status(),
                    StatusCode::OK
                );
                // 기존 식별 정보로 로그인할 때 이메일 재검증을 요구하지 않는다.
                let repeated = fixture.start().await?;
                let unverified_code = fixture.signed_code(&repeated, "subject", false)?;
                assert_eq!(
                    fixture
                        .complete(&repeated, &unverified_code)
                        .await?
                        .status(),
                    StatusCode::OK
                );
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn login_state_is_consumed_once_concurrently() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, |context| async move {
                let fixture = Fixture::new(&context).await?;
                // 같은 로그인 상태를 동시에 사용해도 한 요청만 성공한다.
                let once = fixture.start().await?;
                let once_code = fixture.signed_code(&once, "subject", true)?;
                let (a, b) = tokio::join!(
                    fixture.complete(&once, &once_code),
                    fixture.complete(&once, &once_code)
                );
                let mut statuses = [a?.status(), b?.status()];
                statuses.sort();
                assert_eq!(statuses, [StatusCode::OK, StatusCode::UNAUTHORIZED]);
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn new_identity_requires_verified_email() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, |context| async move {
                let fixture = Fixture::new(&context).await?;
                // 새 계정은 검증된 이메일이 있어야 로그인할 수 있다.
                let unverified = fixture.start().await?;
                let unverified_code = fixture.signed_code(&unverified, "new-subject", false)?;
                assert_eq!(
                    fixture
                        .complete(&unverified, &unverified_code)
                        .await?
                        .status(),
                    StatusCode::UNAUTHORIZED
                );
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn inactive_and_withdrawn_users_cannot_log_in() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, |context| async move {
                let fixture = Fixture::new(&context).await?;
                let first = fixture.start().await?;
                let code = fixture.signed_code(&first, "subject", true)?;
                let response = fixture.complete(&first, &code).await?;
                let body: Value =
                    serde_json::from_slice(&to_bytes(response.into_body(), 16384).await?)?;
                let google_id = body["data"]["claims"]["id"].as_i64().unwrap();
                // 비활성·탈퇴 계정은 로그인할 수 없다.
                for status in ["inactive", "withdrawn"] {
                    let mut conn = fixture.container.db.conn().await?;
                    sqlx::query("UPDATE conbira_auth_users SET status = $1 WHERE id = $2")
                        .bind(status)
                        .bind(google_id)
                        .execute(conn.handle().conn())
                        .await?;
                    drop(conn);
                    let data = fixture.start().await?;
                    let code = fixture.signed_code(&data, "subject", true)?;
                    assert_eq!(
                        fixture.complete(&data, &code).await?.status(),
                        StatusCode::UNAUTHORIZED
                    );
                }
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn expired_login_state_is_rejected() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, |context| async move {
                let fixture = Fixture::new(&context).await?;
                // 만료된 로그인 상태는 거절한다.
                let expired = fixture.start().await?;
                let key = state_key(
                    expired["state"].as_str().unwrap(),
                    expired["browser_proof"].as_str().unwrap(),
                );
                let value: String = fixture.container.cache.take(&key).await?.unwrap();
                fixture
                    .container
                    .cache
                    .set_with_ttl(&key, value, Duration::from_millis(1))
                    .await?;
                tokio::time::sleep(Duration::from_millis(10)).await;
                assert_eq!(
                    fixture.complete(&expired, "code").await?.status(),
                    StatusCode::UNAUTHORIZED
                );
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn missing_required_inputs_are_rejected() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, |context| async move {
                let fixture = Fixture::new(&context).await?;
                // 기대 결과: 필수 입력이 없거나 비어 있으면 요청을 거절한다
                for body in ["{}", r#"{"code":"","state":"s","browser_proof":"p"}"#] {
                    let request = Request::post("/api/auth/jwt/login/google/complete")
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(body))?;
                    assert_eq!(
                        fixture.router.clone().oneshot(request).await?.status(),
                        StatusCode::BAD_REQUEST
                    );
                }
                Ok(())
            })
            .await
        }
    }
}
