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
        command: crate::app::file_asset::service::UploadRequest,
    ) -> crate::Result<crate::app::file_asset::service::UploadTicket> {
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                self.service.prepare_upload(handle, command).await
            })
            .await
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::auth::AuthenticatedUser;
    use crate::app::http::extract::ApiJson;
    use crate::app::http::response::ApiResult;
    #[derive(serde::Deserialize, espr_derive::Validate)]
    pub struct RequestBody {
        pub original_filename: String,
        pub size_bytes: i64,
        pub content_type: String,
    }
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        caller: AuthenticatedUser,
        ApiJson(body): ApiJson<RequestBody>,
    ) -> ApiResult<crate::app::file_asset::service::UploadTicket> {
        caller.require_permission("file_asset.manage", crate::here!())?;
        let command = crate::app::file_asset::service::UploadRequest {
            uploaded_by: caller.id,
            original_filename: body.original_filename,
            size_bytes: body.size_bytes,
            content_type: body.content_type,
        };
        Ok(usecase.execute(command).await?.into())
    }
}
