use std::sync::Arc;

use crate::app::db::{Database, DatabaseExt as _};
use crate::app::sample::entity::Sample;
use crate::app::sample::repository;
use crate::{Code, Error};

pub struct Command {
    pub id: i64,
    pub name: String,
}

#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
}
impl UseCase {
    pub fn new(db: Arc<Database>) -> Self { Self { db } }
    pub async fn execute(&self, command: Command) -> crate::Result<Sample> {
        self.db
            .with_conn_here(crate::here!(), async |handle| {
                let mut sample = repository::find_by_id(handle, command.id)
                    .await?
                    .ok_or_else(|| {
                        Error::new(Code::NotFound, "Sample not found").at(crate::here!())
                    })?;
                sample.name = command.name;
                repository::update(handle, &sample).await?.ok_or_else(|| {
                    Error::new(Code::NotFound, "Sample not found").at(crate::here!())
                })
            })
            .await
    }
}

pub mod endpoint {
    use axum::extract::State;
    use espr_derive::Validate;
    use serde::Deserialize;

    use crate::app::http::extract::{ApiJson, ApiPath};
    use crate::app::http::response::ApiResult;
    use crate::app::sample::entity::Sample;

    #[derive(Debug, Deserialize, Validate)]
    pub struct RequestBody {
        pub name: String,
    }

    pub type ResponseData = Sample;

    pub async fn handler(
        State(usecase): State<super::UseCase>,
        ApiPath(id): ApiPath<i64>,
        ApiJson(request): ApiJson<RequestBody>,
    ) -> ApiResult<ResponseData> {
        let sample = usecase
            .execute(super::Command {
                id,
                name: request.name,
            })
            .await?;
        Ok(sample.into())
    }
}
