use std::sync::Arc;

use crate::app::Container;

pub struct AuthUseCases {
    pub(crate) user_login_google: crate::app::auth::feature::user_login_google::UseCase,
    pub(crate) user_login_google_complete:
        crate::app::auth::feature::user_login_google_complete::UseCase,

    pub(crate) user_login_local: crate::app::auth::feature::user_login_local::UseCase,
    pub(crate) jwt: Option<super::jwt::JwtService>,
    pub(crate) session: Option<super::session::SessionService>,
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

impl axum::extract::FromRef<Arc<Container>> for super::jwt::JwtService {
    fn from_ref(container: &Arc<Container>) -> Self {
        container
            .auth
            .jwt
            .clone()
            .expect("JWT routes require JWT authentication")
    }
}

impl axum::extract::FromRef<Arc<Container>> for super::session::SessionService {
    fn from_ref(container: &Arc<Container>) -> Self {
        container
            .auth
            .session
            .clone()
            .expect("Session routes require session authentication")
    }
}

impl axum::extract::FromRef<Arc<Container>> for super::session::SessionLogin {
    fn from_ref(container: &Arc<Container>) -> Self {
        Self {
            db: Arc::clone(&container.db),
            service: super::session::SessionService::from_ref(container),
        }
    }
}

impl AuthUseCases {
    pub(crate) fn new(
        db: &Arc<crate::app::db::Database>,
        cache: &espr::cache::Cache,
        password_hash_service: &Arc<crate::app::auth::password_hash::PasswordHashService>,
        dummy_password_hash: &str,
        jwt: Option<super::jwt::JwtService>,
        session: Option<super::session::SessionService>,
        google_oidc_service: &Option<Arc<crate::app::auth::google_oidc::GoogleOidcService>>,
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
                ),
            user_login_local: crate::app::auth::feature::user_login_local::UseCase::new(
                Arc::clone(db),
                Arc::clone(password_hash_service),
                Arc::from(dummy_password_hash),
            ),
            jwt,
            session,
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
