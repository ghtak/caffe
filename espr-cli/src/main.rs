mod option;

use std::path::Path;

use clap::Parser;
use espr::validate::Validate;
use tower_http::trace::TraceLayer;

#[derive(serde::Deserialize, Debug)]
struct Config {
    trace: espr::tracing::Config,
    http: espr::http::Config,
    https: espr::http::Config,
    tls: Option<espr::tls::FileConfig>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = option::Options::parse();
    load_dotenv(options.env_file.unwrap_or_else(|| ".env".into()))?;

    let config: Config = espr::config::load(&options.config, None)?;

    if let Some(names) = &options.generate_tls {
        let tls = config.tls.as_ref().ok_or_else(|| {
            espr::Error::InvalidParameter("HTTPS TLS configuration is required".into())
        })?;
        generate_tls(tls, names)?;
        return Ok(());
    }

    let guard = espr::tracing::initialize(&config.trace)?;

    let result = async {
        let tls = config
            .tls
            .as_ref()
            .ok_or_else(|| {
                espr::Error::InvalidParameter("HTTPS TLS configuration is required".into())
            })?
            .load()?;

        let router =
            axum::Router::new().route("/", axum::routing::get(|| async { "Hello, World!" }));
        let ((http, http_router), (https, https_router)) = tokio::try_join!(
            prepare_server(config.http, None, router.clone()),
            prepare_server(config.https, Some(tls), router),
        )?;
        tokio::try_join!(http.run(http_router), https.run(https_router))?;
        Ok::<(), espr::Error>(())
    }
    .await;
    result.and(guard.shutdown().await)?;

    Ok(())
}

async fn prepare_server(
    config: espr::http::Config,
    tls: Option<espr::tls::Config>,
    router: axum::Router,
) -> espr::Result<(espr::http::Server, axum::Router)> {
    let router = match &config.static_files {
        Some(static_files) => {
            static_files.validate()?;
            router.merge(static_files.as_router())
        }
        None => router,
    };
    let router =
        router.layer(TraceLayer::new_for_http().make_span_with(espr::http::make_request_span));
    Ok((espr::http::Server::new(&config, tls).await?, router))
}

fn load_dotenv<P: AsRef<Path>>(path: P) -> espr::Result<()> {
    match dotenvy::from_path(path) {
        Ok(_) => Ok(()),
        Err(dotenvy::Error::Io(error)) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(espr::Error::Internal(error.into())),
    }
}

fn generate_tls(config: &espr::tls::FileConfig, names: &[String]) -> espr::Result<()> {
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let tls = espr::tls::Config::generate_self_signed(&names)?;
    config.save(&tls)
}

#[cfg(test)]
mod tests {
    #[test]
    fn config_loads_tls_paths() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("config.toml");
        let config: super::Config = espr::config::load(path, None).unwrap();
        // TLS paths are available independently of HTTP listener settings.
        let tls = config.tls.unwrap();
        assert_eq!(tls.cert_path, std::path::Path::new("var/cert/cert.pem"));
        assert_eq!(tls.key_path, std::path::Path::new("var/cert/key.pem"));
    }
}
