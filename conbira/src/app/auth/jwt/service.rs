use std::sync::Arc;

use super::{Config, refresh_token};
use crate::app::auth::AuthenticatedUser;
use crate::app::db::{Database, DatabaseExt as _};
use crate::error::ResultExt as _;

#[derive(serde::Serialize)]
pub(crate) struct LoginTokens {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: i64,
    pub claims: AuthenticatedUser,
}

#[derive(Clone)]
pub(crate) struct JwtService {
    pub(crate) db: Arc<Database>,
    pub(crate) access: Arc<espr::jwt::TokenService>,
    pub(crate) refresh_tokens: Arc<refresh_token::RefreshTokenService>,
}

impl JwtService {
    pub(crate) fn from_config(db: Arc<Database>, config: &Config) -> crate::Result<Self> {
        let keys = config
            .ed25519
            .load()
            .map_err_internal("Failed to load Ed25519 keys", crate::here!())?;
        let access = espr::jwt::TokenService::new(&config.access_token, &keys)
            .map_err_internal("Failed to initialize jwt", crate::here!())?;
        Ok(Self {
            db,
            access: Arc::new(access),
            refresh_tokens: Arc::new(refresh_token::RefreshTokenService::new(
                config.refresh_token.clone(),
            )),
        })
    }

    pub(crate) async fn issue(&self, user_id: i64) -> crate::Result<LoginTokens> {
        self.db
            .with_tx_here(crate::here!(), async |handle| {
                let user = AuthenticatedUser::load(handle, user_id)
                    .await?
                    .ok_or_else(|| {
                        crate::Error::new(
                            crate::Code::Unauthorized,
                            "Invalid credentials or user status",
                        )
                        .at(crate::here!())
                    })?;
                let refresh = self.refresh_tokens.issue(handle, user.id).await?;
                self.issue_tokens(user, refresh.token)
            })
            .await
    }

    pub(crate) async fn refresh(&self, refresh_token: &str) -> crate::Result<LoginTokens> {
        let unauthorized =
            |at| crate::Error::new(crate::Code::Unauthorized, "Invalid refresh token").at(at);
        self.db
            .with_tx_here(crate::here!(), async |handle| {
                let record = self
                    .refresh_tokens
                    .find_valid(handle, refresh_token)
                    .await?
                    .ok_or_else(|| unauthorized(crate::here!()))?;
                let user = AuthenticatedUser::load(handle, record.user_id)
                    .await?
                    .ok_or_else(|| unauthorized(crate::here!()))?;
                let now = jiff::Timestamp::now();
                if record.absolute_expires_at <= now {
                    return Err(unauthorized(crate::here!()));
                }
                let remaining = record.expires_at.duration_since(now);
                let renew =
                    renewal_required(remaining).ok_or_else(|| unauthorized(crate::here!()))?;
                if renew {
                    self.refresh_tokens
                        .extend_expiration(handle, &record, now)
                        .await?;
                }
                self.issue_tokens(user, refresh_token.to_owned())
            })
            .await
    }

    pub(crate) async fn logout(&self, token: &str) -> crate::Result<()> {
        self.db
            .with_tx_here(crate::here!(), async |handle| {
                self.refresh_tokens.revoke(handle, token).await?;
                Ok(())
            })
            .await
    }

    fn issue_tokens(
        &self,
        claims: AuthenticatedUser,
        refresh_token: String,
    ) -> crate::Result<LoginTokens> {
        let issued = self
            .access
            .issue(&claims.id.to_string(), claims.clone().try_into()?)
            .map_err_internal("Failed to issue access token", crate::here!())?;
        Ok(LoginTokens {
            access_token: issued.token,
            refresh_token,
            expires_at: issued.expires_at.as_second(),
            claims,
        })
    }
}

fn renewal_required(remaining: jiff::SignedDuration) -> Option<bool> {
    (remaining > jiff::SignedDuration::ZERO)
        .then_some(remaining <= jiff::SignedDuration::from_secs(72 * 60 * 60))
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
