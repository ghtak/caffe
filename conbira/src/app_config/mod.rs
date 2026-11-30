mod repository;
mod service;

pub use service::{ConfigService, Protection};

/// Configuration components that may contain credentials or private keys.
pub fn requires_encryption(key: &str) -> bool {
    matches!(key, "cache" | "tls" | "ed25519" | "auth" | "file_asset")
}
