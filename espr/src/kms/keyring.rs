use std::collections::BTreeMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use zeroize::Zeroizing;

/// A collection of key-encryption keys identified by ID.
pub struct Keyring {
    keys: BTreeMap<String, Zeroizing<Vec<u8>>>,
    primary_kek_id: String,
}

impl Keyring {
    pub fn new(input: &str, primary_kek_id: &str) -> crate::Result<Self> {
        let mut keys = BTreeMap::new();
        for entry in input.split(',') {
            let (id, encoded_key) = entry
                .split_once(':')
                .ok_or_else(|| crate::Error::InvalidParameter("invalid key entry".into()))?;
            if id.is_empty() {
                return Err(crate::Error::InvalidParameter(
                    "key id must not be empty".into(),
                ));
            }
            let mut key = Zeroizing::new(Vec::new());
            STANDARD
                .decode_vec(encoded_key, &mut key)
                .map_err(|_| crate::Error::InvalidParameter("invalid base64 key".into()))?;
            if key.len() != 32 {
                return Err(crate::Error::InvalidParameter(
                    "AES-256-GCM KEK must be 32 bytes".into(),
                ));
            }
            if keys.insert(id.to_owned(), key).is_some() {
                return Err(crate::Error::InvalidParameter("duplicate key id".into()));
            }
        }
        if !keys.contains_key(primary_kek_id) {
            return Err(crate::Error::InvalidParameter(
                "primary key id not found".into(),
            ));
        }
        Ok(Self {
            keys,
            primary_kek_id: primary_kek_id.to_owned(),
        })
    }

    pub fn primary(&self) -> crate::Result<(&str, &[u8])> {
        Ok((&self.primary_kek_id, self.get(&self.primary_kek_id)?))
    }

    pub fn get(&self, id: &str) -> crate::Result<&[u8]> {
        self.keys
            .get(id)
            .map(|key| key.as_slice())
            .ok_or_else(|| crate::Error::NotFound("key id".into()))
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use base64::Engine;
        use base64::engine::general_purpose::STANDARD;

        use super::super::Keyring;

        #[test]
        fn primary_returns_explicit_id_and_decoded_key() {
            let old = STANDARD.encode([1; 32]);
            let new = STANDARD.encode([2; 32]);
            let keyring = Keyring::new(
                &format!("test-kek-2026-09:{old},test-kek-2026-10:{new}"),
                "test-kek-2026-10",
            )
            .unwrap();

            // Explicit selection does not depend on string ordering.
            assert_eq!(
                keyring.primary().unwrap(),
                ("test-kek-2026-10", [2; 32].as_slice())
            );
        }

        #[test]
        fn get_finds_a_key_by_its_string_id() {
            let one = STANDARD.encode([1; 32]);
            let two = STANDARD.encode([2; 32]);
            let keyring = Keyring::new(
                &format!("test-kek-2026-01:{one},test-kek-2026-02:{two}"),
                "test-kek-2026-02",
            )
            .unwrap();

            // Lookup returns the decoded key only for a registered id.
            assert_eq!(keyring.get("test-kek-2026-01").unwrap(), [1; 32].as_slice());
            assert!(matches!(
                keyring.get("test-kek-2026-03"),
                Err(crate::Error::NotFound(_))
            ));
        }
    }
    mod edge {
        use base64::Engine;
        use base64::engine::general_purpose::STANDARD;

        use super::super::Keyring;

        #[test]
        fn rejects_invalid_or_duplicate_entries() {
            for input in [
                "",
                "test-kek-2026-01:",
                "test-kek-2026-01:not-base64!",
                "test-kek-2026-01:b25l,test-kek-2026-01:dHdv",
                ":b25l",
            ] {
                // Invalid configuration cannot create a keyring.
                assert!(Keyring::new(input, "test-kek-2026-01").is_err(), "{input}");
            }
            let key = STANDARD.encode([1; 32]);
            assert!(
                Keyring::new(
                    &format!("test-kek-2026-01:{key},test-kek-2026-01:{key}"),
                    "test-kek-2026-01"
                )
                .is_err()
            );
            assert!(Keyring::new(&format!("test-kek-2026-01:{key}"), "test-kek-2026-02").is_err());
        }
        use ring::digest::{SHA256, digest};

        #[test]
        #[ignore = "development utility; set CAFFE_DEV_KEK_INPUT and run with --ignored --nocapture"]
        fn generate_development_kek_from_input() {
            // CAFFE_DEV_KEK_INPUT='원하는 문자열' cargo test -p espr
            // generate_development_kek_from_input -- --ignored --nocapture
            let input = std::env::var("CAFFE_DEV_KEK_INPUT")
                .expect("set CAFFE_DEV_KEK_INPUT to a non-empty development input");
            assert!(!input.is_empty(), "development input must not be empty");
            let encoded = STANDARD.encode(digest(&SHA256, input.as_bytes()));
            let entry = format!("dev:{encoded}");
            let keyring = Keyring::new(&entry, "dev").unwrap();

            // The generated entry is accepted by the KMS keyring.
            assert_eq!(keyring.primary().unwrap().1.len(), 32);
            println!("Development KEK (do not use in production): {entry}");
        }
    }
}
