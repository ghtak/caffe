mod api;
mod claims;
mod extractor;
pub mod refresh_token;
mod repository;
mod service;
mod web;

use std::sync::Arc;

use axum::Router;
use axum::routing::{get, post};
pub use extractor::JwtUser;
pub(super) use extractor::{authenticate, bearer_rejection};
pub(crate) use service::{JwtService, LoginTokens};

use crate::app::Container;

#[derive(Debug, Clone, serde::Deserialize)]
pub struct Config {
    #[serde(flatten)]
    pub access_token: espr::jwt::Config,
    pub ed25519: espr::jwt::ed25519::Base64Config,
    pub refresh_token: refresh_token::Config,
}

pub(super) fn router() -> Router<Arc<Container>> {
    Router::new()
        .route("/login/local", post(api::login_local))
        .route("/login/google/complete", post(api::login_google))
        .route("/refresh", post(api::refresh))
        .route("/logout", post(api::logout))
        .route("/me", get(api::me))
        .route("/web/login/local", post(web::login_local))
        .route("/web/login/google/complete", post(web::login_google))
        .route("/web/refresh", post(web::refresh))
        .route("/web/logout", post(web::logout))
        .layer(tower_cookies::CookieManagerLayer::new())
        .layer(axum::middleware::map_response(super::no_store))
}
