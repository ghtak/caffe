use std::sync::Arc;

use conbira::app::auth::user_create_local as create_local;
use conbira::app::db::Database;
use conbira::config::Config;
use conbira::error::ResultExt as _;
use conbira::{Error, Result};
use espr::validate::Validate as _;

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
    let request = create_local::Input {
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
    let mut command: create_local::usecase::Command = request.into();
    command.role_codes = role.to_vec();
    command.status = conbira::app::auth::entity::UserStatus::Active;
    let user = create_local::usecase::execute(&db, &password_service, command).await?;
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
