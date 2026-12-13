mod api;
mod extractor;
mod id;
mod service;

use std::sync::Arc;

use axum::Router;
use axum::routing::{get, post};
pub use extractor::SessionUser;
pub(super) use extractor::authenticate;
use id::SessionId;

use super::AuthenticatedUser;
use crate::app::Container;
use crate::app::db::{Database, DatabaseExt as _};
use crate::{Code, Error};

pub(super) const HEADER: &str = "session-id";

fn invalid_session(at: &'static str) -> Error {
    Error::new(Code::Unauthorized, "Invalid or missing session").at(at)
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct Config {
    pub ttl_seconds: u64,
}

#[derive(serde::Serialize)]
struct LoginSession {
    session_id: String,
}

pub(crate) use service::SessionService;

#[derive(Clone)]
pub(crate) struct SessionLogin {
    pub db: Arc<Database>,
    pub service: SessionService,
}

impl SessionLogin {
    async fn execute(&self, user_id: i64) -> crate::Result<LoginSession> {
        let user = self
            .db
            .with_conn_here(crate::here!(), async |handle| {
                AuthenticatedUser::load(handle, user_id).await
            })
            .await?
            .ok_or_else(|| {
                Error::new(Code::Unauthorized, "Invalid credentials or user status")
                    .at(crate::here!())
            })?;
        self.service.issue(&user).await
    }
}

pub(super) fn router() -> Router<Arc<Container>> {
    Router::new()
        .route("/login/local", post(api::login_local))
        .route("/login/google/complete", post(api::login_google))
        .route("/me", get(api::me))
        .route("/logout", post(api::logout))
        .layer(axum::middleware::map_response(super::no_store))
}

#[cfg(test)]
mod tests;
