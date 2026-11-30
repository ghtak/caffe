use std::fmt;
use std::str::FromStr;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

/// An encrypted payload with a key ID and nonce.
/// The ID identifies a DEK for encrypted data and a KEK for a wrapped DEK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncryptedPayload {
    pub key_id: String,
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
}

impl EncryptedPayload {
    pub fn new(
        key_id: impl Into<String>,
        nonce: Vec<u8>,
        ciphertext: Vec<u8>,
    ) -> crate::Result<Self> {
        let key_id = key_id.into();
        if key_id.is_empty() || key_id.contains(':') {
            return Err(crate::Error::InvalidParameter("invalid key id".into()));
        }
        if nonce.is_empty() || ciphertext.is_empty() {
            return Err(crate::Error::InvalidParameter(
                "nonce and ciphertext must not be empty".into(),
            ));
        }
        Ok(Self {
            key_id,
            nonce,
            ciphertext,
        })
    }
}

impl FromStr for EncryptedPayload {
    type Err = crate::Error;

    fn from_str(input: &str) -> crate::Result<Self> {
        let input = input.strip_prefix("enc:").ok_or_else(|| {
            crate::Error::InvalidParameter("invalid encrypted payload prefix".into())
        })?;
        let mut parts = input.split(':');
        let (Some(key_id), Some(nonce), Some(ciphertext), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(crate::Error::InvalidParameter(
                "invalid encrypted payload".into(),
            ));
        };
        let nonce = STANDARD
            .decode(nonce)
            .map_err(|_| crate::Error::InvalidParameter("invalid base64 nonce".into()))?;
        let ciphertext = STANDARD
            .decode(ciphertext)
            .map_err(|_| crate::Error::InvalidParameter("invalid base64 ciphertext".into()))?;
        Self::new(key_id, nonce, ciphertext)
    }
}

impl fmt::Display for EncryptedPayload {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "enc:{}:{}:{}",
            self.key_id,
            STANDARD.encode(&self.nonce),
            STANDARD.encode(&self.ciphertext)
        )
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use super::super::EncryptedPayload;

        #[test]
        fn constructed_payload_round_trips_through_string() {
            let payload = EncryptedPayload::new(
                "test-kek-2026-01",
                b"nonce".to_vec(),
                b"ciphertext".to_vec(),
            )
            .unwrap();
            let stored = payload.to_string();
            let restored: EncryptedPayload = stored.parse().unwrap();

            // The stored string preserves all payload fields.
            assert_eq!(stored, "enc:test-kek-2026-01:bm9uY2U=:Y2lwaGVydGV4dA==");
            assert_eq!(restored.key_id, payload.key_id);
            assert_eq!(restored.nonce, payload.nonce);
            assert_eq!(restored.ciphertext, payload.ciphertext);
        }

        #[test]
        fn payload_parses_id_nonce_and_ciphertext() {
            let wrapped: EncryptedPayload =
                "enc:2026-01:bm9uY2U=:Y2lwaGVydGV4dA==".parse().unwrap();

            // The id is preserved and both encoded values are decoded.
            assert_eq!(wrapped.key_id, "2026-01");
            assert_eq!(wrapped.nonce, b"nonce");
            assert_eq!(wrapped.ciphertext, b"ciphertext");
            assert_eq!(wrapped.to_string(), "enc:2026-01:bm9uY2U=:Y2lwaGVydGV4dA==");
        }
    }
    mod edge {
        use super::super::EncryptedPayload;

        #[test]
        fn payload_rejects_malformed_input() {
            for input in [
                "test-kek-2026-01:bm9uY2U=:YQ==",
                "ENC:test-kek-2026-01:bm9uY2U=:YQ==",
                "enc:test-kek-2026-01:bm9uY2U=",
                "enc:test-kek-2026-01:bm9uY2U=:YQ==:extra",
                "enc::bm9uY2U=:YQ==",
                "enc:test-kek-2026-01:!:YQ==",
                "enc:test-kek-2026-01:bm9uY2U=:!",
                "enc:test-kek-2026-01::YQ==",
            ] {
                // Malformed or empty fields cannot produce an encrypted
                // payload.
                assert!(
                    matches!(
                        input.parse::<EncryptedPayload>(),
                        Err(crate::Error::InvalidParameter(_))
                    ),
                    "{input}"
                );
            }
        }
    }
}
