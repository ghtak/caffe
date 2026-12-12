use std::sync::Arc;

use crate::app::db::{Database, DatabaseExt as _};
use crate::app::sample::entity::Sample;
use crate::app::sample::repository;
use crate::{Code, Error};

#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}
impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }
    pub async fn execute(&self, id: i64) -> crate::Result<Sample> {
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                repository::find_by_id(handle, id).await?.ok_or_else(|| {
                    Error::new(Code::NotFound, "Sample not found").at(crate::here!())
                })
            })
            .await
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::http::extract::ApiPath;
    use crate::app::http::response::ApiResult;
    use crate::app::sample::entity::Sample;

    pub type ResponseData = Sample;

    pub async fn handler(
        State(usecase): State<super::UseCase>,
        ApiPath(id): ApiPath<i64>,
    ) -> ApiResult<ResponseData> {
        Ok(usecase.execute(id).await?.into())
    }
}
