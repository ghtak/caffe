use ring::aead;
use ring::rand::{SecureRandom, SystemRandom};
use zeroize::Zeroizing;

use super::{EncryptedPayload, PlainDek};

/// Encrypts data using a DEK and caller-provided authentication context.
pub struct DataCipher;

impl DataCipher {
    pub fn encrypt(
        dek: &PlainDek,
        dek_id: &str,
        plaintext: &[u8],
        aad: &[u8],
    ) -> crate::Result<EncryptedPayload> {
        if dek_id.is_empty() || dek_id.contains(':') {
            return Err(crate::Error::InvalidParameter("invalid key id".into()));
        }
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, dek.as_bytes())
            .map_err(|_| crate::Error::InvalidParameter("invalid DEK".into()))?;
        let mut nonce = [0; 12];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| crate::Error::Internal(anyhow::anyhow!("random generation failed")))?;
        let mut ciphertext = Zeroizing::new(plaintext.to_vec());
        let authenticated = Self::authenticated_context(dek_id, aad);
        aead::LessSafeKey::new(key)
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(&authenticated),
                &mut *ciphertext,
            )
            .map_err(|_| crate::Error::Internal(anyhow::anyhow!("data encryption failed")))?;
        EncryptedPayload::new(dek_id, nonce.to_vec(), ciphertext.to_vec())
    }

    pub fn decrypt(
        dek: &PlainDek,
        payload: &EncryptedPayload,
        aad: &[u8],
    ) -> crate::Result<Zeroizing<Vec<u8>>> {
        let key = aead::UnboundKey::new(&aead::AES_256_GCM, dek.as_bytes())
            .map_err(|_| crate::Error::InvalidParameter("invalid DEK".into()))?;
        let nonce: [u8; 12] = payload
            .nonce
            .as_slice()
            .try_into()
            .map_err(|_| crate::Error::InvalidParameter("invalid nonce length".into()))?;
        let mut plaintext = Zeroizing::new(payload.ciphertext.clone());
        let authenticated = Self::authenticated_context(&payload.key_id, aad);
        let len = aead::LessSafeKey::new(key)
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                aead::Aad::from(&authenticated),
                &mut plaintext,
            )
            .map_err(|_| crate::Error::InvalidParameter("data authentication failed".into()))?
            .len();
        plaintext.truncate(len);
        Ok(plaintext)
    }

    fn authenticated_context(id: &str, aad: &[u8]) -> Vec<u8> {
        let mut context = Vec::with_capacity(8 + id.len() + aad.len());
        context.extend_from_slice(&(id.len() as u64).to_be_bytes());
        context.extend_from_slice(id.as_bytes());
        context.extend_from_slice(aad);
        context
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use base64::Engine;
        use base64::engine::general_purpose::STANDARD;

        use super::super::super::{Config, DataCipher, KeyManagementService};

        #[test]
        fn data_cipher_rejects_wrong_context_id_and_modified_ciphertext() {
            let key = STANDARD.encode([1; 32]);
            let service = KeyManagementService::new(&Config::new(
                format!("test-kek-2026-01:{key}"),
                "test-kek-2026-01",
            ))
            .unwrap();
            let (dek, _) = service.generate().unwrap();
            let payload =
                DataCipher::encrypt(&dek, "test-dek-2026-01", b"data", b"user-1").unwrap();

            // A different context or modified authenticated fields cannot
            // decrypt.
            assert!(DataCipher::decrypt(&dek, &payload, b"user-2").is_err());
            let mut changed_id = payload.clone();
            changed_id.key_id = "test-dek-2026-02".into();
            assert!(DataCipher::decrypt(&dek, &changed_id, b"user-1").is_err());
            let mut changed_ciphertext = payload;
            changed_ciphertext.ciphertext[0] ^= 1;
            assert!(DataCipher::decrypt(&dek, &changed_ciphertext, b"user-1").is_err());
        }
    }
}
