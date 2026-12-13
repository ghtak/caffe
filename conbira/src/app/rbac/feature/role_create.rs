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
        command: crate::app::rbac::repository::role::NewRole,
    ) -> crate::Result<crate::app::rbac::entity::Role> {
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                crate::app::rbac::repository::role::insert(handle, &command).await
            })
            .await
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::auth::AuthenticatedUser;
    use crate::app::http::extract::ApiJson;
    use crate::app::http::response::ApiResult;
    #[derive(Debug, serde::Deserialize, espr_derive::Validate)]
    pub struct RequestBody {
        pub code: String,
        pub name: String,
        pub description: String,
    }
    pub type ResponseData = crate::app::rbac::entity::Role;
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        caller: AuthenticatedUser,
        ApiJson(request): ApiJson<RequestBody>,
    ) -> ApiResult<ResponseData> {
        caller.require_permission("rbac.role.manage", crate::here!())?;
        let command = crate::app::rbac::repository::role::NewRole {
            code: request.code,
            name: request.name,
            description: request.description,
        };
        Ok(usecase.execute(command).await?.into())
    }
}
