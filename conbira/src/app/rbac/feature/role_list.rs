use std::sync::Arc;

use crate::app::DatabaseExt as _;
use crate::app::db::Database;
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}
impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }
    pub async fn execute(&self) -> crate::Result<Vec<crate::app::rbac::entity::Role>> {
        let mut connection = self.db.acquire_conn(crate::here!()).await?;
        crate::app::rbac::repository::role::list(&mut connection.handle()).await
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::auth::claims::UserClaims;
    use crate::app::http::response::ApiResult;
    pub type ResponseData = Vec<crate::app::rbac::entity::Role>;
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        claims: UserClaims,
    ) -> ApiResult<ResponseData> {
        claims.require_permission("rbac.read", crate::here!())?;
        Ok(usecase.execute().await?.into())
    }
}
