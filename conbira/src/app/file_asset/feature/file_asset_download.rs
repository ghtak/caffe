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
    pub async fn execute(
        &self,
        id: uuid::Uuid,
    ) -> crate::Result<crate::app::file_asset::service::DownloadTicket> {
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                self.service.prepare_download(handle, id).await
            })
            .await
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::auth::AuthenticatedUser;
    use crate::app::http::extract::ApiPath;
    use crate::app::http::response::ApiResult;
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        caller: AuthenticatedUser,
        ApiPath(id): ApiPath<uuid::Uuid>,
    ) -> ApiResult<crate::app::file_asset::service::DownloadTicket> {
        caller.require_permission("file_asset.list.read", crate::here!())?;
        Ok(usecase.execute(id).await?.into())
    }
}
