use std::sync::Arc;

use espr::{cache, sqlxdb};

use crate::app::auth::service::google_oidc::GoogleOidcService;
use crate::config::Config;
use crate::error::ResultExt;

pub mod db {
    pub type Database = espr::sqlxdb::Database<sqlx::Postgres>;
    pub type Handle<'a> = espr::sqlxdb::Handle<'a, sqlx::Postgres>;
    pub type QueryBuilder = sqlx::QueryBuilder<sqlx::Postgres>;
}

pub struct Container {
    pub config: Config,
    pub auth: crate::app::auth::usecase::AuthUseCases,
    pub sample: crate::app::sample::usecase::SampleUseCases,
    pub rbac: crate::app::rbac::usecase::RbacUseCases,
    pub board: crate::app::board::usecase::BoardUseCases,
    pub file_asset: crate::app::file_asset::usecase::FileAssetUseCases,
    pub file_asset_service: Arc<crate::app::file_asset::service::FileAssetService>,
    pub db: Arc<db::Database>,
    pub cache: espr::cache::Cache,
    pub http_server: espr::http::Server,
    pub password_hash_service: Arc<crate::app::auth::service::password_hash::PasswordHashService>,
    pub dummy_password_hash: String,
    pub jwt_token_service: Arc<espr::jwt::TokenService>,
    pub refresh_token_service: Arc<crate::app::auth::service::refresh_token::RefreshTokenService>,
    pub google_oidc_service: Option<Arc<GoogleOidcService>>,
}

impl Container {
    pub async fn new(config: &Config) -> crate::Result<Self> {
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

        let password_hasher = Arc::new(
            espr::hash::argon2::Hasher::new(&config.argon2)
                .map_err_internal("Failed to initialize password hasher", crate::here!())?,
        );
        let password_hash_service =
            crate::app::auth::service::password_hash::PasswordHashService::new(
                password_hasher,
                &config.auth.password_hash,
            )?;
        let password_hash_service = Arc::new(password_hash_service);
        let dummy_password_hash = password_hash_service
            .hash("dummy login password".into())
            .await?;

        let jwt_keys = config
            .ed25519
            .load()
            .map_err_internal("Failed to load Ed25519 keys", crate::here!())?;
        let jwt_token_service = espr::jwt::TokenService::new(&config.jwt, &jwt_keys)
            .map_err_internal("Failed to initialize jwt", crate::here!())?;

        let jwt_token_service = Arc::new(jwt_token_service);
        let refresh_token_service =
            crate::app::auth::service::refresh_token::RefreshTokenService::new(
                config.auth.refresh_token.clone(),
            );
        let refresh_token_service = Arc::new(refresh_token_service);
        let google_oidc_service = match &config.auth.google_oidc {
            Some(config) => Some(Arc::new(GoogleOidcService::new(config).await?)),
            None => None,
        };

        let auth = crate::app::auth::usecase::AuthUseCases::new(
            &db,
            &cache,
            &password_hash_service,
            &dummy_password_hash,
            &jwt_token_service,
            &refresh_token_service,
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
            file_asset,
            file_asset_service,
            db,
            cache,
            http_server,
            password_hash_service,
            dummy_password_hash,
            jwt_token_service,
            refresh_token_service,
            google_oidc_service,
        })
    }
}

#[async_trait::async_trait]
pub trait DatabaseExt {
    async fn acquire_conn(&self, at: &'static str) -> crate::Result<sqlxdb::Conn<sqlx::Postgres>>;
    async fn begin_tx(&self, at: &'static str) -> crate::Result<sqlxdb::Tx<sqlx::Postgres>>;
}

#[async_trait::async_trait]
impl DatabaseExt for db::Database {
    async fn acquire_conn(&self, at: &'static str) -> crate::Result<sqlxdb::Conn<sqlx::Postgres>> {
        self.conn()
            .await
            .map_err_internal("Failed to get db connection", at)
    }

    async fn begin_tx(&self, at: &'static str) -> crate::Result<sqlxdb::Tx<sqlx::Postgres>> {
        self.tx()
            .await
            .map_err_internal("Failed to begin db transaction", at)
    }
}
