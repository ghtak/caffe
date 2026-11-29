mod config;
mod data_cipher;
mod dek;
mod key_management;
mod keyring;
mod payload;

pub use config::Config;
pub use data_cipher::DataCipher;
pub use dek::{PlainDek, WrappedDek};
pub use key_management::KeyManagementService;
pub use keyring::Keyring;
pub use payload::EncryptedPayload;

#[cfg(test)]
mod tests {
    mod contract {
        use base64::Engine;
        use base64::engine::general_purpose::STANDARD;

        use super::super::{Config, DataCipher, EncryptedPayload, KeyManagementService};

        #[test]
        fn data_cipher_round_trips_stored_payload_with_dek_and_context() {
            let key = STANDARD.encode([1; 32]);
            let service =
                KeyManagementService::new(&Config::new(format!("kek1:{key}"), "kek1")).unwrap();
            let (dek, wrapped) = service.generate().unwrap();
            let payload =
                DataCipher::encrypt(&dek, "dek1", b"sensitive data", b"user-1:email").unwrap();
            let stored = payload.to_string();
            let restored: EncryptedPayload = stored.parse().unwrap();
            let restored_dek = service.decrypt_dek(&wrapped).unwrap();

            // Stored data decrypts with the restored DEK and matching context.
            assert_eq!(restored.key_version, "dek1");
            assert_eq!(
                DataCipher::decrypt(&restored_dek, &restored, b"user-1:email")
                    .unwrap()
                    .as_slice(),
                b"sensitive data"
            );
        }
    }
}
