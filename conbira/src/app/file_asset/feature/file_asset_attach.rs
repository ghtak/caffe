use std::sync::Arc;

use crate::app::db::{Database, DatabaseExt as _};
use crate::app::file_asset::service::FileAssetService;
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
    service: Arc<FileAssetService>,
}
impl UseCase {
    pub fn new(db: Arc<Database>, service: Arc<FileAssetService>) -> Self { Self { db, service } }
    pub async fn execute(&self, id: uuid::Uuid) -> crate::Result<()> {
        use crate::app::file_asset::service::FileAssetStatus;
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                if !self
                    .service
                    .change_status(
                        handle,
                        id,
                        FileAssetStatus::Pending,
                        FileAssetStatus::Attached,
                    )
                    .await?
                {
                    return Err(crate::Error::new(
                        crate::Code::InvalidRequest,
                        "File asset is missing or not pending",
                    )
                    .at(crate::here!()));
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
        ApiPath(id): ApiPath<uuid::Uuid>,
    ) -> ApiResult<()> {
        caller.require_permission("file_asset.manage", crate::here!())?;
        usecase.execute(id).await?;
        Ok(ApiResponse::empty())
    }
}
