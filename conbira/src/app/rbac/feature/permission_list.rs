use std::sync::Arc;

use crate::app::db::{Database, DatabaseExt as _};
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}
impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }
    pub async fn execute(&self) -> crate::Result<Vec<crate::app::rbac::entity::Permission>> {
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                crate::app::rbac::repository::permission::list(handle).await
            })
            .await
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::auth::AuthenticatedUser;
    use crate::app::http::response::ApiResult;
    pub type ResponseData = Vec<crate::app::rbac::entity::Permission>;
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        caller: AuthenticatedUser,
    ) -> ApiResult<ResponseData> {
        caller.require_permission("rbac.read", crate::here!())?;
        Ok(usecase.execute().await?.into())
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use std::sync::Arc;

        use axum::body::{Body, to_bytes};
        use axum::http::{Request, StatusCode, header};
        use tower::ServiceExt as _;

        #[tokio::test]
        async fn rejects_missing_invalid_and_insufficient_authentication() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(1, |context| async move {
                let container = Arc::new(context.container().await?);
                let router = crate::app::http::router(Arc::clone(&container))?;
                let issue = |subject: &str, user: serde_json::Value| -> anyhow::Result<String> {
                    Ok(container
                        .test_jwt()
                        .access
                        .issue(subject, user.as_object().unwrap().clone())?
                        .token)
                };
                let denied = issue(
                    "42",
                    serde_json::json!({"id": 42, "status": "active", "permissions": []}),
                )?;
                let invalid_claims = issue(
                    "43",
                    serde_json::json!({"id": 42, "status": "active", "permissions": ["rbac.read"]}),
                )?;
                for (auth, expected) in [
                    (None, StatusCode::UNAUTHORIZED),
                    (Some("Bearer invalid".to_owned()), StatusCode::UNAUTHORIZED),
                    (
                        Some(format!("Bearer {invalid_claims}")),
                        StatusCode::UNAUTHORIZED,
                    ),
                    (Some(format!("Bearer {denied}")), StatusCode::FORBIDDEN),
                ] {
                    let mut request = Request::builder().uri("/api/rbac/permissions");
                    if let Some(auth) = auth {
                        request = request.header(header::AUTHORIZATION, auth);
                    }
                    let response = router.clone().oneshot(request.body(Body::empty())?).await?;
                    // 인증과 토큰 권한에 따라 요청을 거부한다.
                    assert_eq!(response.status(), expected);
                }
                Ok(())
            })
            .await
        }

        #[tokio::test]
        async fn returns_empty_or_id_ordered_permission_list_with_token_permission()
        -> anyhow::Result<()> {
            crate::test_support::TestContext::run(1, |context| async move {
                let container = Arc::new(context.container().await?);
                let router = crate::app::http::router(Arc::clone(&container))?;
                {
                    let mut connection = container.db.conn().await?;
                    sqlx::query("TRUNCATE conbira_rbac_permissions CASCADE")
                        .execute(connection.handle().conn())
                        .await?;
                }
                let claims =
                    serde_json::json!({"id": 42, "status": "active", "permissions": ["rbac.read"]});
                let allowed = container
                    .test_jwt()
                    .access
                    .issue("42", claims.as_object().unwrap().clone())?
                    .token;
                let request = || {
                    Request::builder()
                        .uri("/api/rbac/permissions")
                        .header(header::AUTHORIZATION, format!("Bearer {allowed}"))
                        .body(Body::empty())
                        .unwrap()
                };
                let response = router.clone().oneshot(request()).await?;
                assert_eq!(response.status(), StatusCode::OK);
                let body: serde_json::Value =
                    serde_json::from_slice(&to_bytes(response.into_body(), 4096).await?)?;
                // 등록된 권한이 없으면 data는 빈 배열이다.
                assert_eq!(body, serde_json::json!({"code": "OK", "data": []}));
                {
                    let mut connection = container.db.conn().await?;
                    sqlx::query(
                        "INSERT INTO conbira_rbac_permissions VALUES
                        (20, 'second', 'Second', 'Two'),
                        (10, 'first', 'First', 'One')",
                    )
                    .execute(connection.handle().conn())
                    .await?;
                }
                let response = router.oneshot(request()).await?;
                assert_eq!(response.status(), StatusCode::OK);
                let body: serde_json::Value =
                    serde_json::from_slice(&to_bytes(response.into_body(), 4096).await?)?;
                // 토큰 권한으로 접근하며 모든 권한의 네 필드를 ID 순서로
                // 반환한다.
                assert_eq!(
                    body,
                    serde_json::json!({"code": "OK", "data": [
                        {"id": 10, "code": "first", "name": "First", "description": "One"},
                        {"id": 20, "code": "second", "name": "Second", "description": "Two"}
                    ]})
                );
                Ok(())
            })
            .await
        }
    }
}
