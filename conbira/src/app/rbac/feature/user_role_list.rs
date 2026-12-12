use std::sync::Arc;

use crate::app::db::{Database, DatabaseExt as _};
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}
impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }
    pub async fn execute(
        &self,
        user_id: i64,
    ) -> crate::Result<Vec<crate::app::rbac::entity::Role>> {
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                if crate::app::auth::repository::user::find_by_id(handle, user_id)
                    .await?
                    .is_none()
                {
                    return Err(crate::Error::new(crate::Code::NotFound, "User not found")
                        .at(crate::here!()));
                }
                crate::app::rbac::repository::user_role::list_by_user_id(handle, user_id).await
            })
            .await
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
        ApiPath(user_id): ApiPath<i64>,
    ) -> ApiResult<Vec<crate::app::rbac::entity::Role>> {
        claims.require_permission("rbac.read", crate::here!())?;
        Ok(usecase.execute(user_id).await?.into())
    }
}
