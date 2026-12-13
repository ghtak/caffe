use std::sync::Arc;

use crate::app::db::{Database, DatabaseExt as _};
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}
impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }
    pub async fn execute(&self, role_id: i64, permission_id: i64) -> crate::Result<()> {
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                if !crate::app::rbac::repository::role_permission::delete(
                    handle,
                    role_id,
                    permission_id,
                )
                .await?
                {
                    return Err(crate::Error::new(
                        crate::Code::NotFound,
                        "Role permission not found",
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
    #[derive(serde::Deserialize)]
    pub struct RequestPath {
        role_id: i64,
        permission_id: i64,
    }
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        caller: AuthenticatedUser,
        ApiPath(RequestPath {
            role_id,
            permission_id,
        }): ApiPath<RequestPath>,
    ) -> ApiResult<()> {
        caller.require_permission("rbac.role.manage", crate::here!())?;
        usecase.execute(role_id, permission_id).await?;
        Ok(ApiResponse::empty())
    }
}
