use std::path::PathBuf;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(mut_arg("config", |arg| arg.default_value("config-cli.toml")))]
pub(crate) struct CliOptions {
    #[command(flatten)]
    pub common: conbira::option::Options,

    #[command(subcommand)]
    pub command: Option<Command>,

    /// Generate a self-signed certificate for the given DNS names or IP
    /// addresses. Prints Base64 certificate and private key environment
    /// variables.
    #[arg(long, num_args = 1.., conflicts_with = "generate_ed25519")]
    pub generate_tls: Option<Vec<String>>,

    /// Generate an Ed25519 key pair as Base64 environment variables.
    #[arg(long)]
    pub generate_ed25519: bool,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Manage stored data-encryption keys.
    Dek {
        #[command(subcommand)]
        command: DekCommand,
    },
    /// Manage component TOML configuration.
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Generate or add a key-encryption key.
    Kek {
        #[command(subcommand)]
        command: KekCommand,
    },
    /// Run SQL and registered code migrations.
    Migration {
        /// Directories containing SQL migrations.
        #[arg(required = true, num_args = 1..)]
        directories: Vec<PathBuf>,
    },
    /// Create a local user.
    UserCreateLocal {
        #[arg(long)]
        nickname: String,
        #[arg(long)]
        email: String,
        #[arg(long)]
        password: String,
        /// Assign existing roles by comma-separated codes (defaults to user).
        #[arg(long, value_delimiter = ',', default_value = "user")]
        role: Vec<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum KekCommand {
    /// Generate an initial keyring.
    Generate {
        #[arg(long)]
        id: String,
    },
    /// Add a key to the configured keyring without changing its primary.
    Add {
        #[arg(long)]
        id: String,
    },
}

#[derive(Subcommand)]
pub(crate) enum DekCommand {
    /// Generate and persist a DEK.
    Generate {
        #[arg(long)]
        id: String,
        #[arg(long)]
        description: Option<String>,
    },
}

#[derive(Subcommand)]
pub(crate) enum ConfigCommand {
    /// Apply selected components from the configured TOML and environment.
    Apply {
        #[arg(
            long,
            required_unless_present = "all",
            conflicts_with = "all",
            value_delimiter = ','
        )]
        key: Vec<String>,
        /// Apply all required components and TLS when configured.
        #[arg(long)]
        all: bool,
        #[arg(long)]
        dek_id: Option<String>,
    },
    /// Print a stored component TOML document.
    Show {
        #[arg(long)]
        key: String,
        /// Permit displaying a protected component.
        #[arg(long)]
        show_secret: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    mod contract {
        use super::*;

        #[test]
        fn cli_uses_its_own_configuration_by_default() {
            let options = CliOptions::try_parse_from(["conbira-cli"]).unwrap();
            assert_eq!(options.common.config, PathBuf::from("config-cli.toml"));
            let options =
                CliOptions::try_parse_from(["conbira-cli", "--config", "custom.toml"]).unwrap();
            assert_eq!(options.common.config, PathBuf::from("custom.toml"));
        }

        const LOCAL_USER_ARGS_WITHOUT_PASSWORD: [&str; 6] = [
            "conbira-cli",
            "user-create-local",
            "--nickname",
            "name",
            "--email",
            "user@example.com",
        ];

        #[test]
        fn local_user_command_rejects_a_missing_password() {
            let result = CliOptions::try_parse_from(LOCAL_USER_ARGS_WITHOUT_PASSWORD);
            // 비밀번호가 빠진 명령은 파싱 단계에서 거부한다.
            assert!(result.is_err());
        }

        #[test]
        fn local_user_command_preserves_inputs_and_defaults_to_user_role() {
            let options = CliOptions::try_parse_from(
                LOCAL_USER_ARGS_WITHOUT_PASSWORD
                    .into_iter()
                    .chain(["--password", "secret"]),
            )
            .unwrap();
            // 사용자 입력은 유지되고 역할을 생략하면 user를 사용한다.
            assert!(
                matches!(options.command, Some(Command::UserCreateLocal { nickname, email, password, role }) if nickname == "name" && email == "user@example.com" && password == "secret" && role == ["user"])
            );
        }

        #[test]
        fn local_user_command_accepts_comma_separated_roles() {
            let options =
                CliOptions::try_parse_from(LOCAL_USER_ARGS_WITHOUT_PASSWORD.into_iter().chain([
                    "--password",
                    "secret",
                    "--role",
                    "user,admin",
                ]))
                .unwrap();
            // 쉼표로 구분한 두 역할을 순서대로 읽는다.
            assert!(
                matches!(options.command, Some(Command::UserCreateLocal { role, .. }) if role == ["user", "admin"])
            );
        }
    }
}
