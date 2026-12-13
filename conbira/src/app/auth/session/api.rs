use axum::extract::State;
use axum::http::HeaderMap;

use super::{
    AuthenticatedUser, LoginSession, SessionLogin, SessionService, SessionUser, extractor,
    invalid_session,
};
use crate::app::auth::feature::{user_login_google_complete, user_login_local};
use crate::app::http::extract::ApiJson;
use crate::app::http::response::{ApiResponse, ApiResult};

pub(super) async fn login_local(
    State(login): State<user_login_local::UseCase>,
    State(session): State<SessionLogin>,
    ApiJson(command): ApiJson<user_login_local::Command>,
) -> ApiResult<LoginSession> {
    let id = login.execute(command).await?;
    Ok(session.execute(id).await?.into())
}

pub(super) async fn login_google(
    State(login): State<user_login_google_complete::UseCase>,
    State(session): State<SessionLogin>,
    ApiJson(command): ApiJson<user_login_google_complete::Command>,
) -> ApiResult<LoginSession> {
    let id = login.execute(command).await?;
    Ok(session.execute(id).await?.into())
}

pub(super) async fn me(SessionUser(user): SessionUser) -> ApiResult<AuthenticatedUser> {
    Ok(user.into())
}

pub(super) async fn logout(
    State(service): State<SessionService>,
    headers: HeaderMap,
) -> ApiResult<()> {
    let id = extractor::session_id(&headers)?.ok_or_else(|| invalid_session(crate::here!()))?;
    service.revoke(&id).await?;
    Ok(ApiResponse::empty())
}
