use std::sync::Arc;

use crate::app::Container;

pub struct AuthUseCases {
    pub(crate) user_login_google: crate::app::auth::feature::user_login_google::UseCase,
    pub(crate) user_login_google_complete:
        crate::app::auth::feature::user_login_google_complete::UseCase,

    pub(crate) user_login_local: crate::app::auth::feature::user_login_local::UseCase,
    pub(crate) user_logout: crate::app::auth::feature::user_logout::UseCase,
    pub(crate) user_token_refresh: crate::app::auth::feature::user_token_refresh::UseCase,

    pub(crate) user_detail: crate::app::auth::feature::user_detail::UseCase,
    pub(crate) user_search: crate::app::auth::feature::user_search::UseCase,
    pub(crate) user_status_update: crate::app::auth::feature::user_status_update::UseCase,

    pub create_local_user: crate::app::auth::user_create_local::UseCase,
}

impl axum::extract::FromRef<Arc<Container>> for crate::app::auth::user_create_local::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.auth.create_local_user.clone() }
}

impl axum::extract::FromRef<Arc<Container>> for crate::app::auth::feature::user_detail::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.auth.user_detail.clone() }
}

impl axum::extract::FromRef<Arc<Container>> for crate::app::auth::feature::user_search::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.auth.user_search.clone() }
}

impl axum::extract::FromRef<Arc<Container>>
    for crate::app::auth::feature::user_status_update::UseCase
{
    fn from_ref(container: &Arc<Container>) -> Self { container.auth.user_status_update.clone() }
}

impl axum::extract::FromRef<Arc<Container>> for crate::app::auth::feature::user_logout::UseCase {
    fn from_ref(container: &Arc<Container>) -> Self { container.auth.user_logout.clone() }
}

impl axum::extract::FromRef<Arc<Container>>
    for crate::app::auth::feature::user_token_refresh::UseCase
{
    fn from_ref(container: &Arc<Container>) -> Self { container.auth.user_token_refresh.clone() }
}

impl axum::extract::FromRef<Arc<Container>>
    for crate::app::auth::feature::user_login_local::UseCase
{
    fn from_ref(container: &Arc<Container>) -> Self { container.auth.user_login_local.clone() }
}

impl axum::extract::FromRef<Arc<Container>>
    for crate::app::auth::feature::user_login_google::UseCase
{
    fn from_ref(container: &Arc<Container>) -> Self { container.auth.user_login_google.clone() }
}

impl axum::extract::FromRef<Arc<Container>>
    for crate::app::auth::feature::user_login_google_complete::UseCase
{
    fn from_ref(container: &Arc<Container>) -> Self {
        container.auth.user_login_google_complete.clone()
    }
}

impl AuthUseCases {
    pub(crate) fn new(
        db: &Arc<crate::app::db::Database>,
        cache: &espr::cache::Cache,
        password_hash_service: &Arc<crate::app::auth::service::password_hash::PasswordHashService>,
        dummy_password_hash: &str,
        jwt_token_service: &Arc<espr::jwt::TokenService>,
        refresh_token_service: &Arc<crate::app::auth::service::refresh_token::RefreshTokenService>,
        google_oidc_service: &Option<
            Arc<crate::app::auth::service::google_oidc::GoogleOidcService>,
        >,
    ) -> Self {
        Self {
            user_login_google: crate::app::auth::feature::user_login_google::UseCase::new(
                cache.clone(),
                google_oidc_service.clone(),
            ),
            user_login_google_complete:
                crate::app::auth::feature::user_login_google_complete::UseCase::new(
                    Arc::clone(db),
                    cache.clone(),
                    google_oidc_service.clone(),
                    Arc::clone(jwt_token_service),
                    Arc::clone(refresh_token_service),
                ),
            user_login_local: crate::app::auth::feature::user_login_local::UseCase::new(
                Arc::clone(db),
                Arc::clone(password_hash_service),
                Arc::from(dummy_password_hash),
                Arc::clone(jwt_token_service),
                Arc::clone(refresh_token_service),
            ),
            user_logout: crate::app::auth::feature::user_logout::UseCase::new(
                Arc::clone(db),
                Arc::clone(refresh_token_service),
            ),
            user_token_refresh: crate::app::auth::feature::user_token_refresh::UseCase::new(
                Arc::clone(db),
                Arc::clone(jwt_token_service),
                Arc::clone(refresh_token_service),
            ),
            user_detail: crate::app::auth::feature::user_detail::UseCase::new(Arc::clone(db)),
            user_search: crate::app::auth::feature::user_search::UseCase::new(Arc::clone(db)),
            user_status_update: crate::app::auth::feature::user_status_update::UseCase::new(
                Arc::clone(db),
            ),

            create_local_user: crate::app::auth::user_create_local::UseCase::new(
                Arc::clone(db),
                Arc::clone(password_hash_service),
            ),
        }
    }
}

impl axum::extract::FromRef<Arc<Container>>
    for crate::app::auth::feature::web_session::SessionConfig
{
    fn from_ref(container: &Arc<Container>) -> Self {
        Self {
            ttl_seconds: container.config.auth.refresh_token.ttl_seconds,
        }
    }
}
