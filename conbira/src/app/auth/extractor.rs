use std::sync::Arc;

use axum::extract::{FromRequestParts, OptionalFromRequestParts};
use axum::http::header;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};

use super::{AuthenticatedUser, jwt, session};
use crate::app::Container;
use crate::app::http::response::ApiResponse;

impl FromRequestParts<Arc<Container>> for AuthenticatedUser {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<Container>,
    ) -> Result<Self, Response> {
        <Self as OptionalFromRequestParts<_>>::from_request_parts(parts, state)
            .await?
            .ok_or_else(|| {
                if state.auth.jwt.is_some() {
                    jwt::bearer_rejection("Authentication required")
                } else {
                    ApiResponse::<()>::from(
                        crate::Error::new(crate::Code::Unauthorized, "Authentication required")
                            .at(crate::here!()),
                    )
                    .into_response()
                }
            })
    }
}

impl OptionalFromRequestParts<Arc<Container>> for AuthenticatedUser {
    type Rejection = Response;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<Container>,
    ) -> Result<Option<Self>, Response> {
        match (
            parts.headers.contains_key(header::AUTHORIZATION),
            parts.headers.contains_key(session::HEADER),
        ) {
            (false, false) => Ok(None),
            (true, true) => Err(ApiResponse::<()>::from(
                crate::Error::new(crate::Code::Unauthorized, "Multiple credentials")
                    .at(crate::here!()),
            )
            .into_response()),
            (true, false) => jwt::authenticate(&parts.headers, state.auth.jwt.as_ref())
                .map_err(jwt::bearer_rejection),
            (false, true) => session::authenticate(&parts.headers, state.auth.session.as_ref())
                .await
                .map_err(|error| ApiResponse::<()>::from(error).into_response()),
        }
    }
}
