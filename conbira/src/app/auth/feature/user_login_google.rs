use std::sync::Arc;
use std::time::Duration;

use espr::cache::Cache;
use openidconnect::CsrfToken;
use openidconnect::url::Url;

use crate::app::auth::service::google_oidc::GoogleOidcService;
use crate::{Code, Error, Result};

pub(in crate::app::auth::feature) fn state_key(state: &str, browser_proof: &str) -> String {
    format!(
        "conbira:auth:google-oidc:{}:{state}{browser_proof}",
        state.len()
    )
}

#[derive(serde::Serialize)]
pub struct Output {
    pub authorization_url: Url,
    pub state: String,
    pub browser_proof: String,
}

#[derive(Clone)]
pub struct UseCase {
    cache: Cache,
    oidc: Option<Arc<GoogleOidcService>>,
}
impl UseCase {
    pub fn new(cache: Cache, oidc: Option<Arc<GoogleOidcService>>) -> Self { Self { cache, oidc } }
    pub async fn execute(&self) -> Result<Output> {
        let oidc = self.oidc.as_ref().ok_or_else(|| {
            Error::new(Code::NotFound, "Google login is disabled").at(crate::here!())
        })?;
        let login = oidc.begin_login();
        let state = login.state.value().to_owned();
        let browser_proof = CsrfToken::new_random().secret().to_owned();
        let key = state_key(&state, &browser_proof);
        let value =
            serde_json::to_string(&login.state).expect("Google login state is JSON-serializable");
        self.cache
            .set_with_ttl(key, value, Duration::from_secs(300))
            .await
            .map_err(|_| {
                Error::new(Code::Busy, "Google login is temporarily unavailable").at(crate::here!())
            })?;
        Ok(Output {
            authorization_url: login.authorization_url,
            state,
            browser_proof,
        })
    }
}

pub mod endpoint {
    use axum::extract::State;

    use crate::app::http::response::ApiResult;

    pub async fn handler(State(usecase): State<super::UseCase>) -> ApiResult<super::Output> {
        let output = usecase.execute().await?;
        Ok(output.into())
    }
}
