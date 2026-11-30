use std::process::Command;

use base64::Engine as _;
use sqlx::Connection as _;

#[tokio::test]
async fn applies_selected_configuration_and_loads_database_overrides() -> anyhow::Result<()> {
    let base = std::env::var("CAFFE_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@192.168.1.20:5432/conbira_test".into());
    let schema = format!("test_{}", uuid::Uuid::new_v4().simple());
    let mut admin = sqlx::PgConnection::connect(&base).await?;
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
        .execute(&mut admin)
        .await?;
    let result: anyhow::Result<()> = async {
        let mut url = url::Url::parse(&base)?;
        url.query_pairs_mut().append_pair("options", &format!("-csearch_path={schema}"));
        let url = url.to_string();
        let mut db = sqlx::PgConnection::connect(&url).await?;
        sqlx::raw_sql(include_str!("../migrations/0022_dek.sql")).execute(&mut db).await?;
        sqlx::raw_sql(include_str!("../migrations/0023_app_configs.sql")).execute(&mut db).await?;
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("config.toml");
        let keys = format!("test-kek:{}", base64::engine::general_purpose::STANDARD.encode([1; 32]));
        let source_text = include_str!("fixtures/config.toml")
            .replacen("url = \"\"", &format!("url = {:?}", url), 1);
        std::fs::write(&source, format!("{source_text}\n[kms]\nkeys = {:?}\nprimary_kek_id = 'test-kek'\n", keys))?;
        let env = dir.path().join("settings.env");
        std::fs::write(&env, "CONBIRA_HTTP__BIND_ADDR=127.0.0.1:19090\nCONBIRA_ED25519__PRIVATE_KEY=cHJpdmF0ZQ==\nCONBIRA_ED25519__PUBLIC_KEY=cHVibGlj\n")?;
        let run = |args: &[&str]| -> anyhow::Result<std::process::Output> {
            Ok(Command::new(env!("CARGO_BIN_EXE_conbira-cli")).arg("--config").arg(&source)
                .arg("--env-file").arg(&env).args(args).output()?)
        };
        let created = run(&["dek", "generate", "--id", "test-dek"])?;
        assert!(created.status.success(), "{}", String::from_utf8_lossy(&created.stderr));
        let missing_dek = run(&["config", "apply", "--key", "http", "--key", "ed25519"])?;
        assert!(!missing_dek.status.success());
        let count: (i64,) = sqlx::query_as("SELECT count(*) FROM conbira_app_configs").fetch_one(&mut db).await?;
        assert_eq!(count.0, 0);
        let applied = run(&["config", "apply", "--key", "http", "--key", "ed25519", "--dek-id", "test-dek"])?;
        assert!(applied.status.success(), "{}", String::from_utf8_lossy(&applied.stderr));
        let (http, plain_dek): (String, Option<String>) = sqlx::query_as("SELECT value, dek_id FROM conbira_app_configs WHERE key = 'http'").fetch_one(&mut db).await?;
        assert!(http.contains("19090"));
        assert!(plain_dek.is_none());
        let (stored, dek): (String, String) = sqlx::query_as("SELECT value, dek_id FROM conbira_app_configs WHERE key = 'ed25519'").fetch_one(&mut db).await?;
        assert!(!stored.contains("cHJpdmF0ZQ=="));
        assert_eq!(dek, "test-dek");
        assert!(!run(&["config", "show", "--key", "ed25519"])?.status.success());
        let shown = run(&["config", "show", "--key", "ed25519", "--show-secret"])?;
        assert!(shown.status.success());
        assert!(String::from_utf8(shown.stdout)?.contains("cHJpdmF0ZQ=="));
        // The database overrides the local HTTP component; absent JWT uses the file.
        let local_only = dir.path().join("local.toml");
        std::fs::write(&local_only, format!("{source_text}\n[kms]\nkeys = {:?}\nprimary_kek_id = 'test-kek'\n", keys))?;
        sqlx::query("INSERT INTO conbira_app_configs (key, value) VALUES ('trace', '[console]\nfilter = \"error\"')").execute(&mut db).await?;
        let config = conbira::config::Config::load(&local_only, Some(&dir.path().join("absent.env")))?.load_database().await?;
        assert_eq!(config.http.bind_addr.to_string(), "127.0.0.1:19090");
        assert_eq!(config.jwt.issuer, "conbira");
        assert_eq!(config.trace.console.as_ref().unwrap().filter.as_deref(), Some("trace"));
        assert!(!run(&["config", "apply", "--key", "trace"])?.status.success());
        Ok(())
    }.await;
    let cleanup = sqlx::query(sqlx::AssertSqlSafe(format!("DROP SCHEMA {schema} CASCADE")))
        .execute(&mut admin)
        .await;
    result?;
    cleanup?;
    Ok(())
}
