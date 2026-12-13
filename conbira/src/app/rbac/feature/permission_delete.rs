use std::sync::Arc;

use crate::app::db::{Database, DatabaseExt as _};
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}
impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }
    pub async fn execute(&self, id: i64) -> crate::Result<()> {
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                if !crate::app::rbac::repository::permission::delete(handle, id).await? {
                    return Err(
                        crate::Error::new(crate::Code::NotFound, "Permission not found")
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
        caller.require_permission("rbac.permission.manage", crate::here!())?;
        usecase.execute(id).await?;
        Ok(ApiResponse::empty())
    }
}
