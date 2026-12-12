use std::sync::Arc;

use crate::app::db::{Database, DatabaseExt as _};
use crate::app::sample::entity::Sample;
use crate::app::sample::repository::{self, NewSample};

pub struct Command {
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
                let sample = NewSample { name: command.name };
                repository::insert(handle, &sample).await
            })
            .await
    }
}

pub mod endpoint {
    use axum::extract::State;
    use espr_derive::Validate;
    use serde::Deserialize;

    use crate::app::http::extract::ApiJson;
    use crate::app::http::response::ApiResult;
    use crate::app::sample::entity::Sample;

    #[derive(Debug, Deserialize, Validate)]
    pub struct RequestBody {
        pub name: String,
    }

    pub type ResponseData = Sample;

    pub async fn handler(
        State(usecase): State<super::UseCase>,
        ApiJson(body): ApiJson<RequestBody>,
    ) -> ApiResult<ResponseData> {
        let sample = usecase.execute(super::Command { name: body.name }).await?;
        Ok(sample.into())
    }
}
