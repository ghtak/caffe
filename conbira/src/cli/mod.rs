use std::sync::Arc;

use base64::Engine as _;
use conbira::app::auth::user_create_local as create_local;
use conbira::app::db::Database;
use conbira::config::Config;
use conbira::error::ResultExt as _;
use conbira::{Error, Result};
use espr::validate::Validate as _;
use rand_core::RngCore as _;
use zeroize::Zeroizing;

use crate::{migration, option};

pub(crate) async fn run(options: option::CliOptions) -> Result<()> {
    let option::CliOptions {
        common,
        command,
        generate_tls: tls_names,
        generate_ed25519: ed25519_requested,
    } = options;
    if command.is_some() && (tls_names.is_some() || ed25519_requested) {
        return Err(Error::new(
            conbira::Code::InvalidConfiguration,
            "Commands cannot be combined with key generation",
        )
        .at(conbira::here!()));
    }
    if let Some(option::Command::Dek { command }) = &command {
        return crate::config_cli::dek(&common, command).await;
    }
    if let Some(option::Command::Config { command }) = &command {
        return crate::config_cli::config(&common, command).await;
    }
    if let Some(option::Command::Kek { command }) = &command {
        return kek(command, common.env_file.as_deref());
    }
    if let Some(option::Command::UserCreateLocal {
        nickname,
        email,
        password,
        role,
    }) = &command
    {
        let config = Config::load(&common.config, common.env_file.as_deref())?;
        return user_create_local(&config, nickname, email, password, role).await;
    }
    if let Some(option::Command::Migration { directories }) = command {
        let config = Config::load(&common.config, common.env_file.as_deref())?;
        return migration::run(&config, &directories, code_migrations()).await;
    }
    match (tls_names, ed25519_requested) {
        (Some(names), _) => generate_tls(&names),
        (None, true) => generate_ed25519(),
        (None, false) => {
            for example in [
                "Examples:",
                "  conbira-cli migration dir01 dir02     Run migrations",
                "  conbira-cli user-create-local --nickname NAME --email EMAIL --password PASSWORD [--role user,admin]",
                "  conbira-cli --generate-tls localhost  Generate a TLS certificate and private key",
                "  conbira-cli --generate-ed25519        Generate an Ed25519 key pair for JWT signing",
            ] {
                println!("{example}");
            }
            Ok(())
        }
    }
}

async fn user_create_local(
    config: &Config,
    nickname: &str,
    email: &str,
    password: &str,
    role: &[String],
) -> Result<()> {
    let request = create_local::endpoint::RequestBody {
        nickname: nickname.to_owned(),
        email: email.to_owned(),
        password: password.to_owned(),
    };
    request.validate()?;
    let db = Database::new(&config.database)
        .await
        .map_err_internal("Failed to initialize database", conbira::here!())?;
    let password_hasher = Arc::new(
        espr::hash::argon2::Hasher::new(&config.argon2)
            .map_err_internal("Failed to initialize password hasher", conbira::here!())?,
    );
    let password_service = conbira::app::auth::service::password_hash::PasswordHashService::new(
        password_hasher,
        &config.auth.password_hash,
    )?;
    let mut command: create_local::Command = request.into();
    command.role_codes = role.to_vec();
    command.status = conbira::app::auth::entity::UserStatus::Active;
    let user = create_local::UseCase::new(Arc::new(db), Arc::new(password_service))
        .execute(command)
        .await?;
    let output = serde_json::to_string(&user)
        .map_err_internal("Failed to serialize created user", conbira::here!())?;
    println!("{output}");
    Ok(())
}

/// Register code migration implementations here; their `order()` determines
/// execution order.
fn code_migrations() -> Vec<Box<dyn migration::Migration>> {
    vec![Box::new(migration::sample_0002::InsertSamples)]
}

fn generate_tls(names: &[String]) -> Result<()> {
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let generated = espr::tls::Config::generate_self_signed(&names)
        .map_err_internal("Failed to generate TLS certificate", conbira::here!())?;
    let tls = espr::tls::Base64Config::from_config(&generated);
    println!("CONBIRA_TLS__CERT_CHAIN={}", tls.cert_chain);
    println!("CONBIRA_TLS__PRIVATE_KEY={}", *tls.private_key);
    Ok(())
}

fn generate_ed25519() -> Result<()> {
    let keys = espr::jwt::ed25519::Config::generate()
        .map_err_internal("Failed to generate Ed25519 keys", conbira::here!())?;
    let encoded = espr::jwt::ed25519::Base64Config::from_config(&keys);
    println!("CONBIRA_ED25519__PRIVATE_KEY={}", *encoded.private_key);
    println!("CONBIRA_ED25519__PUBLIC_KEY={}", encoded.public_key);
    Ok(())
}

fn kek(command: &option::KekCommand, env_file: Option<&std::path::Path>) -> Result<()> {
    let (id, add) = match command {
        option::KekCommand::Generate { id } => (id, false),
        option::KekCommand::Add { id } => (id, true),
    };
    if id.is_empty()
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        return Err(
            Error::new(conbira::Code::InvalidConfiguration, "Invalid KEK id").at(conbira::here!()),
        );
    }
    let (existing, primary) = if add {
        let path = env_file.unwrap_or_else(|| std::path::Path::new(".env"));
        match dotenvy::from_path(path) {
            Ok(_) => (),
            Err(dotenvy::Error::Io(e))
                if e.kind() == std::io::ErrorKind::NotFound && env_file.is_none() => {}
            Err(e) => {
                return Err(Error::internal("Failed to load environment file")
                    .at(conbira::here!())
                    .cause(e));
            }
        }
        let keys = std::env::var("CONBIRA_KMS__KEYS")
            .map_err_internal("Missing KEK keyring", conbira::here!())?;
        let primary = std::env::var("CONBIRA_KMS__PRIMARY_KEK_ID")
            .map_err_internal("Missing primary KEK id", conbira::here!())?;
        let keyring = espr::kms::Keyring::new(&keys, &primary)
            .map_err_internal("Invalid KEK keyring", conbira::here!())?;
        if keyring.get(id).is_ok() {
            return Err(
                Error::new(conbira::Code::InvalidConfiguration, "KEK id already exists")
                    .at(conbira::here!()),
            );
        }
        (Zeroizing::new(keys), primary)
    } else {
        (Zeroizing::new(String::new()), id.clone())
    };
    let mut key = Zeroizing::new([0u8; 32]);
    rand_core::OsRng
        .try_fill_bytes(&mut *key)
        .map_err_internal("Failed to generate KEK", conbira::here!())?;
    let encoded = Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(key.as_slice()));
    let separator = if existing.is_empty() { "" } else { "," };
    println!(
        "CONBIRA_KMS__KEYS={}{separator}{id}:{}",
        *existing, *encoded
    );
    println!("CONBIRA_KMS__PRIMARY_KEK_ID={primary}");
    Ok(())
}
