use std::sync::Arc;

use crate::app::db::{Database, DatabaseExt as _};
use crate::app::file_asset::repository::{self, FileAssetSummary};
use crate::{Code, Error};
pub struct Query {
    pub page: u32,
    pub page_size: u32,
}
pub struct Output {
    pub items: Vec<FileAssetSummary>,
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
            return Err(
                Error::new(Code::InvalidRequest, "Invalid page or page size").at(crate::here!()),
            );
        }
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                let mut items = repository::list(
                    handle,
                    i64::from(query.page_size) + 1,
                    i64::from(query.page - 1) * i64::from(query.page_size),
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
    use crate::app::http::extract::ApiQuery;
    use crate::app::http::response::ApiResult;
    #[derive(serde::Deserialize, espr_derive::Validate)]
    pub struct RequestQuery {
        pub page: Option<u32>,
        pub page_size: Option<u32>,
    }
    #[derive(serde::Serialize)]
    pub struct ResponseData {
        items: Vec<crate::app::file_asset::repository::FileAssetSummary>,
        page: u32,
        page_size: u32,
        has_next: bool,
    }
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        caller: AuthenticatedUser,
        ApiQuery(query): ApiQuery<RequestQuery>,
    ) -> ApiResult<ResponseData> {
        caller.require_permission("file_asset.list.read", crate::here!())?;
        let page = query.page.unwrap_or(1);
        let page_size = query.page_size.unwrap_or(20);
        let output = usecase.execute(super::Query { page, page_size }).await?;
        Ok(ResponseData {
            items: output.items,
            page,
            page_size,
            has_next: output.has_next,
        }
        .into())
    }
}
