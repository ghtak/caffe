use std::sync::Arc;

use crate::app::db::{Database, DatabaseExt as _};
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}
impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }
    pub async fn execute(&self) -> crate::Result<Vec<crate::app::rbac::entity::Role>> {
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                crate::app::rbac::repository::role::list(handle).await
            })
            .await
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::auth::AuthenticatedUser;
    use crate::app::http::response::ApiResult;
    pub type ResponseData = Vec<crate::app::rbac::entity::Role>;
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        caller: AuthenticatedUser,
    ) -> ApiResult<ResponseData> {
        caller.require_permission("rbac.read", crate::here!())?;
        Ok(usecase.execute().await?.into())
    }
}
