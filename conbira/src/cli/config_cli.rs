use conbira::app::db::TxExt as _;
use conbira::app_config::{ConfigService, Protection};
use conbira::config::component::Component;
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
    kms: conbira::key_management::Config,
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
    let deks = bootstrap.kms.create_service()?;
    let db = Database::new(&bootstrap.database)
        .await
        .map_err_internal("Failed to initialize database", conbira::here!())?;
    Ok((db, deks))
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
        ConfigCommand::Apply { key, all, dek_id } => {
            let settings = config::Config::builder()
                .add_source(config::File::from(options.config.as_path()).required(true))
                .add_source(
                    config::Environment::with_prefix("CONBIRA")
                        .prefix_separator("_")
                        .separator("__"),
                )
                .build()
                .map_err_code(
                    Code::InvalidRequest,
                    "Failed to load configuration",
                    conbira::here!(),
                )?;
            let selected = if *all {
                Component::ALL.to_vec()
            } else {
                key.iter()
                    .map(|key| key.parse())
                    .collect::<Result<Vec<Component>>>()?
            };
            let mut values = Vec::new();
            for component in selected {
                let name = component.as_str();
                let value: toml::Value = match settings.get(name) {
                    Err(config::ConfigError::NotFound(_)) if *all && !component.is_required() => {
                        continue;
                    }
                    result => result.map_err_code(
                        Code::InvalidRequest,
                        format!("Missing or invalid component configuration: {name}"),
                        conbira::here!(),
                    )?,
                };
                let encrypted = component.requires_encryption();
                if encrypted && dek_id.is_none() {
                    return Err(Error::new(
                        Code::InvalidRequest,
                        format!("Configuration {name} requires --dek-id"),
                    )
                    .at(conbira::here!()));
                }
                let value = Zeroizing::new(toml::to_string(&value).map_err_internal(
                    "Failed to serialize component configuration",
                    conbira::here!(),
                )?);
                component.validate(&value)?;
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
            tx.commit_here(conbira::here!()).await?;
            for (name, _, _) in values {
                println!("Applied configuration: {name}");
            }
        }
        ConfigCommand::Show { key, show_secret } => {
            let may_contain_secret = key
                .parse::<Component>()
                .map(|component| component.requires_encryption())
                .unwrap_or(true);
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
