use std::sync::Arc;

use crate::app::db::{Database, DatabaseExt as _};
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}
impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }
    pub async fn execute(&self, id: i64, author_id: i64) -> crate::Result<()> {
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                if !crate::app::board::repository::comment::delete(handle, id, author_id).await? {
                    return Err(
                        crate::Error::new(crate::Code::NotFound, "Comment not found")
                            .at(crate::here!()),
                    );
                }
                Ok(())
            })
            .await
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::auth::AuthenticatedUser;
    use crate::app::http::extract::ApiPath;
    use crate::app::http::response::{ApiResponse, ApiResult};

    pub async fn handler(
        State(usecase): State<super::UseCase>,
        caller: AuthenticatedUser,
        ApiPath(id): ApiPath<i64>,
    ) -> ApiResult<()> {
        usecase.execute(id, caller.id).await?;
        Ok(ApiResponse::empty())
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use axum::body::{Body, to_bytes};
        use axum::http::{Request, StatusCode};
        use tower::ServiceExt as _;

        use crate::app::auth::AuthenticatedUser;
        use crate::app::auth::entity::UserStatus;

        #[tokio::test]
        async fn author_deletes_comment_once_and_list_masks_content_preserving_reply()
        -> anyhow::Result<()> {
            crate::test_support::TestContext::run(2, |context| async move {
                let mut conn = context.db.conn().await?;
                sqlx::raw_sql(include_str!("../../../../migrations/0020_posts.sql")).execute(conn.handle().conn()).await?;
                sqlx::raw_sql("INSERT INTO conbira_auth_users (nickname, status) VALUES ('author', 'active'), ('other', 'active'); INSERT INTO conbira_posts (board_slug, author_id, title, comment_count) VALUES ('free', 1, 'post', 2); INSERT INTO conbira_post_comments (post_id, author_id, content, parent_id) VALUES (1, 1, 'private old content', NULL), (1, 2, 'reply', 1)").execute(conn.handle().conn()).await?;
                drop(conn);
                let container = std::sync::Arc::new(context.container().await?);
                let router = crate::app::http::router(container.clone())?;
                let token = |id: i64| -> anyhow::Result<String> { Ok(container.test_jwt().access.issue(&id.to_string(), AuthenticatedUser::new(id, UserStatus::Active, vec![]).try_into()?)?.token) };
                for (id, expected) in [(2, StatusCode::NOT_FOUND), (1, StatusCode::OK), (1, StatusCode::NOT_FOUND)] {
                    let response = router.clone().oneshot(Request::delete("/api/board/comments/1").header("Authorization", format!("Bearer {}", token(id)?)).body(Body::empty())?).await?;
                    assert_eq!(response.status(), expected);
                }
                let response = router.oneshot(Request::get("/api/board/posts/1/comments").body(Body::empty())?).await?;
                let body: serde_json::Value = serde_json::from_slice(&to_bytes(response.into_body(), 65536).await?)?;
                assert_eq!(body["data"][0]["is_deleted"], true);
                assert_eq!(body["data"][0]["content"], "");
                assert_eq!(body["data"][1]["content"], "reply");
                let mut conn = context.db.conn().await?;
                let count: i32 = sqlx::query_scalar("SELECT comment_count FROM conbira_posts WHERE id = 1").fetch_one(conn.handle().conn()).await?;
                assert_eq!(count, 1);
                Ok(())
            }).await
        }
    }
}
