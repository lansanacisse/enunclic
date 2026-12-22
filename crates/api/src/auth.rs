//! Jetons d'accès de 10 minutes et identification de l'utilisateur.

use axum::{
    extract::FromRequestParts,
    http::{header, request::Parts},
};
use enunclic_infra::{crypto::UserKey, store};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{AppState, error::ApiError};

pub const ACCESS_LIFETIME_SECONDS: i64 = 600;
const ISSUER: &str = "enunclic";
const AUDIENCE: &str = "enunclic-extension";

#[derive(Serialize, Deserialize)]
struct Claims {
    sub: Uuid,
    iss: String,
    aud: String,
    iat: i64,
    exp: i64,
}

pub struct AccessTokens {
    encoding: EncodingKey,
    decoding: DecodingKey,
    validation: Validation,
}

impl AccessTokens {
    pub fn new(secret: &SecretString) -> anyhow::Result<Self> {
        let secret = secret.expose_secret().as_bytes();
        anyhow::ensure!(
            secret.len() >= 32,
            "ENUNCLIC_JWT_SECRET doit faire au moins 32 caractères"
        );
        let mut validation = Validation::new(Algorithm::HS256);
        validation.leeway = 5;
        validation.set_issuer(&[ISSUER]);
        validation.set_audience(&[AUDIENCE]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        Ok(Self {
            encoding: EncodingKey::from_secret(secret)?,
            decoding: DecodingKey::from_secret(secret)?,
            validation,
        })
    }

    pub fn issue(&self, user: Uuid, now: OffsetDateTime) -> Result<String, ApiError> {
        let iat = now.unix_timestamp();
        let claims = Claims {
            sub: user,
            iss: ISSUER.to_owned(),
            aud: AUDIENCE.to_owned(),
            iat,
            exp: iat + ACCESS_LIFETIME_SECONDS,
        };
        encode(&Header::new(Algorithm::HS256), &claims, &self.encoding)
            .map_err(|error| ApiError::Internal(error.into()))
    }

    pub fn verify(&self, token: &str) -> Option<Uuid> {
        decode::<Claims>(token, &self.decoding, &self.validation)
            .ok()
            .map(|data| data.claims.sub)
    }
}

/// Utilisateur identifié, avec la clé de ses données.
/// Un compte supprimé n'a plus de clé : son jeton cesse aussitôt de fonctionner.
pub struct User {
    pub id: Uuid,
    pub key: UserKey,
}

impl FromRequestParts<AppState> for User {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, app: &AppState) -> Result<Self, ApiError> {
        let id = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .and_then(|token| app.tokens.verify(token))
            .ok_or_else(ApiError::session)?;
        app.accounts.check_user(id)?;
        let key = store::user_key(&app.pool, &app.keyring, id)
            .await?
            .ok_or_else(ApiError::session)?;
        Ok(Self { id, key })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(secret: &str) -> AccessTokens {
        AccessTokens::new(&secret.repeat(32).into()).unwrap()
    }

    #[test]
    fn a_token_is_valid_for_its_lifetime_only() {
        let (tokens, user, now) = (tokens("a"), Uuid::now_v7(), OffsetDateTime::now_utc());
        assert_eq!(tokens.verify(&tokens.issue(user, now).unwrap()), Some(user));
        let old = now - time::Duration::seconds(ACCESS_LIFETIME_SECONDS + 10);
        assert_eq!(tokens.verify(&tokens.issue(user, old).unwrap()), None);
    }

    #[test]
    fn forged_tokens_are_refused() {
        let token = tokens("b")
            .issue(Uuid::now_v7(), OffsetDateTime::now_utc())
            .unwrap();
        assert_eq!(tokens("a").verify(&token), None);
        // En-tête {"alg":"none"} et signature vide.
        let payload = token.split('.').nth(1).unwrap();
        assert_eq!(
            tokens("b").verify(&format!("eyJhbGciOiJub25lIn0.{payload}.")),
            None
        );
        assert_eq!(tokens("b").verify(""), None);
    }

    #[test]
    fn a_short_secret_stops_the_startup() {
        assert!(AccessTokens::new(&"court".to_owned().into()).is_err());
    }
}
