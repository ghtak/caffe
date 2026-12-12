use std::sync::Arc;

use crate::app::auth::entity::UserStatus;
use crate::app::auth::repository::user;
use crate::app::auth::service::login_tokens;
use crate::app::auth::service::refresh_token::RefreshTokenService;
use crate::app::db::{Database, DatabaseExt as _};
fn renewal_required(remaining: jiff::SignedDuration) -> Option<bool> {
    (remaining > jiff::SignedDuration::ZERO)
        .then_some(remaining <= jiff::SignedDuration::from_secs(72 * 60 * 60))
}

#[derive(Clone)]
pub struct UseCase {
    db: Arc<Database>,
    jwt_token_service: Arc<espr::jwt::TokenService>,
    refresh_token_service: Arc<RefreshTokenService>,
}
impl UseCase {
    pub fn new(
        db: Arc<Database>,
        jwt_token_service: Arc<espr::jwt::TokenService>,
        refresh_token_service: Arc<RefreshTokenService>,
    ) -> Self {
        Self {
            db,
            jwt_token_service,
            refresh_token_service,
        }
    }
    pub async fn execute(&self, refresh_token: &str) -> crate::Result<login_tokens::LoginTokens> {
        let unauthorized =
            |at| crate::Error::new(crate::Code::Unauthorized, "Invalid refresh token").at(at);
        self.db
            .with_tx_here(crate::here!(), async |handle| {
                let record = self
                    .refresh_token_service
                    .find_valid(handle, refresh_token)
                    .await?
                    .ok_or_else(|| unauthorized(crate::here!()))?;
                let user = user::find_by_id(handle, record.user_id)
                    .await?
                    .ok_or_else(|| unauthorized(crate::here!()))?;
                if !matches!(user.status, UserStatus::Registered | UserStatus::Active) {
                    return Err(unauthorized(crate::here!()));
                }
                let now = jiff::Timestamp::now();
                if record.absolute_expires_at <= now {
                    return Err(unauthorized(crate::here!()));
                }
                let remaining = record.expires_at.duration_since(now);
                let renew =
                    renewal_required(remaining).ok_or_else(|| unauthorized(crate::here!()))?;
                if renew {
                    self.refresh_token_service
                        .extend_expiration(handle, &record, now)
                        .await?;
                }
                let tokens = login_tokens::issue_tokens(
                    handle,
                    &self.jwt_token_service,
                    &user,
                    refresh_token.to_owned(),
                )
                .await?;
                Ok(tokens)
            })
            .await
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::http::extract::ApiJson;
    use crate::app::http::response::ApiResult;

    #[derive(serde::Deserialize)]
    pub struct RequestBody {
        pub(crate) refresh_token: String,
    }
    impl espr::validate::Validate for RequestBody {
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
    pub async fn handler(
        State(usecase): State<super::UseCase>,
        ApiJson(request): ApiJson<RequestBody>,
    ) -> ApiResult<crate::app::auth::service::login_tokens::LoginTokens> {
        Ok(usecase.execute(&request.refresh_token).await?.into())
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use super::super::renewal_required;
        #[test]
        fn renewal_boundary_is_inclusive_and_expired_is_rejected() {
            let boundary = jiff::SignedDuration::from_secs(72 * 60 * 60);
            assert_eq!(
                renewal_required(boundary + jiff::SignedDuration::from_nanos(1)),
                Some(false)
            );
            assert_eq!(renewal_required(boundary), Some(true));
            assert_eq!(
                renewal_required(jiff::SignedDuration::from_nanos(1)),
                Some(true)
            );
            assert_eq!(renewal_required(jiff::SignedDuration::ZERO), None);
        }
    }
}
