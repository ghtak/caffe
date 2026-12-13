mod id {
    use super::super::SessionId;

    #[test]
    fn issued_id_round_trips_with_the_same_cache_key() -> crate::Result<()> {
        let id = SessionId::generate()?;
        let key = id.cache_key();
        let value = id.into_string();
        assert_eq!(value.len(), 43);
        let parsed = SessionId::parse(&value)?;
        assert_eq!(parsed.cache_key(), key);
        assert_eq!(parsed.into_string(), value);
        Ok(())
    }

    #[test]
    fn rejects_wrong_length_padding_invalid_alphabet_and_noncanonical_bits() {
        for value in [
            "A".repeat(42),
            "A".repeat(44),
            "A".repeat(43) + "=",
            "A".repeat(42) + "/",
            "A".repeat(42) + "B",
        ] {
            assert!(SessionId::parse(&value).is_err(), "{value}");
        }
    }

    #[test]
    fn preserves_v2_cache_keys() -> crate::Result<()> {
        let id = SessionId::parse(&"A".repeat(43))?;
        assert_eq!(
            id.cache_key(),
            "conbira:auth:session:v2:DwBzhbb51LfusnSGBa_hqYSgo7-j8BTQnip4TOnlzRo"
        );
        Ok(())
    }
}

mod contract {
    use std::sync::Arc;
    use std::time::Duration;

    use axum::Router;
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode, header};
    use axum::routing::get;
    use serde_json::Value;
    use tower::ServiceExt as _;

    use crate::app::auth::entity::UserStatus;
    use crate::app::auth::{AuthenticatedUser, JwtUser, SessionUser, session, user_create_local};
    use crate::app::{Container, http};
    use crate::test_support::TestContext;

    fn session_only(context: &TestContext, ttl_seconds: u64) -> crate::config::Config {
        let mut config = context.config.clone();
        config.auth.session = Some(session::Config { ttl_seconds });
        config.auth.jwt = None;
        config
    }

    async fn fixture(config: &crate::config::Config) -> anyhow::Result<(Arc<Container>, i64)> {
        let container =
            Arc::new(Container::new(config, espr::tracing::FilterHandle::disabled()).await?);
        let user = container
            .auth
            .create_local_user
            .execute(user_create_local::Command {
                email: "alice@example.com".into(),
                nickname: "Alice".into(),
                password: "secret".into(),
                role_codes: vec!["admin".into()],
                status: UserStatus::Active,
            })
            .await?;
        Ok((container, user.id))
    }

    async fn login_response(
        router: &Router,
        path: &str,
    ) -> anyhow::Result<axum::response::Response> {
        Ok(router
            .clone()
            .oneshot(
                Request::post(path)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        r#"{"email":"Alice@example.com","password":"secret"}"#,
                    ))?,
            )
            .await?)
    }

    async fn login(router: &Router) -> anyhow::Result<Value> {
        let response = login_response(router, "/api/auth/session/login/local").await?;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
        assert!(!response.headers().contains_key(header::SET_COOKIE));
        let body: Value = serde_json::from_slice(&to_bytes(response.into_body(), 4096).await?)?;
        Ok(body["data"].clone())
    }

    async fn request(
        router: &Router,
        path: &str,
        id: &str,
    ) -> anyhow::Result<axum::response::Response> {
        let builder = if path.ends_with("/logout") {
            Request::post(path)
        } else {
            Request::get(path)
        };
        Ok(router
            .clone()
            .oneshot(builder.header("Session-Id", id).body(Body::empty())?)
            .await?)
    }

    #[tokio::test]
    async fn session_only_login_without_keys_returns_only_session_id() -> anyhow::Result<()> {
        TestContext::run(1, |context| async move {
            let (container, user_id) = fixture(&session_only(&context, 60)).await?;
            let router = http::router(container.clone())?;
            let data = login(&router).await?;
            let id = data["session_id"].as_str().unwrap();
            let mut conn = context.db.conn().await?;
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM conbira_auth_refresh_tokens")
                .fetch_one(conn.handle().conn())
                .await?;
            drop(conn);
            // 세션 로그인은 JWT나 갱신 토큰을 생성하지 않는다.
            assert!(container.auth.jwt.is_none());
            assert_eq!(count, 0);
            assert_eq!(data.as_object().unwrap().len(), 1);
            let me = request(&router, "/api/auth/session/me", id).await?;
            assert_eq!(me.status(), StatusCode::OK);
            let body: Value = serde_json::from_slice(&to_bytes(me.into_body(), 4096).await?)?;
            // 세션의 사용자와 권한을 조회할 수 있고, 같은 권한으로 일반 API를
            // 호출한다.
            assert_eq!(body["data"]["id"], user_id);
            assert_eq!(body["data"]["status"], "active");
            assert!(
                body["data"]["permissions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p == "rbac.read")
            );
            assert_eq!(
                request(&router, "/api/rbac/permissions", id)
                    .await?
                    .status(),
                StatusCode::OK
            );
            Ok(())
        })
        .await
    }

    #[tokio::test]
    async fn both_login_routes_use_the_same_identity_and_issue_distinct_credentials()
    -> anyhow::Result<()> {
        TestContext::run(1, |context| async move {
            let (container, user_id) = fixture(&context.config).await?;
            let router = http::router(container)?;
            let session = login(&router).await?;
            let response = login_response(&router, "/api/auth/jwt/login/local").await?;
            assert_eq!(response.status(), StatusCode::OK);
            let body: Value = serde_json::from_slice(&to_bytes(response.into_body(), 4096).await?)?;
            let jwt = &body["data"];
            // 같은 계정으로 로그인해도 선택한 경로의 자격만 발급한다.
            assert_eq!(jwt["claims"]["id"], user_id);
            assert!(jwt["access_token"].is_string() && jwt["refresh_token"].is_string());
            assert!(jwt.get("session_id").is_none());
            assert!(session["session_id"].is_string());
            assert_eq!(session.as_object().unwrap().len(), 1);
            Ok(())
        })
        .await
    }

    #[tokio::test]
    async fn logout_revokes_only_the_submitted_session() -> anyhow::Result<()> {
        TestContext::run(1, |context| async move {
            let (container, _) = fixture(&context.config).await?;
            let router = http::router(container)?;
            let first = login(&router).await?;
            let second = login(&router).await?;
            let id = first["session_id"].as_str().unwrap();
            let other = second["session_id"].as_str().unwrap();
            let logout = request(&router, "/api/auth/session/logout", id).await?;
            // 동일 사용자도 로그인별로 다른 ID를 받으며 로그아웃한 ID만
            // 거절된다.
            assert_ne!(id, other);
            assert_eq!(logout.status(), StatusCode::OK);
            assert_eq!(
                request(&router, "/api/auth/session/me", id).await?.status(),
                StatusCode::UNAUTHORIZED
            );
            assert_eq!(
                request(&router, "/api/auth/session/me", other)
                    .await?
                    .status(),
                StatusCode::OK
            );
            Ok(())
        })
        .await
    }

    #[tokio::test]
    async fn expired_session_is_unauthorized() -> anyhow::Result<()> {
        TestContext::run(1, |context| async move {
            let (container, _) = fixture(&session_only(&context, 1)).await?;
            let router = http::router(container)?;
            let data = login(&router).await?;
            let id = data["session_id"].as_str().unwrap();
            assert_eq!(
                request(&router, "/api/auth/session/me", id).await?.status(),
                StatusCode::OK
            );
            tokio::time::sleep(Duration::from_millis(1100)).await;
            // 설정한 TTL이 지나면 Redis에서 세션을 찾을 수 없다.
            assert_eq!(
                request(&router, "/api/auth/session/me", id).await?.status(),
                StatusCode::UNAUTHORIZED
            );
            Ok(())
        })
        .await
    }

    #[tokio::test]
    async fn optional_authentication_only_allows_anonymous_requests_without_credentials()
    -> anyhow::Result<()> {
        TestContext::run(1, |context| async move {
            let (container, user_id) = fixture(&context.config).await?;
            let data = login(&http::router(container.clone())?).await?;
            let id = data["session_id"].as_str().unwrap();
            let token = container.test_jwt().issue(user_id).await?.access_token;
            let bearer = format!("Bearer {token}");
            async fn optional(user: Option<AuthenticatedUser>) -> String {
                user.map_or_else(|| "anonymous".into(), |u| u.id.to_string())
            }
            async fn jwt(user: Option<JwtUser>) -> String { optional(user.map(|u| u.0)).await }
            async fn session(user: Option<SessionUser>) -> String {
                optional(user.map(|u| u.0)).await
            }
            let router = Router::new()
                .route("/either", get(optional))
                .route("/jwt", get(jwt))
                .route("/session", get(session))
                .with_state(container);
            for path in ["/either", "/jwt", "/session"] {
                let response = router
                    .clone()
                    .oneshot(Request::get(path).body(Body::empty())?)
                    .await?;
                // 인증 헤더가 없을 때만 익명 접근을 허용한다.
                assert_eq!(
                    to_bytes(response.into_body(), 256).await?.as_ref(),
                    b"anonymous"
                );
                for builder in [
                    Request::get(path)
                        .header("Session-Id", id)
                        .header(header::AUTHORIZATION, &bearer),
                    Request::get(path)
                        .header("Session-Id", id)
                        .header("Session-Id", id),
                    Request::get(path).header("Session-Id", "invalid"),
                    Request::get(path).header("Session-Id", "A".repeat(43)),
                    Request::get(path).header(header::AUTHORIZATION, "Bearer invalid"),
                ] {
                    let response = router.clone().oneshot(builder.body(Body::empty())?).await?;
                    // 중복, 잘못된 자격, 조회 실패는 익명 요청으로 바뀌지
                    // 않는다.
                    assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
                }
                for (name, value, exclusive) in [
                    ("Session-Id", id, "/session"),
                    ("authorization", bearer.as_str(), "/jwt"),
                ] {
                    let response = router
                        .clone()
                        .oneshot(Request::get(path).header(name, value).body(Body::empty())?)
                        .await?;
                    // 공통 추출기는 어느 쪽이든 받고 전용 추출기는 지정된
                    // 방식만 받는다.
                    if path == "/either" || path == exclusive {
                        assert_eq!(response.status(), StatusCode::OK);
                        assert_eq!(
                            to_bytes(response.into_body(), 256).await?.as_ref(),
                            user_id.to_string().as_bytes()
                        );
                    } else {
                        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
                    }
                }
            }
            Ok(())
        })
        .await
    }

    #[tokio::test]
    async fn new_sessions_load_current_permissions() -> anyhow::Result<()> {
        TestContext::run(1, |context| async move {
            let (container, user_id) = fixture(&session_only(&context, 60)).await?;
            let router = http::router(container)?;
            let data = login(&router).await?;
            let id = data["session_id"].as_str().unwrap();
            let response = router
                .clone()
                .oneshot(
                    Request::delete(format!("/api/rbac/users/{user_id}/roles/1"))
                        .header("Session-Id", id)
                        .body(Body::empty())?,
                )
                .await?;
            assert_eq!(response.status(), StatusCode::OK);
            let fresh = login(&router).await?;
            // 각 세션은 로그인 시점의 권한을 사용한다.
            assert_eq!(
                request(&router, "/api/rbac/permissions", id)
                    .await?
                    .status(),
                StatusCode::OK
            );
            assert_eq!(
                request(
                    &router,
                    "/api/rbac/permissions",
                    fresh["session_id"].as_str().unwrap()
                )
                .await?
                .status(),
                StatusCode::FORBIDDEN
            );
            Ok(())
        })
        .await
    }

    #[tokio::test]
    async fn deactivated_user_cannot_start_a_new_session() -> anyhow::Result<()> {
        TestContext::run(1, |context| async move {
            let (container, user_id) = fixture(&context.config).await?;
            let router = http::router(container)?;
            let data = login(&router).await?;
            let id = data["session_id"].as_str().unwrap();
            let response = router
                .clone()
                .oneshot(
                    Request::patch(format!("/api/auth/users/{user_id}/status"))
                        .header("Session-Id", id)
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(r#"{"status":"inactive"}"#))?,
                )
                .await?;
            assert_eq!(response.status(), StatusCode::OK);
            // 비활성 계정에는 새 세션을 발급하지 않는다.
            assert_eq!(
                login_response(&router, "/api/auth/session/login/local")
                    .await?
                    .status(),
                StatusCode::UNAUTHORIZED
            );
            Ok(())
        })
        .await
    }

    #[tokio::test]
    async fn session_me_needs_no_available_db_connection() -> anyhow::Result<()> {
        TestContext::run(1, |context| async move {
            let (container, _) = fixture(&session_only(&context, 60)).await?;
            let router = http::router(container.clone())?;
            let data = login(&router).await?;
            let id = data["session_id"].as_str().unwrap();
            let _only_connection = container.db.conn().await?;
            // 유일한 DB 연결을 점유한 상태에서도 Redis만으로 사용자 조회가
            // 끝난다.
            let me = tokio::time::timeout(
                Duration::from_secs(2),
                request(&router, "/api/auth/session/me", id),
            )
            .await??;
            assert_eq!(me.status(), StatusCode::OK);
            Ok(())
        })
        .await
    }

    #[tokio::test]
    async fn absent_settings_disable_the_corresponding_services_and_routes() -> anyhow::Result<()> {
        TestContext::run(1, |context| async move {
            let mut config = context.config.clone();
            config.auth.session = None;
            let jwt_only =
                Arc::new(Container::new(&config, espr::tracing::FilterHandle::disabled()).await?);
            let session_only = Arc::new(
                Container::new(
                    &session_only(&context, 60),
                    espr::tracing::FilterHandle::disabled(),
                )
                .await?,
            );
            // 설정이 빠진 인증 방식은 서비스와 로그인 경로를 모두 제외한다.
            assert!(jwt_only.auth.session.is_none() && jwt_only.auth.jwt.is_some());
            assert!(session_only.auth.jwt.is_none() && session_only.auth.session.is_some());
            for (container, path) in [
                (session_only.clone(), "/api/auth/jwt/login/local"),
                (session_only, "/api/auth/jwt/web/login/local"),
                (jwt_only, "/api/auth/session/login/local"),
            ] {
                let response = login_response(&http::router(container)?, path).await?;
                // 비활성 인증 수단의 로그인 핸들러는 상태 추출 전에 라우팅에서
                // 제외된다.
                assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
            }
            Ok(())
        })
        .await
    }

    #[tokio::test]
    async fn optional_user_rejects_credentials_from_disabled_method() -> anyhow::Result<()> {
        TestContext::run(1, |context| async move {
            let (session_only, user_id) = fixture(&session_only(&context, 60)).await?;
            let mut config = context.config.clone();
            config.auth.session = None;
            let jwt_only =
                Arc::new(Container::new(&config, espr::tracing::FilterHandle::disabled()).await?);
            let token = jwt_only.test_jwt().issue(user_id).await?.access_token;
            let data = login(&http::router(session_only.clone())?).await?;
            let id = data["session_id"].as_str().unwrap();
            async fn optional(_: Option<AuthenticatedUser>) {}
            for (container, request) in [
                (jwt_only, Request::get("/").header("Session-Id", id)),
                (
                    session_only,
                    Request::get("/").header(header::AUTHORIZATION, format!("Bearer {token}")),
                ),
            ] {
                let router = Router::new()
                    .route("/", get(optional))
                    .with_state(container);
                let response = router.oneshot(request.body(Body::empty())?).await?;
                // 비활성 방식으로 발급된 자격으로 인증하거나 익명 접근할 수
                // 없다.
                assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
            }
            Ok(())
        })
        .await
    }
}
