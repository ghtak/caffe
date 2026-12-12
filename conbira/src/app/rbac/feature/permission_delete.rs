use std::sync::Arc;

use crate::app::DatabaseExt as _;
use crate::app::db::Database;
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}
impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }
    pub async fn execute(&self, id: i64) -> crate::Result<()> {
        let mut connection = self.db.acquire_conn(crate::here!()).await?;
        if !crate::app::rbac::repository::permission::delete(&mut connection.handle(), id).await? {
            return Err(
                crate::Error::new(crate::Code::NotFound, "Permission not found").at(crate::here!()),
            );
        }
        Ok(())
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::auth::claims::UserClaims;
    use crate::app::http::extract::ApiPath;
    use crate::app::http::response::{ApiResponse, ApiResult};
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        claims: UserClaims,
        ApiPath(id): ApiPath<i64>,
    ) -> ApiResult<()> {
        claims.require_permission("rbac.permission.manage", crate::here!())?;
        usecase.execute(id).await?;
        Ok(ApiResponse::empty())
    }
}
