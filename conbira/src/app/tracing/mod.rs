mod feature;
mod usecase;

use std::sync::Arc;

use crate::app::Container;

pub fn router() -> axum::Router<Arc<Container>> {
    axum::Router::new().route(
        "/filters/{target}",
        axum::routing::put(feature::filter_update::endpoint::handler),
    )
}

#[cfg(test)]
mod tests {
    mod contract {
        use std::sync::Arc;

        use axum::body::{Body, to_bytes};
        use axum::http::{Request, StatusCode, header};
        use tower::ServiceExt as _;

        fn token(
            container: &crate::app::Container,
            permissions: &[&str],
        ) -> anyhow::Result<String> {
            let claims =
                serde_json::json!({"id": 42, "status": "active", "permissions": permissions});
            Ok(container
                .test_jwt()
                .access
                .issue("42", claims.as_object().unwrap().clone())?
                .token)
        }

        #[tokio::test]
        async fn filter_update_requires_authentication_and_permission() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(1, |context| async move {
                let container = Arc::new(context.container().await?);
                let router = crate::app::http::router(Arc::clone(&container))?;
                let granted = token(&container, &["tracing.filter.manage"])?;
                let denied = token(&container, &["rbac.read"])?;
                for (authorization, expected) in [
                    (None, StatusCode::UNAUTHORIZED),
                    (Some("Bearer invalid".to_owned()), StatusCode::UNAUTHORIZED),
                    (Some(format!("Bearer {denied}")), StatusCode::FORBIDDEN),
                    (
                        Some(format!("Bearer {granted}")),
                        StatusCode::INTERNAL_SERVER_ERROR,
                    ),
                ] {
                    let mut request = Request::builder()
                        .method("PUT")
                        .uri("/api/tracing/filters/console");
                    if let Some(authorization) = authorization {
                        request = request.header(header::AUTHORIZATION, authorization);
                    }
                    let response = router
                        .clone()
                        .oneshot(
                            request
                                .header(header::CONTENT_TYPE, "application/json")
                                .body(Body::from(
                                    serde_json::json!({"filter": "info"}).to_string(),
                                ))?,
                        )
                        .await?;
                    // 인증과 이 작업에 필요한 권한이 모두 필요하다.
                    assert_eq!(response.status(), expected);
                }
                let response = router
                    .oneshot(
                        Request::put("/api/tracing/filters/console")
                            .header(header::AUTHORIZATION, format!("Bearer {granted}"))
                            .header(header::CONTENT_TYPE, "application/json")
                            .body(Body::from(
                                serde_json::json!({"filter": "info"}).to_string(),
                            ))?,
                    )
                    .await?;
                // 테스트 컨텍스트는 로깅 레이어가 없어 설정 오류로 실패한다.
                assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
                let body: serde_json::Value =
                    serde_json::from_slice(&to_bytes(response.into_body(), 4096).await?)?;
                assert_eq!(body["code"], "INVALID_CONFIGURATION");
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn filter_update_rejects_unknown_target_and_invalid_bodies() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(1, |context| async move {
                let container = Arc::new(context.container().await?);
                let router = crate::app::http::router(Arc::clone(&container))?;
                let authorization =
                    format!("Bearer {}", token(&container, &["tracing.filter.manage"])?);
                for (target, body) in [
                    ("unknown", r#"{"filter": "info"}"#),
                    ("console", r#"{"filter": 1}"#),
                    ("console", "{}"),
                    ("console", "{"),
                ] {
                    let response = router
                        .clone()
                        .oneshot(
                            Request::put(format!("/api/tracing/filters/{target}"))
                                .header(header::AUTHORIZATION, &authorization)
                                .header(header::CONTENT_TYPE, "application/json")
                                .body(Body::from(body))?,
                        )
                        .await?;
                    // 알 수 없는 대상과 잘못된 본문은 모두 400 응답이다.
                    assert_eq!(
                        response.status(),
                        StatusCode::BAD_REQUEST,
                        "{target} {body}"
                    );
                    let result: serde_json::Value =
                        serde_json::from_slice(&to_bytes(response.into_body(), 4096).await?)?;
                    assert_eq!(result["code"], "INVALID_REQUEST");
                }
                Ok(())
            })
            .await
        }
    }
}
