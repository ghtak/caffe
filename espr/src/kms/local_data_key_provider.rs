use ring::aead;
use ring::rand::{SecureRandom, SystemRandom};
use zeroize::Zeroizing;

use super::{Config, DataKeyProvider, EncryptedPayload, Keyring, LocalWrappedDek, PlainDek};

/// Generates and wraps data-encryption keys with AES-256-GCM.
pub struct LocalDataKeyProvider {
    keyring: Keyring,
}

impl LocalDataKeyProvider {
    pub fn new(config: &Config) -> crate::Result<Self> {
        let keyring = Keyring::new(&config.keys, &config.primary_kek_id)?;
        Ok(Self { keyring })
    }

    pub(super) fn generate(&self) -> crate::Result<(PlainDek, LocalWrappedDek)> {
        let mut dek = Zeroizing::new(vec![0; 32]);
        SystemRandom::new()
            .fill(&mut dek)
            .map_err(|_| crate::Error::Internal(anyhow::anyhow!("random generation failed")))?;
        let wrapped = self.wrap(&dek)?;
        Ok((PlainDek(dek), wrapped))
    }

    pub(super) fn decrypt_dek(&self, wrapped: &LocalWrappedDek) -> crate::Result<PlainDek> {
        let wrapped = wrapped.as_payload();
        let key = self.keyring.get(&wrapped.key_id)?;
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, key)
            .map_err(|_| crate::Error::InvalidParameter("invalid KEK".into()))?;
        let nonce: [u8; 12] = wrapped
            .nonce
            .as_slice()
            .try_into()
            .map_err(|_| crate::Error::InvalidParameter("invalid nonce length".into()))?;
        let mut plaintext = Zeroizing::new(wrapped.ciphertext.clone());
        let plaintext_len = aead::LessSafeKey::new(key)
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(wrapped.key_id.as_bytes()),
                &mut plaintext,
            )
            .map_err(|_| {
                crate::Error::InvalidParameter("wrapped DEK authentication failed".into())
            })?
            .len();
        plaintext.truncate(plaintext_len);
        if plaintext.len() != 32 {
            return Err(crate::Error::InvalidParameter(
                "DEK must be 32 bytes".into(),
            ));
        }
        Ok(PlainDek(plaintext))
    }

    pub(super) fn rewrap(&self, wrapped: &LocalWrappedDek) -> crate::Result<LocalWrappedDek> {
        let dek = self.decrypt_dek(wrapped)?;
        if wrapped.as_payload().key_id == self.keyring.primary()?.0 {
            return Ok(wrapped.clone());
        }
        self.wrap(dek.as_bytes())
    }

    fn wrap(&self, dek: &[u8]) -> crate::Result<LocalWrappedDek> {
        let (id, key) = self.keyring.primary()?;
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, key)
            .map_err(|_| crate::Error::InvalidParameter("invalid KEK".into()))?;
        let mut nonce = [0; 12];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| crate::Error::Internal(anyhow::anyhow!("random generation failed")))?;
        let mut ciphertext = Zeroizing::new(dek.to_vec());
        aead::LessSafeKey::new(key)
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(id.as_bytes()),
                &mut *ciphertext,
            )
            .map_err(|_| crate::Error::Internal(anyhow::anyhow!("DEK encryption failed")))?;
        EncryptedPayload::new(id, nonce.to_vec(), ciphertext.to_vec())?.try_into()
    }
}

#[async_trait::async_trait]
impl DataKeyProvider for LocalDataKeyProvider {
    async fn generate(&self) -> crate::Result<(PlainDek, String)> {
        let (plain, wrapped) = LocalDataKeyProvider::generate(self)?;
        Ok((plain, wrapped.to_string()))
    }

    async fn decrypt(&self, wrapped: &str) -> crate::Result<PlainDek> {
        let wrapped: LocalWrappedDek = wrapped.parse()?;
        self.decrypt_dek(&wrapped)
    }

    async fn rewrap(&self, wrapped: &str) -> crate::Result<String> {
        let wrapped: LocalWrappedDek = wrapped.parse()?;
        Ok(LocalDataKeyProvider::rewrap(self, &wrapped)?.to_string())
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use base64::Engine;
        use base64::engine::general_purpose::STANDARD;

        use super::super::super::{
            Config, EncryptedPayload, LocalDataKeyProvider, LocalWrappedDek,
        };

        #[test]
        fn constructs_service_from_deserialized_config() {
            let key = STANDARD.encode([1; 32]);
            let config: Config = serde_json::from_value(serde_json::json!({
                "keys": format!("test-kek-2026-01:{key}"),
                "primary_kek_id": "test-kek-2026-01"
            }))
            .unwrap();
            let service = LocalDataKeyProvider::new(&config).unwrap();

            // Configuration selects the KEK used to wrap a newly generated DEK.
            assert_eq!(
                service.generate().unwrap().1.as_payload().key_id,
                "test-kek-2026-01"
            );
        }

        #[test]
        fn rejects_config_with_unknown_primary_kek_id() {
            let key = STANDARD.encode([1; 32]);
            let config = Config::new(format!("test-kek-2026-01:{key}"), "test-kek-2026-02");

            // A missing primary key prevents service construction.
            assert!(LocalDataKeyProvider::new(&config).is_err());
        }

        #[test]
        fn generate_and_decrypt_round_trip_through_serialized_wrapped_dek() {
            let key = STANDARD.encode([1; 32]);
            let service = LocalDataKeyProvider::new(&Config::new(
                format!("test-kek-2026-01:{key}"),
                "test-kek-2026-01",
            ))
            .unwrap();
            let (dek, wrapped) = service.generate().unwrap();
            let parsed: LocalWrappedDek = wrapped.to_string().parse().unwrap();

            // A stored wrapped DEK recovers the generated key.
            assert_eq!(dek.as_bytes().len(), 32);
            assert_eq!(
                service.decrypt_dek(&parsed).unwrap().as_bytes(),
                dek.as_bytes()
            );
        }

        #[test]
        fn rewrap_uses_primary_key_without_changing_dek() {
            let old = STANDARD.encode([1; 32]);
            let new = STANDARD.encode([2; 32]);
            let original = LocalDataKeyProvider::new(&Config::new(
                format!("test-kek-2026-01:{old}"),
                "test-kek-2026-01",
            ))
            .unwrap();
            let (dek, wrapped) = original.generate().unwrap();
            let rotated = LocalDataKeyProvider::new(&Config::new(
                format!("test-kek-2026-01:{old},test-kek-2026-02:{new}"),
                "test-kek-2026-02",
            ))
            .unwrap();
            let rewrapped = rotated.rewrap(&wrapped).unwrap();

            // Rotation changes the wrapping id and preserves the DEK.
            assert_eq!(rewrapped.as_payload().key_id, "test-kek-2026-02");
            assert_eq!(
                rotated.decrypt_dek(&rewrapped).unwrap().as_bytes(),
                dek.as_bytes()
            );
        }

        #[test]
        fn decrypt_rejects_tampered_ciphertext() {
            let key = STANDARD.encode([1; 32]);
            let service = LocalDataKeyProvider::new(&Config::new(
                format!("test-kek-2026-01:{key}"),
                "test-kek-2026-01",
            ))
            .unwrap();
            let (_, wrapped) = service.generate().unwrap();
            let mut payload = wrapped.into_payload();
            payload.ciphertext[0] ^= 1;
            let wrapped = LocalWrappedDek::try_from(payload).unwrap();

            // Modified ciphertext cannot be authenticated.
            assert!(service.decrypt_dek(&wrapped).is_err());
            assert!(service.rewrap(&wrapped).is_err());
        }

        #[test]
        fn rewrap_preserves_authenticated_payload_already_using_primary() {
            let key = STANDARD.encode([1; 32]);
            let service = LocalDataKeyProvider::new(&Config::new(
                format!("test-kek-2026-01:{key}"),
                "test-kek-2026-01",
            ))
            .unwrap();
            let (_, wrapped) = service.generate().unwrap();
            let rewrapped = service.rewrap(&wrapped).unwrap();

            // Rewrapping keeps the existing serialized value when no rotation
            // is needed.
            assert_eq!(rewrapped.to_string(), wrapped.to_string());
        }

        #[test]
        fn decrypt_rejects_authenticated_dek_with_wrong_length() {
            let key = STANDARD.encode([1; 32]);
            let service = LocalDataKeyProvider::new(&Config::new(
                format!("test-kek-2026-01:{key}"),
                "test-kek-2026-01",
            ))
            .unwrap();
            let key = ring::aead::UnboundKey::new(&ring::aead::AES_256_GCM, &[1; 32]).unwrap();
            let mut ciphertext = vec![7; 16];
            ring::aead::LessSafeKey::new(key)
                .seal_in_place_append_tag(
                    ring::aead::Nonce::assume_unique_for_key([0; 12]),
                    ring::aead::Aad::from(b"test-kek-2026-01"),
                    &mut ciphertext,
                )
                .unwrap();
            let wrapped = LocalWrappedDek(
                EncryptedPayload::new("test-kek-2026-01", vec![0; 12], ciphertext).unwrap(),
            );

            // Authenticated plaintext must still have the required DEK length.
            assert!(matches!(
                service.decrypt_dek(&wrapped),
                Err(crate::Error::InvalidParameter(_))
            ));
        }
    }
}
