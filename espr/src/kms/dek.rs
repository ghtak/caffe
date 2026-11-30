use std::fmt;
use std::str::FromStr;

use zeroize::Zeroizing;

use super::EncryptedPayload;

/// A data-encryption key wrapped by a locally configured KEK.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LocalWrappedDek(pub(super) EncryptedPayload);

impl LocalWrappedDek {
    pub(super) fn as_payload(&self) -> &EncryptedPayload { &self.0 }

    #[cfg(test)]
    pub(super) fn into_payload(self) -> EncryptedPayload { self.0 }
}

impl TryFrom<EncryptedPayload> for LocalWrappedDek {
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

impl FromStr for LocalWrappedDek {
    type Err = crate::Error;

    fn from_str(input: &str) -> crate::Result<Self> {
        input.parse::<EncryptedPayload>()?.try_into()
    }
}

impl fmt::Display for LocalWrappedDek {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { self.0.fmt(f) }
}

/// A plaintext data-encryption key cleared from memory when dropped.
pub struct PlainDek(pub(super) Zeroizing<Vec<u8>>);

impl PlainDek {
    pub fn as_bytes(&self) -> &[u8] { &self.0 }
}

impl TryFrom<Zeroizing<Vec<u8>>> for PlainDek {
    type Error = crate::Error;

    fn try_from(value: Zeroizing<Vec<u8>>) -> crate::Result<Self> {
        if value.len() != 32 {
            return Err(crate::Error::InvalidParameter(
                "DEK must be 32 bytes".into(),
            ));
        }
        Ok(Self(value))
    }
}

#[cfg(test)]
mod tests {
    mod contract {
        use super::super::{EncryptedPayload, LocalWrappedDek};

        #[test]
        fn plaintext_dek_requires_32_bytes() {
            use zeroize::Zeroizing;

            use super::super::PlainDek;

            assert!(PlainDek::try_from(Zeroizing::new(vec![0; 31])).is_err());
            assert_eq!(
                PlainDek::try_from(Zeroizing::new(vec![1; 32]))
                    .unwrap()
                    .as_bytes(),
                &[1; 32]
            );
        }

        #[test]
        fn wrapped_dek_rejects_payload_with_incorrect_ciphertext_length() {
            let payload =
                EncryptedPayload::new("test-kek-2026-01", vec![0; 12], vec![0; 47]).unwrap();

            // An encrypted payload of the wrong size cannot represent a wrapped
            // DEK.
            assert!(LocalWrappedDek::try_from(payload).is_err());
            assert!(
                "enc:test-kek-2026-01:bm9uY2U=:YQ=="
                    .parse::<LocalWrappedDek>()
                    .is_err()
            );
        }
    }
}
