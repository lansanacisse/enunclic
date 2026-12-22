//! Requêtes SQL. Chaque fonction qui touche un compte reçoit son identifiant.

pub mod account;
pub mod answers;
pub mod consents;
pub mod criteria;
pub mod facts;
pub mod inbound;
pub mod offers;
pub mod profile;
pub mod sessions;

use secrecy::{ExposeSecret, SecretString};
use sqlx::{PgPool, postgres::PgPoolOptions};
use uuid::Uuid;

use crate::{
    Result,
    crypto::{Keyring, UserKey, WrappedKey},
};

pub async fn connect(url: &SecretString, max_connections: u32) -> Result<PgPool> {
    Ok(PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(std::time::Duration::from_secs(5))
        .connect(url.expose_secret())
        .await?)
}

/// `None` si le compte n'existe plus.
pub async fn user_key(pool: &PgPool, keyring: &Keyring, user: Uuid) -> Result<Option<UserKey>> {
    let row = sqlx::query!(
        "SELECT wrapped_dek, kek_id FROM user_keys WHERE user_id = $1",
        user
    )
    .fetch_optional(pool)
    .await?;
    row.map(|row| {
        keyring.unwrap(
            user,
            &WrappedKey {
                kek_id: row.kek_id,
                bytes: row.wrapped_dek,
            },
        )
    })
    .transpose()
    .map_err(Into::into)
}
