use std::sync::Arc;

use crate::app::DatabaseExt as _;
use crate::app::db::Database;
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}
impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }
    pub async fn execute(
        &self,
        role_id: i64,
    ) -> crate::Result<Vec<crate::app::rbac::entity::Permission>> {
        let mut connection = self.db.acquire_conn(crate::here!()).await?;
        let mut handle = connection.handle();
        if crate::app::rbac::repository::role::find_by_id(&mut handle, role_id)
            .await?
            .is_none()
        {
            return Err(
                crate::Error::new(crate::Code::NotFound, "Role not found").at(crate::here!())
            );
        }
        crate::app::rbac::repository::role_permission::list_by_role_id(&mut handle, role_id).await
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
    ) -> ApiResult<Vec<crate::app::rbac::entity::Permission>> {
        claims.require_permission("rbac.read", crate::here!())?;
        Ok(usecase.execute(role_id).await?.into())
    }
}
