use std::sync::Arc;

use crate::app::db::Database;
use crate::app::file_asset::service::FileAssetService;
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
    service: Arc<FileAssetService>,
}
impl UseCase {
    pub fn new(db: Arc<Database>, service: Arc<FileAssetService>) -> Self { Self { db, service } }
    pub fn execute(&self) {
        let db = Arc::clone(&self.db);
        let service = Arc::clone(&self.service);
        let runtime = tokio::runtime::Handle::current();
        tokio::task::spawn_blocking(move || {
            runtime.block_on(async move {
                if let Err(error) = service.cleanup(&db).await {
                    tracing::error!(%error, "File asset cleanup task failed");
                }
            })
        });
    }
}
pub mod endpoint {
    use axum::extract::State;
    use axum::http::StatusCode;

    use crate::app::auth::AuthenticatedUser;
    use crate::app::http::response::{ApiResponse, ApiResult};
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        caller: AuthenticatedUser,
    ) -> ApiResult<()> {
        caller.require_permission("file_asset.manage", crate::here!())?;
        usecase.execute();
        Ok(ApiResponse::empty().with_status(StatusCode::ACCEPTED))
    }
}
