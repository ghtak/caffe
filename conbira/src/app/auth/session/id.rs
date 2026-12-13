use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand_core::{OsRng, RngCore as _};
use sha2::{Digest as _, Sha256};

use crate::error::ResultExt as _;

pub(super) struct SessionId(String);

impl SessionId {
    const BYTE_LEN: usize = 32;

    pub(super) fn generate() -> crate::Result<Self> {
        let mut bytes = [0; Self::BYTE_LEN];
        OsRng
            .try_fill_bytes(&mut bytes)
            .map_err_internal("Failed to generate session ID", crate::here!())?;
        Ok(Self(URL_SAFE_NO_PAD.encode(bytes)))
    }

    pub(super) fn parse(value: &str) -> crate::Result<Self> {
        if Some(value.len()) != base64::encoded_len(Self::BYTE_LEN, false)
            || URL_SAFE_NO_PAD.decode_slice(value, &mut [0; Self::BYTE_LEN]) != Ok(Self::BYTE_LEN)
        {
            return Err(super::invalid_session(crate::here!()));
        }
        Ok(Self(value.to_owned()))
    }

    pub(super) fn cache_key(&self) -> String {
        // v2 키는 클라이언트에 전달한 인코딩 문자열을 해시한다.
        format!(
            "conbira:auth:session:v1:{}",
            URL_SAFE_NO_PAD.encode(Sha256::digest(&self.0))
        )
    }

    pub(super) fn into_string(self) -> String { self.0 }
}
