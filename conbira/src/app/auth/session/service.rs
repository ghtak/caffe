use std::time::Duration;

use super::{AuthenticatedUser, Config, LoginSession, SessionId};
use crate::error::ResultExt as _;
use crate::{Code, Error};

#[derive(Clone)]
pub(crate) struct SessionService {
    cache: espr::cache::Cache,
    ttl: Duration,
}

impl SessionService {
    pub(crate) fn new(cache: espr::cache::Cache, config: &Config) -> Self {
        Self {
            cache,
            ttl: Duration::from_secs(config.ttl_seconds),
        }
    }

    pub(super) async fn issue(&self, user: &AuthenticatedUser) -> crate::Result<LoginSession> {
        let id = SessionId::generate()?;
        let value = serde_json::to_vec(user)
            .map_err_internal("Failed to encode session", crate::here!())?;
        self.cache
            .set_with_ttl(id.cache_key(), value, self.ttl)
            .await
            .map_err_internal("Failed to store session", crate::here!())?;
        Ok(LoginSession {
            session_id: id.into_string(),
        })
    }

    pub(super) async fn get(&self, id: &SessionId) -> crate::Result<AuthenticatedUser> {
        let value: Vec<u8> = self
            .cache
            .get(id.cache_key())
            .await
            .map_err_internal("Failed to read session", crate::here!())?
            .ok_or_else(|| Error::new(Code::Unauthorized, "Invalid session").at(crate::here!()))?;
        serde_json::from_slice(&value).map_err_internal("Failed to decode session", crate::here!())
    }

    pub(super) async fn revoke(&self, id: &SessionId) -> crate::Result<()> {
        self.cache
            .take::<_, Vec<u8>>(id.cache_key())
            .await
            .map_err_internal("Failed to revoke session", crate::here!())?;
        Ok(())
    }
}
