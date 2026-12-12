use std::sync::Arc;

use crate::app::DatabaseExt as _;
use crate::app::db::Database;
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}
impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }
    pub async fn execute(&self, user_id: i64, role_id: i64) -> crate::Result<()> {
        let mut connection = self.db.acquire_conn(crate::here!()).await?;
        crate::app::rbac::repository::user_role::insert(&mut connection.handle(), user_id, role_id)
            .await?;
        Ok(())
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::auth::claims::UserClaims;
    use crate::app::http::extract::ApiPath;
    use crate::app::http::response::{ApiResponse, ApiResult};
    #[derive(serde::Deserialize)]
    pub struct RequestPath {
        user_id: i64,
        role_id: i64,
    }
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        claims: UserClaims,
        ApiPath(RequestPath { user_id, role_id }): ApiPath<RequestPath>,
    ) -> ApiResult<()> {
        claims.require_permission("rbac.user_role.manage", crate::here!())?;
        usecase.execute(user_id, role_id).await?;
        Ok(ApiResponse::empty())
    }
}
