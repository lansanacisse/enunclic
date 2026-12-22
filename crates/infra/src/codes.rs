//! Jetons et codes : seule leur empreinte est conservée.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use enunclic_domain::account::code_from_random;
use uuid::Uuid;

use crate::crypto::{CryptoError, random, sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodePurpose {
    VerifyEmail,
    ResetPassword,
}

impl CodePurpose {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::VerifyEmail => "verify_email",
            Self::ResetPassword => "reset_password",
        }
    }
}

pub fn new_code() -> Result<String, CryptoError> {
    Ok(code_from_random(random()?))
}

#[must_use]
pub fn code_hash(user: Uuid, purpose: CodePurpose, code: &str) -> [u8; 32] {
    sha256(&[
        user.as_bytes(),
        purpose.as_str().as_bytes(),
        code.as_bytes(),
    ])
}

pub fn new_refresh_token() -> Result<String, CryptoError> {
    Ok(URL_SAFE_NO_PAD.encode(random::<32>()?))
}

#[must_use]
pub fn refresh_hash(token: &str) -> [u8; 32] {
    sha256(&[token.as_bytes()])
}
