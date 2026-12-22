use enunclic_domain::profile::Identity;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::{
    InfraError, Result,
    crypto::{Slot, UserKey},
};

fn slot(user: Uuid) -> Slot {
    Slot {
        user,
        column: "candidate_profiles.identity",
        row: user,
    }
}

pub async fn identity(pool: &PgPool, key: &UserKey, user: Uuid) -> Result<(Identity, i32)> {
    let mut conn = pool.acquire().await?;
    read(&mut conn, key, user, false).await
}

async fn read(
    conn: &mut PgConnection,
    key: &UserKey,
    user: Uuid,
    lock: bool,
) -> Result<(Identity, i32)> {
    if lock {
        self::lock(&mut *conn, user).await?;
    }
    let row = sqlx::query!(
        "SELECT identity_enc, version FROM candidate_profiles WHERE user_id = $1",
        user
    )
    .fetch_one(&mut *conn)
    .await?;
    let identity = match row.identity_enc {
        Some(sealed) => key.open_json(slot(user), &sealed)?,
        None => Identity::default(),
    };
    Ok((identity, row.version))
}

/// Lit, transforme puis enregistre l'identité, sans écraser une modification simultanée.
/// `change` renvoie `Err` pour abandonner.
pub async fn update_identity<E>(
    pool: &PgPool,
    key: &UserKey,
    user: Uuid,
    change: impl FnOnce(Identity) -> std::result::Result<Identity, E>,
) -> Result<std::result::Result<(), E>> {
    let mut tx = pool.begin().await?;
    let (current, _) = read(&mut tx, key, user, true).await?;
    let next = match change(current) {
        Ok(next) => next,
        Err(error) => return Ok(Err(error)),
    };
    sqlx::query!(
        "UPDATE candidate_profiles SET identity_enc = $2 WHERE user_id = $1",
        user,
        key.seal_json(slot(user), &next)?
    )
    .execute(&mut *tx)
    .await?;
    bump(&mut tx, user).await?;
    tx.commit().await?;
    Ok(Ok(()))
}

/// Verrouille le profil pour la durée de la transaction.
pub(crate) async fn lock(tx: &mut PgConnection, user: Uuid) -> Result<()> {
    sqlx::query_scalar!(
        "SELECT version FROM candidate_profiles WHERE user_id = $1 FOR UPDATE",
        user
    )
    .fetch_optional(&mut *tx)
    .await?
    .map(|_| ())
    .ok_or(InfraError::Corrupt("profil absent"))
}

/// Tout changement augmente la version : les anciens scores deviennent périmés.
pub(crate) async fn bump(tx: &mut PgConnection, user: Uuid) -> Result<()> {
    sqlx::query!(
        "UPDATE candidate_profiles SET version = version + 1, updated_at = now() WHERE user_id = $1",
        user
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}
