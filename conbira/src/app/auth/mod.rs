pub mod entity;
mod extractor;
mod feature;
pub mod google_oidc;
pub mod jwt;
pub mod password_hash;
pub mod repository;
pub mod session;
pub mod usecase;
mod user;

use std::sync::Arc;

use axum::routing::{get, post};
pub use feature::user_create_local;
pub use jwt::JwtUser;
pub use session::SessionUser;
pub use user::AuthenticatedUser;

use crate::app::Container;

#[derive(Debug, Clone, serde::Deserialize)]
pub struct Config {
    pub session: Option<session::Config>,
    pub jwt: Option<jwt::Config>,
    pub password_hash: password_hash::Config,
    pub google_oidc: Option<google_oidc::Config>,
}

impl Config {
    pub(crate) fn validate(&self) -> crate::Result<()> {
        if self.jwt.is_none() && self.session.is_none() {
            return Err(crate::Error::new(
                crate::Code::InvalidConfiguration,
                "Configure auth.jwt or auth.session",
            )
            .at(crate::here!()));
        }
        if self
            .session
            .as_ref()
            .is_some_and(|config| !(1..=i64::MAX as u64 / 1000).contains(&config.ttl_seconds))
        {
            return Err(crate::Error::new(
                crate::Code::InvalidConfiguration,
                "Invalid auth.session.ttl_seconds",
            )
            .at(crate::here!()));
        }
        Ok(())
    }
}

pub fn router(auth: &usecase::AuthUseCases) -> axum::Router<Arc<Container>> {
    let mut router = axum::Router::new()
        .route(
            "/login/google",
            post(feature::user_login_google::endpoint::handler)
                .layer(axum::middleware::map_response(no_store)),
        )
        .route("/users", get(feature::user_search::endpoint::handler))
        .route("/users/{id}", get(feature::user_detail::endpoint::handler))
        .route(
            "/users/local",
            post(feature::user_create_local::endpoint::handler),
        )
        .route(
            "/users/{id}/status",
            axum::routing::patch(feature::user_status_update::endpoint::handler),
        );
    if auth.jwt.is_some() {
        router = router.nest("/jwt", jwt::router());
    }
    if auth.session.is_some() {
        router = router.nest("/session", session::router());
    }
    router
}

async fn no_store(mut response: axum::response::Response) -> axum::response::Response {
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-store"),
    );
    response
}

#[cfg(test)]
mod tests {
    mod contract {
        use super::super::*;

        fn jwt_settings() -> anyhow::Result<toml::Value> {
            let settings: toml::Table =
                toml::from_str(include_str!("../../../tests/fixtures/config.toml"))?;
            Ok(settings["auth"].clone())
        }

        #[test]
        fn jwt_requires_keys_and_refresh_settings_even_with_sessions() -> anyhow::Result<()> {
            for key in ["ed25519", "refresh_token"] {
                let mut settings = jwt_settings()?;
                settings
                    .as_table_mut()
                    .unwrap()
                    .insert("session".into(), toml::toml! { ttl_seconds = 60 }.into());
                settings["jwt"].as_table_mut().unwrap().remove(key);
                assert!(settings.try_into::<Config>().is_err(), "{key}");
            }
            Ok(())
        }

        #[test]
        fn requires_at_least_one_authentication_method() -> anyhow::Result<()> {
            let mut settings = jwt_settings()?;
            settings.as_table_mut().unwrap().remove("jwt");
            let config: Config = settings.try_into()?;
            // 로그인 방식이 하나도 없으면 기동 전에 거절한다.
            assert_eq!(
                config.validate().unwrap_err().code,
                crate::Code::InvalidConfiguration
            );
            Ok(())
        }

        #[test]
        fn session_configuration_requires_a_valid_redis_ttl() -> anyhow::Result<()> {
            let mut config: Config = jwt_settings()?.try_into()?;
            // 기존 설정은 세션 설정 없이 JWT 전용으로 동작한다.
            config.validate()?;
            for ttl_seconds in [0, u64::MAX] {
                config.session = Some(session::Config { ttl_seconds });
                // JWT가 있어도 잘못된 세션 TTL은 거절한다.
                assert_eq!(
                    config.validate().unwrap_err().code,
                    crate::Code::InvalidConfiguration
                );
            }
            Ok(())
        }
    }
}
