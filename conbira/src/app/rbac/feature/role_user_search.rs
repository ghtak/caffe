use std::sync::Arc;

use crate::app::auth::entity::UserStatus;
use crate::app::auth::repository::user::Criteria;
use crate::app::db::{Database, DatabaseExt as _};
use crate::app::rbac::repository::{role, user_role};
use crate::app::utils::trim_nonempty;
pub struct Query {
    pub role_id: i64,
    pub name: Option<String>,
    pub email: Option<String>,
    pub status: Option<UserStatus>,
    pub page: u32,
    pub page_size: u32,
}
pub struct Output {
    pub items: Vec<crate::app::rbac::repository::user_role::RoleCandidate>,
    pub has_next: bool,
}
#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}
impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }
    pub async fn execute(&self, query: Query) -> crate::Result<Output> {
        if query.page == 0 || !(1..=100).contains(&query.page_size) {
            return Err(crate::Error::new(
                crate::Code::InvalidRequest,
                "Invalid page or page size",
            )
            .at(crate::here!()));
        }
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                if role::find_by_id(handle, query.role_id).await?.is_none() {
                    return Err(crate::Error::new(crate::Code::NotFound, "Role not found")
                        .at(crate::here!()));
                }
                let mut items = user_role::search_candidates(
                    handle,
                    query.role_id,
                    &Criteria {
                        name: trim_nonempty(query.name.as_deref()),
                        email: trim_nonempty(query.email.as_deref()),
                        status: query.status,
                        limit: i64::from(query.page_size) + 1,
                        offset: i64::from(query.page - 1) * i64::from(query.page_size),
                    },
                )
                .await?;
                let has_next = items.len() > query.page_size as usize;
                items.truncate(query.page_size as usize);
                Ok(Output { items, has_next })
            })
            .await
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::auth::AuthenticatedUser;
    use crate::app::auth::entity::UserStatus;
    use crate::app::http::extract::{ApiPath, ApiQuery};
    use crate::app::http::response::ApiResult;

    #[derive(Debug, serde::Deserialize, espr_derive::Validate)]
    pub struct RequestQuery {
        pub name: Option<String>,
        pub email: Option<String>,
        pub status: Option<UserStatus>,
        pub page: Option<u32>,
        pub page_size: Option<u32>,
    }

    #[derive(serde::Serialize)]
    pub struct UserDto {
        pub id: i64,
        pub nickname: String,
        pub emails: Vec<String>,
        pub status: UserStatus,
        pub created_at: jiff::Timestamp,
        pub assigned: bool,
    }

    #[derive(serde::Serialize)]
    pub struct ResponseData {
        pub items: Vec<UserDto>,
        pub page: u32,
        pub page_size: u32,
        pub has_next: bool,
    }

    pub async fn handler(
        State(usecase): State<super::UseCase>,
        caller: AuthenticatedUser,
        ApiPath(role_id): ApiPath<i64>,
        ApiQuery(query): ApiQuery<RequestQuery>,
    ) -> ApiResult<ResponseData> {
        caller.require_permissions(&["rbac.read", "auth.user.read"], crate::here!())?;
        let page = query.page.unwrap_or(1);
        let page_size = query.page_size.unwrap_or(20);
        let output = usecase
            .execute(super::Query {
                role_id,
                name: query.name,
                email: query.email,
                status: query.status,
                page,
                page_size,
            })
            .await?;
        Ok(ResponseData {
            items: output
                .items
                .into_iter()
                .map(|user| UserDto {
                    id: user.id,
                    nickname: user.nickname,
                    emails: user.emails,
                    status: user.status,
                    created_at: user.created_at,
                    assigned: user.assigned,
                })
                .collect(),
            page,
            page_size,
            has_next: output.has_next,
        }
        .into())
    }
}
