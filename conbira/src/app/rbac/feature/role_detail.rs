use std::sync::Arc;

use crate::app::DatabaseExt as _;
use crate::app::db::Database;
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}
impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }
    pub async fn execute(&self, role_id: i64) -> crate::Result<crate::app::rbac::entity::Role> {
        let mut connection = self.db.acquire_conn(crate::here!()).await?;
        crate::app::rbac::repository::role::find_by_id(&mut connection.handle(), role_id)
            .await?
            .ok_or_else(|| {
                crate::Error::new(crate::Code::NotFound, "Role not found").at(crate::here!())
            })
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::auth::claims::UserClaims;
    use crate::app::http::extract::ApiPath;
    use crate::app::http::response::ApiResult;
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        claims: UserClaims,
        ApiPath(role_id): ApiPath<i64>,
    ) -> ApiResult<crate::app::rbac::entity::Role> {
        claims.require_permission("rbac.read", crate::here!())?;
        Ok(usecase.execute(role_id).await?.into())
    }
}
