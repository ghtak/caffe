use std::path::PathBuf;

use anyhow::Context;
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use opentelemetry::propagation::{Extractor, Injector, TextMapPropagator as _};
use opentelemetry::trace::{TraceContextExt as _, TracerProvider as _};
use opentelemetry_sdk::propagation::TraceContextPropagator;
use opentelemetry_sdk::trace::SdkTracerProvider;
use serde::Deserialize;
use tracing_appender::non_blocking::{NonBlockingBuilder, WorkerGuard};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_opentelemetry::OpenTelemetrySpanExt as _;
use tracing_subscriber::layer::SubscriberExt as _;
use tracing_subscriber::util::SubscriberInitExt as _;
use tracing_subscriber::{EnvFilter, Layer as _, Registry, fmt, reload};

pub mod exporter;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceIds {
    pub trace_id: String,
    pub span_id: String,
}

pub fn current_trace_ids() -> Option<TraceIds> {
    let context = tracing::Span::current().context();
    let span = context.span();
    let span_context = span.span_context();
    span_context.is_valid().then(|| TraceIds {
        trace_id: span_context.trace_id().to_string(),
        span_id: span_context.span_id().to_string(),
    })
}

pub fn inject_trace_context(headers: &mut HeaderMap) {
    headers.remove("traceparent");
    headers.remove("tracestate");
    let context = tracing::Span::current().context();
    TraceContextPropagator::new().inject_context(&context, &mut HeaderInjector(headers));
}

pub(crate) fn extract_trace_context(headers: &HeaderMap) -> opentelemetry::Context {
    TraceContextPropagator::new()
        .extract_with_context(&opentelemetry::Context::new(), &HeaderExtractor(headers))
}

struct HeaderExtractor<'a>(&'a HeaderMap);

impl Extractor for HeaderExtractor<'_> {
    fn get(&self, key: &str) -> Option<&str> { self.0.get(key)?.to_str().ok() }

    fn keys(&self) -> Vec<&str> { self.0.keys().map(HeaderName::as_str).collect() }
}

struct HeaderInjector<'a>(&'a mut HeaderMap);

impl Injector for HeaderInjector<'_> {
    fn set(&mut self, key: &str, value: String) {
        if key == "tracestate" && value.is_empty() {
            return;
        }
        if let (Ok(name), Ok(value)) = (HeaderName::try_from(key), HeaderValue::try_from(value)) {
            self.0.insert(name, value);
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Config {
    pub console: Option<Console>,
    pub file: Option<File>,
    pub exporter: Option<exporter::Config>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Console {
    pub filter: Option<String>,
    #[serde(default = "default_buffered_lines_limit")]
    pub buffered_lines_limit: usize,
    #[serde(default = "default_lossy")]
    pub lossy: bool,
    #[serde(default)]
    pub ansi: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct File {
    pub filter: Option<String>,
    pub directory: PathBuf,
    pub filename_prefix: String,
    #[serde(default = "default_buffered_lines_limit")]
    pub buffered_lines_limit: usize,
    #[serde(default = "default_lossy")]
    pub lossy: bool,
}

fn default_buffered_lines_limit() -> usize {
    tracing_appender::non_blocking::DEFAULT_BUFFERED_LINES_LIMIT
}

fn default_lossy() -> bool { true }

type ReloadHandle = reload::Handle<EnvFilter, Registry>;

/// Changes log filters without changing the OpenTelemetry layer.
#[derive(Clone)]
pub struct FilterHandle {
    console: Option<ReloadHandle>,
    file: Option<ReloadHandle>,
}

impl FilterHandle {
    /// Returns a handle that is connected to no log layer.
    ///
    /// Filter changes always fail with [`crate::Error::InvalidState`].
    pub fn disabled() -> Self {
        Self {
            console: None,
            file: None,
        }
    }

    /// Replaces the console filter, overriding the initial RUST_LOG setting.
    pub fn set_console(&self, filter: &str) -> crate::Result<()> {
        let handle = self
            .console
            .as_ref()
            .ok_or_else(|| crate::Error::InvalidState("console logging is disabled".into()))?;
        Self::replace(handle, filter)
    }

    /// Replaces the file filter, overriding the initial RUST_LOG setting.
    pub fn set_file(&self, filter: &str) -> crate::Result<()> {
        let handle = self
            .file
            .as_ref()
            .ok_or_else(|| crate::Error::InvalidState("file logging is disabled".into()))?;
        Self::replace(handle, filter)
    }

    fn replace(handle: &ReloadHandle, filter: &str) -> crate::Result<()> {
        let filter = EnvFilter::try_new(filter)
            .map_err(|error| crate::Error::InvalidParameter(error.to_string().into()))?;
        handle
            .reload(filter)
            .context("failed to reload log filter")?;
        Ok(())
    }
}

#[must_use = "keep this guard alive until application shutdown"]
pub struct TracingGuard {
    filters: FilterHandle,
    _workers: Vec<WorkerGuard>,
    provider: Option<SdkTracerProvider>,
}

impl Drop for TracingGuard {
    fn drop(&mut self) {
        if let Some(provider) = self.provider.take() {
            let _ = provider.shutdown();
        }
    }
}

impl TracingGuard {
    pub fn filters(&self) -> FilterHandle { self.filters.clone() }

    /// Flushes pending spans without blocking the async runtime thread.
    pub async fn shutdown(mut self) -> crate::Result<()> {
        let provider = self
            .provider
            .take()
            .expect("provider is present until shutdown");
        tokio::task::spawn_blocking(move || provider.shutdown())
            .await
            .map_err(|error| anyhow::anyhow!(error).context("trace shutdown task failed"))?
            .map_err(|error| anyhow::anyhow!(error).context("trace provider shutdown failed"))?;
        Ok(())
    }
}

pub fn initialize(config: &Config) -> crate::Result<TracingGuard> {
    let mut guards = Vec::new();
    let mut filters = FilterHandle {
        console: None,
        file: None,
    };
    let mut builder = SdkTracerProvider::builder();
    if let Some(exporter) = &config.exporter {
        builder = exporter::configure(builder, exporter)?;
    }
    let provider = builder.build();
    let tracer = provider.tracer("espr");

    let console = config.console.as_ref().map(|v| {
        let (filter, handle) = reload::Layer::new(resolve_filter(v.filter.as_deref()));
        filters.console = Some(handle);
        let (writer, guard) = NonBlockingBuilder::default()
            .buffered_lines_limit(v.buffered_lines_limit)
            .lossy(v.lossy)
            .finish(std::io::stderr());
        guards.push(guard);

        fmt::layer()
            .with_writer(writer)
            .compact()
            .with_ansi(v.ansi)
            .with_filter(filter)
    });

    let file = config
        .file
        .as_ref()
        .map(|v| -> anyhow::Result<_> {
            let (filter, handle) = reload::Layer::new(resolve_filter(v.filter.as_deref()));
            filters.file = Some(handle);

            let appender = RollingFileAppender::builder()
                .rotation(Rotation::DAILY)
                .filename_prefix(&v.filename_prefix)
                .filename_suffix("log") // 💡 추천: 날짜 뒤에 .log 확장자 붙이기
                .build(&v.directory)
                .with_context(|| {
                    format!(
                        "failed to initialize log file `{}` in `{}`",
                        v.filename_prefix,
                        v.directory.display()
                    )
                })?;

            let (writer, guard) = NonBlockingBuilder::default()
                .buffered_lines_limit(v.buffered_lines_limit)
                .lossy(v.lossy)
                .finish(appender);
            guards.push(guard);

            Ok(fmt::layer()
                .with_writer(writer)
                .with_ansi(false)
                .with_filter(filter))
        })
        .transpose()?;

    Registry::default()
        .with(tracing_subscriber::Layer::and_then(console, file))
        .with(tracing_opentelemetry::layer().with_tracer(tracer))
        .try_init()
        .context("failed to install the global tracing subscriber")?;

    Ok(TracingGuard {
        filters,
        _workers: guards,
        provider: Some(provider),
    })
}

fn resolve_filter(filter: Option<&str>) -> EnvFilter {
    EnvFilter::try_from_default_env()
        .ok()
        .or_else(|| filter.and_then(|d| EnvFilter::try_new(d).ok()))
        .unwrap_or_else(|| EnvFilter::new("info"))
}

#[cfg(test)]
mod tests {
    mod contract {
        use super::super::*;

        #[test]
        fn initialize_rejects_exporter_without_tokio_runtime() {
            let config = Config {
                exporter: Some(exporter::Config {
                    endpoint: "http://localhost:4317".into(),
                }),
                ..Config::default()
            };
            let result = initialize(&config);

            // Initialization reports that the exporter requires a Tokio
            // runtime.
            let error = match result {
                Ok(_) => panic!("exporter must require a runtime"),
                Err(error) => error,
            };
            assert!(error.to_string().contains("requires a Tokio runtime"));
        }

        #[test]
        fn request_span_propagates_trace_id_and_tracestate_with_a_new_span_id() {
            let provider = SdkTracerProvider::builder().build();
            let subscriber = Registry::default()
                .with(tracing_opentelemetry::layer().with_tracer(provider.tracer("test")));
            tracing::subscriber::with_default(subscriber, || {
                // Before entering a request span, there are no current trace
                // IDs.
                assert_eq!(current_trace_ids(), None);
                let request = axum::http::Request::builder()
                    .header(
                        "traceparent",
                        "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
                    )
                    .header("tracestate", "vendor=value")
                    .body(())
                    .unwrap();
                let span = crate::http::make_request_span(&request);
                let _entered = span.enter();
                let ids = current_trace_ids().unwrap();
                let mut headers = HeaderMap::new();
                inject_trace_context(&mut headers);

                // Outgoing headers carry the original trace and the child span
                // ID.
                assert_eq!(ids.trace_id, "4bf92f3577b34da6a3ce929d0e0e4736");
                assert_ne!(ids.span_id, "00f067aa0ba902b7");
                assert_eq!(
                    headers["traceparent"],
                    format!("00-{}-{}-01", ids.trace_id, ids.span_id)
                );
                assert_eq!(headers["tracestate"], "vendor=value");
            });
        }

        #[test]
        fn runtime_filters_change_independently_and_reject_invalid_updates() {
            const LOG_DIR: &str = "ESPR_RELOAD_TEST_DIR";
            if let Some(directory) = std::env::var_os(LOG_DIR) {
                let guard = initialize(&Config {
                    console: Some(Console {
                        filter: None,
                        buffered_lines_limit: default_buffered_lines_limit(),
                        lossy: false,
                        ansi: false,
                    }),
                    file: Some(File {
                        filter: None,
                        directory: directory.into(),
                        filename_prefix: "reload".into(),
                        buffered_lines_limit: default_buffered_lines_limit(),
                        lossy: false,
                    }),
                    exporter: None,
                })
                .unwrap();
                let filters = guard.filters();
                let emit = |message: &str| tracing::debug!(target: "probe", "{message}");
                emit("initially hidden");
                filters.set_console("info,probe=debug").unwrap();
                emit("console only");
                filters.set_file("debug").unwrap();
                filters.set_console("off").unwrap();

                // An invalid replacement leaves the file filter at debug.
                assert!(matches!(
                    filters.set_file("probe=invalid"),
                    Err(crate::Error::InvalidParameter(_))
                ));
                emit("file only");
                assert!(
                    tracing::info_span!("request")
                        .context()
                        .span()
                        .span_context()
                        .is_valid()
                );
                return;
            }

            let directory = crate::test_support::TestDir::new("reload").unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "tracing::tests::contract::runtime_filters_change_independently_and_reject_invalid_updates"])
                .env(LOG_DIR, directory.path())
                .env("RUST_LOG", "warn")
                .output().unwrap();
            let console = String::from_utf8_lossy(&output.stderr);
            assert!(
                output.status.success(),
                "{}\n{console}",
                String::from_utf8_lossy(&output.stdout)
            );
            let file = std::fs::read_dir(directory.path())
                .unwrap()
                .next()
                .unwrap()
                .unwrap();
            let contents = std::fs::read_to_string(file.path()).unwrap();

            // Each output includes only the event enabled by its runtime
            // filter.
            assert!(!console.contains("initially hidden"));
            assert!(console.contains("console only"));
            assert!(!console.contains("file only"));
            assert!(!contents.contains("initially hidden"));
            assert!(!contents.contains("console only"));
            assert!(contents.contains("file only"));
        }

        #[test]
        fn file_logging_uses_rust_log_filter_over_configured_filter() {
            const LOG_DIR: &str = "ESPR_TRACING_TEST_DIR";

            if let Some(directory) = std::env::var_os(LOG_DIR) {
                let config = Config {
                    console: None,
                    exporter: None,
                    file: Some(File {
                        filter: Some("error".into()),
                        directory: directory.into(),
                        filename_prefix: "test".into(),
                        buffered_lines_limit: default_buffered_lines_limit(),
                        lossy: false,
                    }),
                };
                let guard = initialize(&config).unwrap();
                // A runtime filter cannot enable an unconfigured output.
                assert!(matches!(
                    guard.filters().set_console("debug"),
                    Err(crate::Error::InvalidState(_))
                ));
                let span = tracing::info_span!("request");

                // Initialization installs tracing with a valid span context.
                assert!(span.context().span().span_context().is_valid());
                tracing::debug!("visible debug event");
                tracing::trace!("hidden trace event");
                let second_initialization = initialize(&config);

                // A second initialization returns an error.
                assert!(second_initialization.is_err());
                drop(guard);
                return;
            }

            let directory = crate::test_support::TestDir::new("tracing").unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                    "tracing::tests::contract::file_logging_uses_rust_log_filter_over_configured_filter",
            ])
            .env(LOG_DIR, directory.path())
            .env("RUST_LOG", "debug")
            .output()
            .unwrap();

            // Initialization and logging succeed in the isolated subprocess.
            assert!(
                output.status.success(),
                "stdout: {}\nstderr: {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );

            let log_files: Vec<_> = std::fs::read_dir(directory.path())
                .expect("read log directory")
                .map(|entry| entry.expect("read log directory entry").path())
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with("test.") && name.ends_with(".log"))
                })
                .collect();

            // The configured prefix produces one log file.
            assert_eq!(log_files.len(), 1, "expected one test log file");
            let contents = std::fs::read_to_string(&log_files[0]).expect("read test log file");

            // RUST_LOG=debug includes debug events and filters out trace
            // events.
            assert!(contents.contains("visible debug event"));
            assert!(!contents.contains("hidden trace event"));
        }
    }

    mod edge {
        use super::super::*;

        #[test]
        fn invalid_parent_starts_new_trace_without_incoming_tracestate() {
            let provider = SdkTracerProvider::builder().build();
            let subscriber = Registry::default()
                .with(tracing_opentelemetry::layer().with_tracer(provider.tracer("test")));
            tracing::subscriber::with_default(subscriber, || {
                let request = axum::http::Request::builder()
                    .header("traceparent", "invalid")
                    .header("tracestate", "vendor=value")
                    .body(())
                    .unwrap();
                let span = crate::http::make_request_span(&request);
                let _entered = span.enter();
                let mut headers = HeaderMap::new();
                inject_trace_context(&mut headers);

                // A fresh trace is propagated without the incoming tracestate.
                assert!(current_trace_ids().is_some());
                assert!(headers.contains_key("traceparent"));
                assert!(!headers.contains_key("tracestate"));
            });
        }
    }
}
