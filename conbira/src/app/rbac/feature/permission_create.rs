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
        command: crate::app::rbac::repository::permission::NewPermission,
    ) -> crate::Result<crate::app::rbac::entity::Permission> {
        let mut connection = self.db.acquire_conn(crate::here!()).await?;
        crate::app::rbac::repository::permission::insert(&mut connection.handle(), &command).await
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::auth::claims::UserClaims;
    use crate::app::http::extract::ApiJson;
    use crate::app::http::response::ApiResult;
    #[derive(Debug, serde::Deserialize, espr_derive::Validate)]
    pub struct RequestBody {
        pub code: String,
        pub name: String,
        pub description: String,
    }
    pub type ResponseData = crate::app::rbac::entity::Permission;
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        claims: UserClaims,
        ApiJson(request): ApiJson<RequestBody>,
    ) -> ApiResult<ResponseData> {
        claims.require_permission("rbac.permission.manage", crate::here!())?;
        let command = crate::app::rbac::repository::permission::NewPermission {
            code: request.code,
            name: request.name,
            description: request.description,
        };
        Ok(usecase.execute(command).await?.into())
    }
}
