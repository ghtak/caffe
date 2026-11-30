use conbira::app_config::{ConfigService, Protection};
use conbira::error::ResultExt as _;
use conbira::key_management::DekService;
use conbira::{Code, Error, Result};
use espr::sqlxdb::Database;
use espr::validate::Validate as _;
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
    let (db, deks) = connect(options).await?;
    let service = ConfigService::new(&deks);
    match command {
        ConfigCommand::Apply { key, dek_id } => {
            let settings = config::Config::builder()
                .add_source(config::File::from(options.config.as_path()).required(true))
                .add_source(
                    config::Environment::with_prefix("CONBIRA")
                        .prefix_separator("_")
                        .separator("__"),
                )
                .build()
                .map_err_invalid_request("Failed to load configuration", conbira::here!())?;
            let mut values = Vec::new();
            for name in key {
                if !matches!(
                    name.as_str(),
                    "cache" | "http" | "tls" | "jwt" | "ed25519" | "argon2" | "auth" | "file_asset"
                ) {
                    return Err(Error::new(
                        Code::InvalidRequest,
                        format!("Unknown or external configuration key: {name}"),
                    )
                    .at(conbira::here!()));
                }
                let encrypted = conbira::app_config::requires_encryption(name);
                if encrypted && dek_id.is_none() {
                    return Err(Error::new(
                        Code::InvalidRequest,
                        format!("Configuration {name} requires --dek-id"),
                    )
                    .at(conbira::here!()));
                }
                let value: toml::Value = settings.get(name).map_err_invalid_request(
                    "Missing or invalid component configuration",
                    conbira::here!(),
                )?;
                let value = Zeroizing::new(toml::to_string(&value).map_err_internal(
                    "Failed to serialize component configuration",
                    conbira::here!(),
                )?);
                validate(name, &value)?;
                values.push((name, value, encrypted));
            }
            let mut tx = db
                .tx()
                .await
                .map_err_internal("Failed to begin transaction", conbira::here!())?;
            for (name, value, encrypted) in &values {
                let protection = if *encrypted {
                    Protection::Encrypted(dek_id.as_deref().expect("DEK checked"))
                } else {
                    Protection::Plain
                };
                service
                    .save(&mut tx.handle(), name, value, protection)
                    .await?;
            }
            tx.commit()
                .await
                .map_err_internal("Failed to commit configuration", conbira::here!())?;
            for (name, _, _) in values {
                println!("Applied configuration: {name}");
            }
        }
        ConfigCommand::Show { key, show_secret } => {
            let may_contain_secret = !matches!(key.as_str(), "http" | "jwt" | "argon2");
            if may_contain_secret && !show_secret {
                return Err(Error::new(
                    Code::InvalidRequest,
                    "Use --show-secret to output protected configuration",
                )
                .at(conbira::here!()));
            }
            let mut conn = db
                .conn()
                .await
                .map_err_internal("Failed to get database connection", conbira::here!())?;
            let value = service.get(&mut conn.handle(), key).await?.ok_or_else(|| {
                Error::new(Code::NotFound, "Configuration not found").at(conbira::here!())
            })?;
            print!("{}", *value);
        }
    }
    Ok(())
}

fn validate(key: &str, value: &str) -> Result<()> {
    fn parse<T: serde::de::DeserializeOwned>(value: &str) -> Result<T> {
        espr::config::load_str(value, config::FileFormat::Toml, None)
            .map_err_invalid_request("Invalid component TOML configuration", conbira::here!())
    }
    match key {
        "http" => {
            parse::<espr::http::Config>(value)?;
        }
        "tls" => {
            parse::<espr::tls::Base64Config>(value)?;
        }
        "jwt" => {
            parse::<espr::jwt::Config>(value)?;
        }
        "ed25519" => {
            parse::<espr::jwt::ed25519::Base64Config>(value)?;
        }
        "cache" => {
            parse::<espr::cache::Config>(value)?;
        }
        "argon2" => {
            parse::<espr::hash::argon2::Config>(value)?;
        }
        "auth" => {
            let config: conbira::app::auth::Config = parse(value)?;
            if let Some(oidc) = config.google_oidc {
                oidc.validate()?;
            }
        }
        "file_asset" => {
            parse::<conbira::app::file_asset::config::Config>(value)?;
        }
        _ => {
            return Err(
                Error::new(Code::InvalidRequest, "Unknown configuration key").at(conbira::here!()),
            );
        }
    }
    Ok(())
}
