use std::sync::Arc;

use crate::app::auth::service::refresh_token::RefreshTokenService;
use crate::app::db::{Database, DatabaseExt as _};
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
    service: Arc<RefreshTokenService>,
}
impl UseCase {
    pub fn new(db: Arc<Database>, service: Arc<RefreshTokenService>) -> Self {
        Self { db, service }
    }
    pub async fn execute(&self, token: &str) -> crate::Result<()> {
        self.db
            .with_tx_here(crate::here!(), async |handle| {
                self.service.revoke(handle, token).await?;
                Ok(())
            })
            .await
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::auth::feature::user_token_refresh::endpoint::RequestBody;
    use crate::app::http::extract::ApiJson;
    use crate::app::http::response::{ApiResponse, ApiResult};
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        ApiJson(request): ApiJson<RequestBody>,
    ) -> ApiResult<()> {
        usecase.execute(&request.refresh_token).await?;
        Ok(ApiResponse::empty())
    }
}
