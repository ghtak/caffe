use std::sync::Arc;

use axum::extract::{FromRequestParts, OptionalFromRequestParts};
use axum::http::request::Parts;
use axum::http::{HeaderMap, header};

use super::{AuthenticatedUser, HEADER, SessionId, SessionService, invalid_session};
use crate::app::Container;
use crate::app::http::response::ApiResponse;

pub struct SessionUser(pub AuthenticatedUser);

pub(super) fn session_id(headers: &HeaderMap) -> crate::Result<Option<SessionId>> {
    if headers.contains_key(header::AUTHORIZATION) {
        return Err(invalid_session(crate::here!()));
    }
    let mut values = headers.get_all(HEADER).iter();
    let Some(value) = values.next() else {
        return Ok(None);
    };
    if values.next().is_some() {
        return Err(invalid_session(crate::here!()));
    }
    let value = value
        .to_str()
        .map_err(|_| invalid_session(crate::here!()))?;
    SessionId::parse(value).map(Some)
}

impl FromRequestParts<Arc<Container>> for SessionUser {
    type Rejection = ApiResponse<()>;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<Container>,
    ) -> Result<Self, Self::Rejection> {
        <Self as OptionalFromRequestParts<_>>::from_request_parts(parts, state)
            .await?
            .ok_or_else(|| invalid_session(crate::here!()).into())
    }
}

impl OptionalFromRequestParts<Arc<Container>> for SessionUser {
    type Rejection = ApiResponse<()>;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<Container>,
    ) -> Result<Option<Self>, Self::Rejection> {
        Ok(authenticate(&parts.headers, state.auth.session.as_ref())
            .await?
            .map(Self))
    }
}

pub(in crate::app::auth) async fn authenticate(
    headers: &HeaderMap,
    service: Option<&SessionService>,
) -> crate::Result<Option<AuthenticatedUser>> {
    let Some(id) = session_id(headers)? else {
        return Ok(None);
    };
    service
        .ok_or_else(|| invalid_session(crate::here!()))?
        .get(&id)
        .await
        .map(Some)
}
