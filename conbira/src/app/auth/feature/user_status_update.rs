use std::sync::Arc;

use crate::app::auth::entity::UserStatus;
use crate::app::auth::repository::user;
use crate::app::db::{Database, DatabaseExt as _};

pub struct Command {
    pub id: i64,
    pub status: UserStatus,
}

impl Command {
    pub fn new(id: i64, status: UserStatus) -> Self { Self { id, status } }
}

#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}

impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }

    pub async fn execute(&self, command: Command) -> crate::Result<()> {
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                if !user::update_status(handle, command.id, command.status).await? {
                    return Err(crate::Error::new(crate::Code::NotFound, "User not found")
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
    use crate::app::auth::entity::UserStatus;
    use crate::app::http::extract::{ApiJson, ApiPath};
    use crate::app::http::response::{ApiResponse, ApiResult};

    #[derive(Debug, serde::Deserialize, espr_derive::Validate)]
    pub struct RequestBody {
        pub status: UserStatus,
    }

    pub async fn handler(
        State(usecase): State<super::UseCase>,
        caller: AuthenticatedUser,
        ApiPath(id): ApiPath<i64>,
        ApiJson(request): ApiJson<RequestBody>,
    ) -> ApiResult<()> {
        caller.require_permission("auth.user.manage", crate::here!())?;
        usecase
            .execute(super::Command::new(id, request.status))
            .await?;
        Ok(ApiResponse::empty())
    }
}
