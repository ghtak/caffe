use std::sync::Arc;

use crate::app::db::{Database, DatabaseExt as _};
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}
impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }
    pub async fn execute(&self, user_id: i64, role_id: i64) -> crate::Result<()> {
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                if !crate::app::rbac::repository::user_role::delete(handle, user_id, role_id)
                    .await?
                {
                    return Err(
                        crate::Error::new(crate::Code::NotFound, "User role not found")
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
    #[derive(serde::Deserialize)]
    pub struct RequestPath {
        user_id: i64,
        role_id: i64,
    }
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        caller: AuthenticatedUser,
        ApiPath(RequestPath { user_id, role_id }): ApiPath<RequestPath>,
    ) -> ApiResult<()> {
        caller.require_permission("rbac.user_role.manage", crate::here!())?;
        usecase.execute(user_id, role_id).await?;
        Ok(ApiResponse::empty())
    }
}
