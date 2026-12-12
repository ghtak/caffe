pub mod entity;
mod feature;
pub mod repository;
pub mod usecase;
use std::sync::Arc;

use crate::app::Container;

pub fn router() -> axum::Router<Arc<Container>> {
    axum::Router::new()
        .route(
            "/",
            axum::routing::post(feature::sample_create::endpoint::handler)
                .get(feature::sample_search::endpoint::handler),
        )
        .route(
            "/{id}",
            axum::routing::put(feature::sample_update::endpoint::handler)
                .get(feature::sample_read::endpoint::handler),
        )
}

#[cfg(test)]
mod tests {
    mod contract {
        use std::sync::Arc;

        use axum::body::{Body, to_bytes};
        use axum::http::{Request, StatusCode, header};
        use tower::ServiceExt as _;

        #[tokio::test]
        async fn sample_routes_create_read_update_and_search() -> anyhow::Result<()> {
            crate::test_support::TestContext::run(4, |context| async move {
                let router = crate::app::http::router(Arc::new(context.container().await?))?;
                let response = router
                    .clone()
                    .oneshot(
                        Request::post("/api/samples")
                            .header(header::CONTENT_TYPE, "application/json")
                            .body(Body::from(r#"{"name":"First"}"#))?,
                    )
                    .await?;
                assert_eq!(response.status(), StatusCode::OK);
                let created: serde_json::Value =
                    serde_json::from_slice(&to_bytes(response.into_body(), 4096).await?)?;
                let id = created["data"]["id"].as_i64().unwrap();
                let response = router
                    .clone()
                    .oneshot(
                        Request::put(format!("/api/samples/{id}"))
                            .header(header::CONTENT_TYPE, "application/json")
                            .body(Body::from(r#"{"name":"Updated"}"#))?,
                    )
                    .await?;
                assert_eq!(response.status(), StatusCode::OK);
                let response = router
                    .clone()
                    .oneshot(Request::get(format!("/api/samples/{id}")).body(Body::empty())?)
                    .await?;
                let read: serde_json::Value =
                    serde_json::from_slice(&to_bytes(response.into_body(), 4096).await?)?;
                assert_eq!(read["data"]["name"], "Updated");
                let response = router
                    .oneshot(Request::get("/api/samples?name=Updated").body(Body::empty())?)
                    .await?;
                let search: serde_json::Value =
                    serde_json::from_slice(&to_bytes(response.into_body(), 4096).await?)?;
                assert_eq!(search["data"]["items"].as_array().unwrap().len(), 1);
                assert_eq!(search["data"]["items"][0]["id"], id);
                Ok(())
            })
            .await
        }
    }
}
