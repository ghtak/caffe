use std::process::Command;

use base64::Engine as _;
use sqlx::Connection as _;

#[tokio::test]
async fn creates_dek_and_round_trips_encrypted_component() -> anyhow::Result<()> {
    let base = std::env::var("CAFFE_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@192.168.1.20:5432/conbira_test".into());
    let schema = format!("test_{}", uuid::Uuid::new_v4().simple());
    let mut admin = sqlx::PgConnection::connect(&base).await?;
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
        .execute(&mut admin)
        .await?;
    let result: anyhow::Result<()> = async {
        let mut url = url::Url::parse(&base)?;
        url.query_pairs_mut()
            .append_pair("options", &format!("-csearch_path={schema}"));
        let url = url.to_string();
        let mut db = sqlx::PgConnection::connect(&url).await?;
        sqlx::raw_sql(include_str!("../migrations/0022_dek.sql"))
            .execute(&mut db)
            .await?;
        sqlx::raw_sql(include_str!("../migrations/0023_app_configs.sql"))
            .execute(&mut db)
            .await?;
        let dir = tempfile::tempdir()?;
        let bootstrap = dir.path().join("bootstrap.toml");
        let value = dir.path().join("tls.toml");
        std::fs::write(
            &bootstrap,
            "[database]\nurl = ''\nmax_connections = 2\n[kms]\nkeys = ''\nprimary_kek_id = ''\n",
        )?;
        let toml = "cert_chain = 'Y2VydA=='\nprivate_key = 'a2V5'\n";
        std::fs::write(&value, toml)?;
        let keys = format!(
            "test-kek:{}",
            base64::engine::general_purpose::STANDARD.encode([1; 32])
        );
        let run = |args: &[&str]| -> anyhow::Result<std::process::Output> {
            Ok(Command::new(env!("CARGO_BIN_EXE_conbira-cli"))
                .arg("--config")
                .arg(&bootstrap)
                .arg("--env-file")
                .arg(dir.path().join("missing.env"))
                .args(args)
                .env("CONBIRA_DATABASE__URL", &url)
                .env("CONBIRA_KMS__KEYS", &keys)
                .env("CONBIRA_KMS__PRIMARY_KEK_ID", "test-kek")
                .output()?)
        };
        let created = run(&["dek", "generate", "--id", "test-dek"])?;
        assert!(
            created.status.success(),
            "{}",
            String::from_utf8_lossy(&created.stderr)
        );
        let saved = run(&[
            "config",
            "set",
            "--key",
            "tls",
            "--file",
            value.to_str().unwrap(),
            "--dek-id",
            "test-dek",
        ])?;
        assert!(
            saved.status.success(),
            "{}",
            String::from_utf8_lossy(&saved.stderr)
        );
        let denied = run(&["config", "get", "--key", "tls", "--encrypted"])?;
        assert!(!denied.status.success());
        let loaded = run(&[
            "config",
            "get",
            "--key",
            "tls",
            "--encrypted",
            "--show-secret",
        ])?;
        assert!(
            loaded.status.success(),
            "{}",
            String::from_utf8_lossy(&loaded.stderr)
        );
        assert_eq!(loaded.stdout, toml.as_bytes());
        let (stored, dek): (String, String) =
            sqlx::query_as("SELECT value, dek_id FROM conbira_app_configs WHERE key = 'tls'")
                .fetch_one(&mut db)
                .await?;
        assert_ne!(stored, toml);
        assert_eq!(dek, "test-dek");
        Ok(())
    }
    .await;
    let cleanup = sqlx::query(sqlx::AssertSqlSafe(format!("DROP SCHEMA {schema} CASCADE")))
        .execute(&mut admin)
        .await;
    result?;
    cleanup?;
    Ok(())
}
