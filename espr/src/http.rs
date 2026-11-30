use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context;
use axum_server::tls_rustls::RustlsConfig;
use opentelemetry::trace::TraceContextExt as _;
use serde::Deserialize;
use tracing_opentelemetry::OpenTelemetrySpanExt as _;

use crate::tls;
use crate::validate::Validate;

pub fn make_request_span<B>(request: &axum::http::Request<B>) -> tracing::Span {
    let parent = crate::tracing::extract_trace_context(request.headers());
    let span = tracing::info_span!(parent: None, "http.request"
        , method = %request.method()
        , uri = %request.uri()
        , otel.kind = "server"
        , trace_id = tracing::field::Empty
        , span_id = tracing::field::Empty);
    if let Err(error) = span.set_parent(parent) {
        tracing::warn!(%error, "failed to set request span parent");
    }
    let context = span.context();
    let otel_span = context.span();
    let span_context = otel_span.span_context();
    if span_context.is_valid() {
        span.record("trace_id", tracing::field::display(span_context.trace_id()));
        span.record("span_id", tracing::field::display(span_context.span_id()));
    }
    span
}

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    pub bind_addr: SocketAddr,
    pub static_files: Option<StaticFiles>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct StaticFiles {
    pub url_prefix: String,
    pub directory: PathBuf,
}

impl StaticFiles {
    pub fn as_router<S>(&self) -> axum::Router<S>
    where
        S: Clone + Send + Sync + 'static,
    {
        axum::Router::new().nest_service(
            &self.url_prefix,
            tower_http::services::ServeDir::new(&self.directory),
        )
    }
}

impl Validate for StaticFiles {
    type Error = crate::Error;

    fn validate(&self) -> crate::Result<()> {
        if !self.url_prefix.starts_with('/') {
            return Err(crate::Error::Validation(
                "static files URL prefix must start with '/'".into(),
            ));
        }

        if self.url_prefix.contains(['?', '#']) {
            return Err(crate::Error::Validation(
                "static files URL prefix must not contain a query or fragment".into(),
            ));
        }

        if self.directory.as_os_str().is_empty() {
            return Err(crate::Error::Validation(
                "static files directory must not be empty".into(),
            ));
        }

        Ok(())
    }
}

pub struct Server {
    config: Config,
    tls_config: Option<RustlsConfig>,
    cert_resolver: Option<Arc<CertResolver>>,
}

#[derive(Debug)]
struct CertResolver(arc_swap::ArcSwap<rustls::sign::CertifiedKey>);

impl rustls::server::ResolvesServerCert for CertResolver {
    fn resolve(
        &self,
        _: rustls::server::ClientHello<'_>,
    ) -> Option<Arc<rustls::sign::CertifiedKey>> {
        Some(self.0.load_full())
    }
}

impl CertResolver {
    fn new(config: &tls::Config) -> crate::Result<Self> {
        Ok(Self(arc_swap::ArcSwap::from_pointee(Self::certified_key(
            config,
        )?)))
    }

    fn reload(&self, config: &tls::Config) -> crate::Result<()> {
        self.0.store(Arc::new(Self::certified_key(config)?));
        Ok(())
    }

    fn certified_key(config: &tls::Config) -> crate::Result<rustls::sign::CertifiedKey> {
        use rustls::pki_types::pem::PemObject;
        use rustls::pki_types::{CertificateDer, PrivateKeyDer};

        let certs = CertificateDer::pem_slice_iter(&config.cert_chain)
            .collect::<Result<Vec<_>, _>>()
            .context("failed to parse TLS certificates")?;
        let key = PrivateKeyDer::from_pem_slice(&config.private_key)
            .context("failed to parse TLS private key")?;
        rustls::sign::CertifiedKey::from_der(certs, key, &rustls::crypto::ring::default_provider())
            .context("invalid TLS certificate or private key")
            .map_err(Into::into)
    }
}

impl Server {
    pub async fn new(config: &Config, tls: Option<tls::Config>) -> crate::Result<Self> {
        let (tls_config, cert_resolver) = match tls {
            Some(tls) => {
                let resolver = Arc::new(CertResolver::new(&tls)?);
                let mut server_config = rustls::ServerConfig::builder_with_provider(Arc::new(
                    rustls::crypto::ring::default_provider(),
                ))
                .with_safe_default_protocol_versions()
                .context("failed to configure TLS protocol versions")?
                .with_no_client_auth()
                .with_cert_resolver(resolver.clone());
                server_config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
                (
                    Some(RustlsConfig::from_config(Arc::new(server_config))),
                    Some(resolver),
                )
            }
            None => (None, None),
        };

        Ok(Self {
            config: config.clone(),
            tls_config,
            cert_resolver,
        })
    }

    pub async fn run(&self, app: axum::Router) -> crate::Result<()> {
        let listener = tokio::net::TcpListener::bind(&self.config.bind_addr)
            .await
            .with_context(|| format!("failed to bind listener to {}", self.config.bind_addr))?;
        let address = listener
            .local_addr()
            .context("failed to read bound listener address")?;
        let listener = listener.into_std().context("failed to convert listener")?;
        let handle = axum_server::Handle::new();
        let mut server: std::pin::Pin<
            Box<dyn std::future::Future<Output = std::io::Result<()>> + Send>,
        > = match &self.tls_config {
            Some(tls_config) => Box::pin(
                axum_server::from_tcp_rustls(listener, tls_config.clone())
                    .context("failed to configure server")?
                    .handle(handle.clone())
                    .serve(app.into_make_service()),
            ),
            None => Box::pin(
                axum_server::from_tcp(listener)
                    .context("failed to configure server")?
                    .handle(handle.clone())
                    .serve(app.into_make_service()),
            ),
        };

        tracing::info!(%address, "server listening");
        tokio::select! {
            result = &mut server => {
                result.context("server terminated unexpectedly")?;
            }
            () = shutdown_signal(address) => {
                handle.graceful_shutdown(Some(Duration::from_secs(30)));
                server.await.context("server shutdown failed")?;
            }
        }
        tracing::info!(%address,"server stopped");
        Ok(())
    }

    pub async fn reload_tls(&self, config: tls::Config) -> crate::Result<()> {
        let Some(resolver) = &self.cert_resolver else {
            return Err(crate::Error::InvalidState("TLS is not enabled".into()));
        };

        resolver.reload(&config)?;

        tracing::info!("TLS certificate and key reloaded");
        Ok(())
    }
}

async fn shutdown_signal(address: SocketAddr) {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::warn!(%error, "failed to listen for Ctrl-C");
        }
    };
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let terminate = async {
            match signal(SignalKind::terminate()) {
                Ok(mut stream) => {
                    stream.recv().await;
                }
                Err(error) => tracing::warn!(%error, "failed to listen for SIGTERM"),
            }
        };

        tokio::select! {
            () = ctrl_c => {},
            () = terminate => {},
        }
    }

    #[cfg(not(unix))]
    ctrl_c.await;

    tracing::info!(%address, "shutdown requested; graceful shutdown started");
}

#[cfg(test)]
mod tests {
    mod contract {
        use std::sync::{Arc, Mutex};

        use axum::Router;
        use axum::body::{Body, to_bytes};
        use axum::http::Request;
        use axum::routing::get;
        use opentelemetry::trace::TracerProvider as _;
        use opentelemetry_sdk::trace::SdkTracerProvider;
        use tower::ServiceExt as _;
        use tower_http::trace::TraceLayer;
        use tracing_subscriber::layer::SubscriberExt as _;

        use super::super::make_request_span;

        fn handshake(
            server: &super::super::Server,
            certificate: rustls::pki_types::CertificateDer<'static>,
        ) {
            let mut roots = rustls::RootCertStore::empty();
            roots.add(certificate.clone()).unwrap();
            let mut client_config = rustls::ClientConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
            client_config.alpn_protocols = vec![b"h2".to_vec()];
            let mut client = rustls::ClientConnection::new(
                Arc::new(client_config),
                "localhost".try_into().unwrap(),
            )
            .unwrap();
            let mut peer =
                rustls::ServerConnection::new(server.tls_config.as_ref().unwrap().get_inner())
                    .unwrap();
            while client.is_handshaking() || peer.is_handshaking() {
                let mut wire = Vec::new();
                client.write_tls(&mut wire).unwrap();
                peer.read_tls(&mut wire.as_slice()).unwrap();
                peer.process_new_packets().unwrap();
                wire.clear();
                peer.write_tls(&mut wire).unwrap();
                client.read_tls(&mut wire.as_slice()).unwrap();
                client.process_new_packets().unwrap();
            }
            assert_eq!(client.peer_certificates().unwrap()[0], certificate);
            assert_eq!(client.alpn_protocol(), Some(&b"h2"[..]));
        }

        #[tokio::test]
        async fn tls_reload_replaces_certificate_and_preserves_it_on_error() {
            let config = super::super::Config {
                bind_addr: "127.0.0.1:0".parse().unwrap(),
                static_files: None,
            };
            let initial = crate::tls::Config::generate_self_signed(&["localhost"]).unwrap();
            let replacement = crate::tls::Config::generate_self_signed(&["localhost"]).unwrap();
            let mismatched = crate::tls::Config::new(
                initial.cert_chain.clone(),
                replacement.private_key.to_vec(),
            );
            assert!(
                super::super::Server::new(&config, Some(mismatched.clone()))
                    .await
                    .is_err()
            );
            let server = super::super::Server::new(&config, Some(initial))
                .await
                .unwrap();
            let resolver = server.cert_resolver.as_ref().unwrap();
            let original_cert = resolver.0.load().cert[0].clone();
            handshake(&server, original_cert.clone());

            server.reload_tls(replacement).await.unwrap();
            // A valid reload replaces the certificate used for new connections.
            let new_cert = resolver.0.load().cert[0].clone();
            assert_ne!(new_cert, original_cert);
            handshake(&server, new_cert.clone());
            assert!(server.reload_tls(mismatched).await.is_err());
            // A rejected reload leaves the previous certificate active.
            assert_eq!(resolver.0.load().cert[0], new_cert);
            handshake(&server, new_cert);
        }

        #[tokio::test]
        async fn reload_without_tls_returns_invalid_state() {
            let config = super::super::Config {
                bind_addr: "127.0.0.1:0".parse().unwrap(),
                static_files: None,
            };
            let server = super::super::Server::new(&config, None).await.unwrap();
            let tls = crate::tls::Config::generate_self_signed(&["localhost"]).unwrap();
            // Reload does not enable TLS on a plain HTTP server.
            assert!(matches!(
                server.reload_tls(tls).await,
                Err(crate::Error::InvalidState(_))
            ));
        }

        #[test]
        fn request_span_records_trace_and_span_ids() {
            struct Capture(Arc<Mutex<Vec<(String, String)>>>);
            impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Capture {
                fn on_record(
                    &self,
                    _id: &tracing::span::Id,
                    values: &tracing::span::Record<'_>,
                    _ctx: tracing_subscriber::layer::Context<'_, S>,
                ) {
                    struct Visitor<'a>(&'a Mutex<Vec<(String, String)>>);
                    impl tracing::field::Visit for Visitor<'_> {
                        fn record_debug(
                            &mut self,
                            field: &tracing::field::Field,
                            value: &dyn std::fmt::Debug,
                        ) {
                            self.0
                                .lock()
                                .unwrap()
                                .push((field.name().to_owned(), format!("{value:?}")));
                        }
                    }
                    values.record(&mut Visitor(&self.0));
                }
            }
            let captured = Arc::new(Mutex::new(Vec::new()));
            let provider = SdkTracerProvider::builder().build();
            let subscriber = tracing_subscriber::registry()
                .with(Capture(captured.clone()))
                .with(tracing_opentelemetry::layer().with_tracer(provider.tracer("test")));
            tracing::subscriber::with_default(subscriber, || {
                let request = Request::builder()
                    .header(
                        "traceparent",
                        "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
                    )
                    .body(Body::empty())
                    .unwrap();
                let span = make_request_span(&request);
                let _guard = span.enter();
                let ids = crate::tracing::current_trace_ids().unwrap();
                // The span records both the upstream trace ID and its own span
                // ID.
                assert_eq!(ids.trace_id, "4bf92f3577b34da6a3ce929d0e0e4736");
                assert_eq!(
                    *captured.lock().unwrap(),
                    [
                        ("trace_id".into(), ids.trace_id),
                        ("span_id".into(), ids.span_id)
                    ]
                );
            });
        }

        async fn trace_id(router: Router, request: Request<Body>) -> String {
            let response = router.oneshot(request).await.unwrap();
            // The route responds successfully with a trace ID.
            assert_eq!(response.status(), axum::http::StatusCode::OK);
            let body = to_bytes(response.into_body(), 1024).await.unwrap();
            String::from_utf8(body.to_vec()).unwrap()
        }

        #[tokio::test]
        async fn request_trace_id_is_propagated_or_generated() {
            let provider = SdkTracerProvider::builder().build();
            let subscriber = tracing_subscriber::registry()
                .with(tracing_opentelemetry::layer().with_tracer(provider.tracer("test")));
            let _subscriber = tracing::subscriber::set_default(subscriber);

            let router = Router::new()
                .route(
                    "/",
                    get(|| async { crate::tracing::current_trace_ids().unwrap().trace_id }),
                )
                .layer(TraceLayer::new_for_http().make_span_with(make_request_span));

            let request = Request::builder()
                .uri("/")
                .header(
                    "traceparent",
                    "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
                )
                .body(Body::empty())
                .unwrap();
            // The HTTP request inherits the incoming trace ID.
            assert_eq!(
                trace_id(router.clone(), request).await,
                "4bf92f3577b34da6a3ce929d0e0e4736"
            );

            let request = Request::builder().uri("/").body(Body::empty()).unwrap();
            let generated = trace_id(router, request).await;
            // A request without a parent receives a valid, distinct trace ID.
            assert_eq!(generated.len(), 32);
            assert!(generated.bytes().all(|byte| byte.is_ascii_hexdigit()));
            assert_ne!(generated, "00000000000000000000000000000000");
            assert_ne!(generated, "4bf92f3577b34da6a3ce929d0e0e4736");
        }
    }
}
