use std::sync::Arc;

use crate::app::board::entity::PostSummary;
use crate::app::board::repository::post;
use crate::app::db::{Database, DatabaseExt as _};
pub struct Query {
    pub search: Option<String>,
    pub author_id: Option<i64>,
    pub board_slug: String,
    pub page: u32,
    pub page_size: u32,
}
pub struct Output {
    pub items: Vec<PostSummary>,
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
                let mut items = post::search(
                    handle,
                    &post::Criteria {
                        search: query.search.as_deref(),
                        author_id: query.author_id,
                        board_slug: &query.board_slug,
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

    use crate::app::board::entity::PostSummary;
    use crate::app::http::extract::ApiQuery;
    use crate::app::http::response::ApiResult;

    #[derive(serde::Deserialize, espr_derive::Validate)]
    pub struct RequestQuery {
        /// 제목 또는 본문 LIKE 부분 검색. %와 _는 SQL 와일드카드.
        pub search: Option<String>,
        pub author_id: Option<i64>,
        pub board_slug: String,
        pub page: Option<u32>,
        pub page_size: Option<u32>,
    }

    #[derive(serde::Serialize)]
    pub struct ResponseData {
        pub items: Vec<PostSummary>,
        pub page: u32,
        pub page_size: u32,
        pub has_next: bool,
    }

    pub async fn handler(
        State(usecase): State<super::UseCase>,
        ApiQuery(request): ApiQuery<RequestQuery>,
    ) -> ApiResult<ResponseData> {
        let page = request.page.unwrap_or(1);
        let page_size = request.page_size.unwrap_or(20);
        let output = usecase
            .execute(super::Query {
                search: request.search,
                author_id: request.author_id,
                board_slug: request.board_slug,
                page,
                page_size,
            })
            .await?;
        Ok(ResponseData {
            items: output.items,
            page,
            page_size,
            has_next: output.has_next,
        }
        .into())
    }
}
