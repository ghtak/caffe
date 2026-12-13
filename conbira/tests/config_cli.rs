use std::process::{Command, Output};

use base64::Engine as _;
use sqlx::Connection as _;

// Run each scenario in a process without the caller's CONBIRA_* settings.
fn isolated(test: &str) -> anyhow::Result<bool> {
    if std::env::var_os("CONBIRA_CLI_TEST_CHILD").is_some() {
        return Ok(true);
    }
    let mut command = Command::new(std::env::current_exe()?);
    for (key, _) in std::env::vars_os() {
        if key.to_string_lossy().starts_with("CONBIRA_") {
            command.env_remove(key);
        }
    }
    let output = command
        .args(["--exact", test, "--nocapture"])
        .env("CONBIRA_CLI_TEST_CHILD", "1")
        .output()?;
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(false)
}

struct Fixture {
    db: sqlx::PgConnection,
    dir: tempfile::TempDir,
    source: std::path::PathBuf,
    env: std::path::PathBuf,
    url: String,
    keys: String,
}

impl Fixture {
    async fn new(base: &str, schema: &str) -> anyhow::Result<Self> {
        let mut url = url::Url::parse(base)?;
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
        let source = dir.path().join("config.toml");
        let keys = format!(
            "test-kek:{}",
            base64::engine::general_purpose::STANDARD.encode([1; 32])
        );
        let source_text = include_str!("fixtures/config.toml").replacen(
            "url = \"\"",
            &format!("url = {:?}", url),
            1,
        );
        std::fs::write(
            &source,
            format!(
                "{source_text}\n[kms]\nprovider = 'local'\nkeys = {:?}\nprimary_kek_id = 'test-kek'\n",
                keys
            ),
        )?;
        let env = dir.path().join("settings.env");
        std::fs::write(
            &env,
            "CONBIRA_HTTP__BIND_ADDR=127.0.0.1:19090\nCONBIRA_AUTH__JWT__ED25519__PRIVATE_KEY=cHJpdmF0ZQ==\nCONBIRA_AUTH__JWT__ED25519__PUBLIC_KEY=cHVibGlj\n",
        )?;
        Ok(Self {
            db,
            dir,
            source,
            env,
            url,
            keys,
        })
    }

    fn run(&self, args: &[&str]) -> anyhow::Result<Output> {
        Ok(Command::new(env!("CARGO_BIN_EXE_conbira-cli"))
            .arg("--config")
            .arg(&self.source)
            .arg("--env-file")
            .arg(&self.env)
            .args(args)
            .output()?)
    }

    fn success(&self, args: &[&str]) -> anyhow::Result<Output> {
        let output = self.run(args)?;
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        Ok(output)
    }
}

async fn with_fixture<F, Fut>(test: F) -> anyhow::Result<()>
where
    F: FnOnce(Fixture) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = anyhow::Result<()>> + Send + 'static,
{
    let base = std::env::var("CAFFE_DATABASE_URL")
        .unwrap_or_else(|_| "postgres://postgres:postgres@192.168.1.20:5432/conbira_test".into());
    let schema = format!("test_{}", uuid::Uuid::new_v4().simple());
    let mut admin = sqlx::PgConnection::connect(&base).await?;
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA {schema}")))
        .execute(&mut admin)
        .await?;
    let cleanup_schema = schema.clone();
    let result = tokio::spawn(async move { test(Fixture::new(&base, &schema).await?).await }).await;
    let cleanup = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DROP SCHEMA {cleanup_schema} CASCADE"
    )))
    .execute(&mut admin)
    .await;
    match result {
        Err(error) if error.is_panic() => {
            if let Err(error) = cleanup {
                eprintln!("failed to drop test schema: {error}");
            }
            std::panic::resume_unwind(error.into_panic());
        }
        result => {
            result??;
            cleanup?;
        }
    }
    Ok(())
}

#[tokio::test]
async fn applies_selected_configuration_and_shows_secrets_only_when_requested() -> anyhow::Result<()>
{
    if !isolated("applies_selected_configuration_and_shows_secrets_only_when_requested")? {
        return Ok(());
    }
    with_fixture(|mut fixture| async move {
        fixture.success(&["dek", "generate", "--id", "test-dek"])?;
        let missing = fixture.run(&["config", "apply", "--key", "http", "--key", "auth"])?;
        assert!(!missing.status.success());
        assert!(String::from_utf8_lossy(&missing.stderr).contains("requires --dek-id"));
        let count: (i64,) = sqlx::query_as("SELECT count(*) FROM conbira_app_configs")
            .fetch_one(&mut fixture.db)
            .await?;
        assert_eq!(count.0, 0);
        fixture.success(&[
            "config", "apply", "--key", "http", "--key", "auth", "--dek-id", "test-dek",
        ])?;
        let (http, plain_dek): (String, Option<String>) =
            sqlx::query_as("SELECT value, dek_id FROM conbira_app_configs WHERE key = 'http'")
                .fetch_one(&mut fixture.db)
                .await?;
        assert!(http.contains("19090"));
        assert!(plain_dek.is_none());
        let (stored, dek): (String, String) =
            sqlx::query_as("SELECT value, dek_id FROM conbira_app_configs WHERE key = 'auth'")
                .fetch_one(&mut fixture.db)
                .await?;
        assert!(!stored.contains("cHJpdmF0ZQ=="));
        assert_eq!(dek, "test-dek");
        let hidden = fixture.run(&["config", "show", "--key", "auth"])?;
        assert!(!hidden.status.success());
        assert!(String::from_utf8_lossy(&hidden.stderr).contains("Use --show-secret"));
        let shown = fixture.success(&["config", "show", "--key", "auth", "--show-secret"])?;
        assert!(String::from_utf8(shown.stdout)?.contains("cHJpdmF0ZQ=="));
        let mut source = std::fs::read_to_string(&fixture.source)?;
        source.push_str("\n[tls]\ncert_chain = 'Y2VydA=='\nprivate_key = 'a2V5'\n");
        std::fs::write(&fixture.source, source)?;
        fixture.success(&["config", "apply", "--all", "--dek-id", "test-dek"])?;
        let tls_dek: String =
            sqlx::query_scalar("SELECT dek_id FROM conbira_app_configs WHERE key = 'tls'")
                .fetch_one(&mut fixture.db)
                .await?;
        assert_eq!(tls_dek, "test-dek");
        Ok(())
    })
    .await
}

#[tokio::test]
async fn loads_required_settings_from_database_and_trace_from_bootstrap() -> anyhow::Result<()> {
    if !isolated("loads_required_settings_from_database_and_trace_from_bootstrap")? {
        return Ok(());
    }
    with_fixture(|mut fixture| async move {
        fixture.success(&["dek", "generate", "--id", "test-dek"])?;
        fixture.success(&["config", "apply", "--key", "http,auth", "--dek-id", "test-dek"])?;
        let local_only = fixture.dir.path().join("local.toml");
        std::fs::write(&local_only, format!("[trace.console]\nfilter = 'trace'\n[database]\nurl = {:?}\nmax_connections = 2\n[kms]\nprovider = 'local'\nkeys = {:?}\nprimary_kek_id = 'test-kek'\n", fixture.url, fixture.keys))?;
        let bootstrap = conbira::config::BootstrapConfig::load(&local_only, Some(&fixture.dir.path().join("absent.env")))?;
        let missing = bootstrap.clone().load_database().await.unwrap_err();
        assert!(format!("{missing:?}").contains("cache"));
        fixture.success(&["config", "apply", "--all", "--dek-id", "test-dek"])?;
        sqlx::query("INSERT INTO conbira_app_configs (key, value) VALUES ('trace', '[console]\nfilter = \"error\"')").execute(&mut fixture.db).await?;
        let config = bootstrap.load_database().await?;
        assert_eq!(config.http.bind_addr.to_string(), "127.0.0.1:19090");
        let jwt = config.auth.jwt.unwrap();
        assert_eq!(jwt.access_token.issuer, "conbira");
        assert_eq!(jwt.refresh_token.ttl_seconds, 604800);
        assert_eq!(&*jwt.ed25519.load()?.private_key, b"private");
        assert!(config.auth.session.is_none());
        let keys: Vec<String> = sqlx::query_scalar(
            "SELECT key FROM conbira_app_configs ORDER BY key"
        ).fetch_all(&mut fixture.db).await?;
        assert_eq!(keys, ["auth", "cache", "file_asset", "http", "trace"]);
        assert!(config.tls.is_none());
        assert_eq!(config.trace.console.as_ref().unwrap().filter.as_deref(), Some("trace"));
        let trace = fixture.run(&["config", "apply", "--key", "trace"])?;
        assert!(!trace.status.success());
        assert!(String::from_utf8_lossy(&trace.stderr).contains("Unknown or external configuration key"));
        Ok(())
    }).await
}

#[tokio::test]
async fn applies_and_loads_session_only_settings_without_jwt_keys() -> anyhow::Result<()> {
    if !isolated("applies_and_loads_session_only_settings_without_jwt_keys")? {
        return Ok(());
    }
    with_fixture(|fixture| async move {
        let mut settings: toml::Table = std::fs::read_to_string(&fixture.source)?.parse()?;
        let auth = settings["auth"].as_table_mut().unwrap();
        auth.remove("jwt");
        auth.insert(
            "session".into(),
            toml::Value::Table(toml::Table::from_iter([("ttl_seconds".into(), 60.into())])),
        );
        std::fs::write(&fixture.source, toml::to_string(&settings)?)?;
        std::fs::write(&fixture.env, "")?;
        fixture.success(&["dek", "generate", "--id", "test-dek"])?;
        fixture.success(&["config", "apply", "--all", "--dek-id", "test-dek"])?;
        let config = conbira::config::BootstrapConfig::load(&fixture.source, Some(&fixture.env))?
            .load_database()
            .await?;
        // 세션 전용 구성은 JWT 구성 요소 없이 DB에 저장하고 다시 읽을 수 있다.
        assert!(config.auth.jwt.is_none());
        assert_eq!(config.auth.session.unwrap().ttl_seconds, 60);
        Ok(())
    })
    .await
}
