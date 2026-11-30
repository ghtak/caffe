use conbira::app_config::{ConfigService, Protection};
use conbira::error::ResultExt as _;
use conbira::key_management::DekService;
use conbira::{Code, Error, Result};
use espr::sqlxdb::Database;
use sqlx::Postgres;
use zeroize::Zeroizing;

use crate::option::{ConfigCommand, DekCommand};

#[derive(serde::Deserialize)]
struct Bootstrap {
    database: espr::sqlxdb::Config,
    kms: espr::kms::Config,
}

async fn connect(options: &conbira::option::Options) -> Result<(Database<Postgres>, DekService)> {
    let path = options
        .env_file
        .as_deref()
        .unwrap_or_else(|| std::path::Path::new(".env"));
    match dotenvy::from_path(path) {
        Ok(_) => (),
        Err(dotenvy::Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(e) => {
            return Err(Error::internal("Failed to load environment file")
                .at(conbira::here!())
                .cause(e));
        }
    }
    let bootstrap: Bootstrap = espr::config::load(&options.config, Some("CONBIRA"))
        .map_err_internal(
            "Failed to load database and KMS configuration",
            conbira::here!(),
        )?;
    let kms = espr::kms::KeyManagementService::new(&bootstrap.kms)
        .map_err_internal("Failed to initialize KMS", conbira::here!())?;
    let db = Database::new(&bootstrap.database)
        .await
        .map_err_internal("Failed to initialize database", conbira::here!())?;
    Ok((db, DekService::new(kms)))
}

pub async fn dek(options: &conbira::option::Options, command: &DekCommand) -> Result<()> {
    let (db, deks) = connect(options).await?;
    let mut conn = db
        .conn()
        .await
        .map_err_internal("Failed to get database connection", conbira::here!())?;
    match command {
        DekCommand::Generate { id, description } => {
            deks.create(&mut conn.handle(), id, description.as_deref())
                .await?;
            println!("Created DEK: {id}");
        }
    }
    Ok(())
}

pub async fn config(options: &conbira::option::Options, command: &ConfigCommand) -> Result<()> {
    if let ConfigCommand::Get {
        encrypted: true,
        show_secret: false,
        ..
    } = command
    {
        return Err(Error::new(
            Code::InvalidRequest,
            "Use --show-secret to output encrypted configuration",
        )
        .at(conbira::here!()));
    }
    let (db, deks) = connect(options).await?;
    let service = ConfigService::new(&deks);
    let mut conn = db
        .conn()
        .await
        .map_err_internal("Failed to get database connection", conbira::here!())?;
    let mut handle = conn.handle();
    match command {
        ConfigCommand::Set { key, file, dek_id } => {
            let value = Zeroizing::new(
                std::fs::read_to_string(file)
                    .map_err_internal("Failed to read TOML file", conbira::here!())?,
            );
            validate(key, &value, dek_id.is_some())?;
            let protection = match dek_id.as_deref() {
                Some(id) => Protection::Encrypted(id),
                None => Protection::Plain,
            };
            service.save(&mut handle, key, &value, protection).await?;
            println!("Saved configuration: {key}");
        }
        ConfigCommand::Get { key, encrypted, .. } => {
            let value = service
                .get(&mut handle, key, *encrypted)
                .await?
                .ok_or_else(|| {
                    Error::new(Code::NotFound, "Configuration not found").at(conbira::here!())
                })?;
            print!("{}", *value);
        }
    }
    Ok(())
}

fn validate(key: &str, value: &str, encrypted: bool) -> Result<()> {
    if matches!(key, "tls" | "ed25519") && !encrypted {
        return Err(Error::new(
            Code::InvalidRequest,
            "This configuration requires encrypted storage",
        )
        .at(conbira::here!()));
    }
    fn parse<T: serde::de::DeserializeOwned>(value: &str) -> Result<()> {
        espr::config::load_str::<T>(value, config::FileFormat::Toml, None)
            .map(|_| ())
            .map_err_invalid_request("Invalid component TOML configuration", conbira::here!())
    }
    match key {
        "http" => parse::<espr::http::Config>(value),
        "tls" => parse::<espr::tls::Base64Config>(value),
        "jwt" => parse::<espr::jwt::Config>(value),
        "ed25519" => parse::<espr::jwt::ed25519::Base64Config>(value),
        "cache" => parse::<espr::cache::Config>(value),
        "trace" => parse::<espr::tracing::Config>(value),
        "argon2" => parse::<espr::hash::argon2::Config>(value),
        "auth" => parse::<conbira::app::auth::Config>(value),
        "file_asset" => parse::<conbira::app::file_asset::config::Config>(value),
        _ => config::Config::builder()
            .add_source(config::File::from_str(value, config::FileFormat::Toml))
            .build()
            .map(|_| ())
            .map_err_invalid_request("Invalid TOML configuration", conbira::here!()),
    }
}

#[cfg(test)]
mod tests {
    use super::validate;
    #[test]
    fn validates_known_component_and_secret_policy() {
        assert!(validate("http", "bind_addr = '127.0.0.1:8080'", false).is_ok());
        assert!(validate("http", "unknown = 1", false).is_err());
        assert!(validate("tls", "cert_chain = 'YQ=='\nprivate_key = 'Yg=='", false).is_err());
        assert!(validate("tls", "cert_chain = 'YQ=='\nprivate_key = 'Yg=='", true).is_ok());
    }
}
