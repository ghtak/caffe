mod config;
mod data_cipher;
mod data_key_provider;
mod dek;
mod keyring;
mod local_data_key_provider;
mod payload;

pub use config::Config;
pub use data_cipher::DataCipher;
pub use data_key_provider::DataKeyProvider;
use dek::LocalWrappedDek;
pub use dek::PlainDek;
pub use keyring::Keyring;
pub use local_data_key_provider::LocalDataKeyProvider;
pub use payload::EncryptedPayload;

#[cfg(test)]
mod tests {
    mod contract {
        use base64::Engine;
        use base64::engine::general_purpose::STANDARD;

        use super::super::{
            Config, DataCipher, EncryptedPayload, LocalDataKeyProvider, LocalWrappedDek,
        };

        #[test]
        fn decrypts_fixed_serialized_keys_and_data() {
            let kek = STANDARD.encode([1; 32]);
            let service = LocalDataKeyProvider::new(&Config::new(
                format!("test-kek-2026-01:{kek}"),
                "test-kek-2026-01",
            ))
            .unwrap();
            // Independently generated AES-256-GCM fixtures use the existing
            // payload and AAD formats.
            let wrapped: LocalWrappedDek = "enc:test-kek-2026-01:AAAAAAAAAAAAAAAA:vTea3nc5Ab2Re5BHcybDQ7fEnbKHnTb4ziYM1wzUbBn5ZxRzBauCfOUaPvlAMQC4".parse().unwrap();
            let payload: EncryptedPayload =
                "enc:test-dek-2026-01:AAAAAAAAAAAAAAAA:KRdUvYxYN9ZOssfCFKGoTeaYnQAOM7nL3j2aZNY8"
                    .parse()
                    .unwrap();
            let dek = service.decrypt_dek(&wrapped).unwrap();

            // Stored ciphertext remains decryptable with its original IDs.
            assert_eq!(dek.as_bytes(), &[2; 32]);
            assert_eq!(
                DataCipher::decrypt(&dek, &payload, b"user-1:email")
                    .unwrap()
                    .as_slice(),
                b"sensitive data"
            );
        }

        #[test]
        fn data_cipher_round_trips_stored_payload_with_dek_and_context() {
            let key = STANDARD.encode([1; 32]);
            let service = LocalDataKeyProvider::new(&Config::new(
                format!("test-kek-2026-01:{key}"),
                "test-kek-2026-01",
            ))
            .unwrap();
            let (dek, wrapped) = service.generate().unwrap();
            let payload =
                DataCipher::encrypt(&dek, "test-dek-2026-01", b"sensitive data", b"user-1:email")
                    .unwrap();
            let stored = payload.to_string();
            let restored: EncryptedPayload = stored.parse().unwrap();
            let restored_dek = service.decrypt_dek(&wrapped).unwrap();

            // Stored data decrypts with the restored DEK and matching context.
            assert_eq!(restored.key_id, "test-dek-2026-01");
            assert_eq!(
                DataCipher::decrypt(&restored_dek, &restored, b"user-1:email")
                    .unwrap()
                    .as_slice(),
                b"sensitive data"
            );
        }
    }
}
