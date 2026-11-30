use std::fmt;
use std::str::FromStr;

use zeroize::Zeroizing;

use super::EncryptedPayload;

/// A data-encryption key wrapped by a KEK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrappedDek(pub(super) EncryptedPayload);

impl WrappedDek {
    pub fn as_payload(&self) -> &EncryptedPayload { &self.0 }

    pub fn into_payload(self) -> EncryptedPayload { self.0 }
}

impl TryFrom<EncryptedPayload> for WrappedDek {
    type Error = crate::Error;

    fn try_from(payload: EncryptedPayload) -> crate::Result<Self> {
        if payload.ciphertext.len() != 48 {
            return Err(crate::Error::InvalidParameter(
                "invalid wrapped DEK length".into(),
            ));
        }
        Ok(Self(payload))
    }
}

impl FromStr for WrappedDek {
    type Err = crate::Error;

    fn from_str(input: &str) -> crate::Result<Self> {
        input.parse::<EncryptedPayload>()?.try_into()
    }
}

impl fmt::Display for WrappedDek {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { self.0.fmt(f) }
}

/// A plaintext data-encryption key cleared from memory when dropped.
pub struct PlainDek(pub(super) Zeroizing<Vec<u8>>);

impl PlainDek {
    pub fn as_bytes(&self) -> &[u8] { &self.0 }
}

#[cfg(test)]
mod tests {
    mod contract {
        use super::super::{EncryptedPayload, WrappedDek};

        #[test]
        fn wrapped_dek_rejects_payload_with_incorrect_ciphertext_length() {
            let payload =
                EncryptedPayload::new("test-kek-2026-01", vec![0; 12], vec![0; 47]).unwrap();

            // An encrypted payload of the wrong size cannot represent a wrapped
            // DEK.
            assert!(WrappedDek::try_from(payload).is_err());
            assert!(
                "enc:test-kek-2026-01:bm9uY2U=:YQ=="
                    .parse::<WrappedDek>()
                    .is_err()
            );
        }
    }
}
