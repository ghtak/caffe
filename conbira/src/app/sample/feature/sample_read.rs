use std::sync::Arc;

use crate::app::DatabaseExt as _;
use crate::app::container::db::Database;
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
        let mut connection = self.db.acquire_conn(crate::here!()).await?;
        repository::find_by_id(&mut connection.handle(), id)
            .await?
            .ok_or_else(|| Error::new(Code::NotFound, "Sample not found").at(crate::here!()))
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
