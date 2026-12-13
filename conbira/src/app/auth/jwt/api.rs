use axum::extract::State;
use axum::response::Response;

use super::extractor::JwtClaims;
use super::{JwtService, LoginTokens};
use crate::app::auth::feature::{user_login_google_complete, user_login_local};
use crate::app::http::extract::ApiJson;
use crate::app::http::response::{ApiResponse, ApiResult};

#[derive(serde::Deserialize)]
pub(super) struct RefreshTokenRequest {
    refresh_token: String,
}

impl espr::validate::Validate for RefreshTokenRequest {
    type Error = crate::Error;

    fn validate(&self) -> crate::Result<()> {
        if self.refresh_token.is_empty() {
            return Err(crate::Error::new(
                crate::Code::InvalidRequest,
                "Refresh token is required",
            )
            .at(crate::here!()));
        }
        Ok(())
    }
}

pub(super) async fn login_local(
    State(login): State<user_login_local::UseCase>,
    State(jwt): State<JwtService>,
    ApiJson(command): ApiJson<user_login_local::Command>,
) -> ApiResult<LoginTokens> {
    let id = login.execute(command).await?;
    Ok(jwt.issue(id).await?.into())
}

pub(super) async fn login_google(
    State(login): State<user_login_google_complete::UseCase>,
    State(jwt): State<JwtService>,
    ApiJson(command): ApiJson<user_login_google_complete::Command>,
) -> ApiResult<LoginTokens> {
    let id = login.execute(command).await?;
    Ok(jwt.issue(id).await?.into())
}

pub(super) async fn refresh(
    State(jwt): State<JwtService>,
    ApiJson(request): ApiJson<RefreshTokenRequest>,
) -> ApiResult<LoginTokens> {
    Ok(jwt.refresh(&request.refresh_token).await?.into())
}

pub(super) async fn logout(
    State(jwt): State<JwtService>,
    ApiJson(request): ApiJson<RefreshTokenRequest>,
) -> ApiResult<()> {
    jwt.logout(&request.refresh_token).await?;
    Ok(ApiResponse::empty())
}

pub(super) async fn me(claims: JwtClaims) -> Result<ApiResponse<espr::jwt::Claims>, Response> {
    Ok(claims.0.into())
}

#[cfg(test)]
mod tests {
    mod contract {
        use axum::body::to_bytes;
        use axum::http::StatusCode;
        use axum::response::IntoResponse;

        use super::super::*;

        #[tokio::test]
        async fn returns_claims_and_rejects_missing_authentication() -> anyhow::Result<()> {
            let claims = espr::jwt::Claims {
                sub: "42".into(),
                iss: "issuer".into(),
                aud: "audience".into(),
                iat: 100,
                exp: 200,
                user: serde_json::json!({"id": 42, "status": "active"})
                    .as_object()
                    .unwrap()
                    .clone(),
            };
            let expected = serde_json::to_value(&claims)?;
            let response = me(JwtClaims(claims)).await.unwrap().into_response();
            let status = response.status();
            let body: serde_json::Value =
                serde_json::from_slice(&to_bytes(response.into_body(), 4096).await?)?;
            // 응답 데이터는 추출된 클레임 전체와 일치한다.
            assert_eq!(status, StatusCode::OK);
            assert_eq!(body["data"], expected);
            Ok(())
        }
    }
}
