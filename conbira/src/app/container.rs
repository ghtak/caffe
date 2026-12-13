use std::sync::Arc;

use espr::cache;

use crate::app::auth::google_oidc::GoogleOidcService;
use crate::app::db;
use crate::config::Config;
use crate::error::ResultExt;

pub struct Container {
    pub config: Config,
    pub tracing_filters: espr::tracing::FilterHandle,
    pub auth: crate::app::auth::usecase::AuthUseCases,
    pub sample: crate::app::sample::usecase::SampleUseCases,
    pub rbac: crate::app::rbac::usecase::RbacUseCases,
    pub board: crate::app::board::usecase::BoardUseCases,
    pub file_asset: crate::app::file_asset::usecase::FileAssetUseCases,
    pub file_asset_service: Arc<crate::app::file_asset::service::FileAssetService>,
    pub db: Arc<db::Database>,
    pub cache: espr::cache::Cache,
    pub http_server: espr::http::Server,
    pub password_hash_service: Arc<crate::app::auth::password_hash::PasswordHashService>,
    pub dummy_password_hash: String,
    pub google_oidc_service: Option<Arc<GoogleOidcService>>,
}

impl Container {
    pub async fn new(
        config: &Config,
        tracing_filters: espr::tracing::FilterHandle,
    ) -> crate::Result<Self> {
        config.auth.validate()?;
        let db = Arc::new(
            db::Database::new(&config.database)
                .await
                .map_err_internal("Failed to initialize database", crate::here!())?,
        );

        let cache = cache::Cache::new(&config.cache)
            .await
            .map_err_internal("Failed to initialize cache", crate::here!())?;

        let tls = config
            .tls
            .as_ref()
            .filter(|tls| !(tls.cert_chain.trim().is_empty() && tls.private_key.trim().is_empty()))
            .map(|tls| tls.load())
            .transpose()
            .map_err_internal("Failed to load TLS configuration", crate::here!())?;
        let http_server = espr::http::Server::new(&config.http, tls)
            .await
            .map_err_internal("Failed to initialize http", crate::here!())?;

        let password_hash_service =
            crate::app::auth::password_hash::PasswordHashService::new(&config.auth.password_hash)?;
        let password_hash_service = Arc::new(password_hash_service);
        let dummy_password_hash = password_hash_service
            .hash("dummy login password".into())
            .await?;

        let jwt = config
            .auth
            .jwt
            .as_ref()
            .map(|settings| {
                crate::app::auth::jwt::JwtService::from_config(Arc::clone(&db), settings)
            })
            .transpose()?;
        let session = config.auth.session.as_ref().map(|settings| {
            crate::app::auth::session::SessionService::new(cache.clone(), settings)
        });
        let google_oidc_service = match &config.auth.google_oidc {
            Some(config) => Some(Arc::new(GoogleOidcService::new(config).await?)),
            None => None,
        };

        let auth = crate::app::auth::usecase::AuthUseCases::new(
            &db,
            &cache,
            &password_hash_service,
            &dummy_password_hash,
            jwt,
            session,
            &google_oidc_service,
        );
        let sample = crate::app::sample::usecase::SampleUseCases::new(&db);
        let file_asset_service = Arc::new(crate::app::file_asset::service::FileAssetService::new(
            config.file_asset.clone(),
        )?);
        let file_asset =
            crate::app::file_asset::usecase::FileAssetUseCases::new(&db, &file_asset_service);
        let rbac = crate::app::rbac::usecase::RbacUseCases::new(&db);
        let board = crate::app::board::usecase::BoardUseCases::new(&db, &file_asset_service);
        Ok(Self {
            board,
            rbac,
            auth,
            sample,
            config: config.clone(),
            tracing_filters,
            file_asset,
            file_asset_service,
            db,
            cache,
            http_server,
            password_hash_service,
            dummy_password_hash,
            google_oidc_service,
        })
    }
}
