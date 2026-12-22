use enunclic_domain::session::{REFRESH_LIFETIME, RefreshDecision, RefreshToken, decide_refresh};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    Result,
    codes::{new_refresh_token, refresh_hash},
};

pub enum Refreshed {
    Renewed {
        user: Uuid,
        refresh_token: String,
    },
    Refused,
    /// Réutilisation détectée, toute la famille vient d'être fermée.
    FamilyRevoked,
}

pub async fn open(pool: &PgPool, user: Uuid) -> Result<String> {
    let token = new_refresh_token()?;
    let mut tx = pool.begin().await?;
    insert(&mut tx, user, Uuid::now_v7(), &token).await?;
    sqlx::query!("UPDATE users SET last_seen_at = now() WHERE id = $1", user)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(token)
}

pub async fn refresh(pool: &PgPool, token: &str, now: OffsetDateTime) -> Result<Refreshed> {
    let mut tx = pool.begin().await?;
    let Some(row) = sqlx::query!(
        "SELECT id, user_id, family_id, expires_at, used_at, revoked_at
         FROM refresh_tokens WHERE token_hash = $1 FOR UPDATE",
        &refresh_hash(token)[..]
    )
    .fetch_optional(&mut *tx)
    .await?
    else {
        return Ok(Refreshed::Refused);
    };
    let state = RefreshToken {
        expires_at: row.expires_at,
        used_at: row.used_at,
        revoked_at: row.revoked_at,
    };
    match decide_refresh(&state, now) {
        RefreshDecision::Refuse => Ok(Refreshed::Refused),
        RefreshDecision::RevokeFamily => {
            revoke_family(&mut tx, row.family_id).await?;
            tx.commit().await?;
            Ok(Refreshed::FamilyRevoked)
        }
        RefreshDecision::Rotate => {
            // La première utilisation fait foi, sinon la tolérance se prolongerait sans fin.
            sqlx::query!(
                "UPDATE refresh_tokens SET used_at = COALESCE(used_at, $2) WHERE id = $1",
                row.id,
                now
            )
            .execute(&mut *tx)
            .await?;
            sqlx::query!(
                "UPDATE users SET last_seen_at = now() WHERE id = $1",
                row.user_id
            )
            .execute(&mut *tx)
            .await?;
            let refresh_token = new_refresh_token()?;
            insert(&mut tx, row.user_id, row.family_id, &refresh_token).await?;
            tx.commit().await?;
            Ok(Refreshed::Renewed {
                user: row.user_id,
                refresh_token,
            })
        }
    }
}

/// Ferme la session à laquelle appartient ce jeton. Un jeton inconnu est ignoré.
pub async fn close(pool: &PgPool, token: &str) -> Result<()> {
    sqlx::query!(
        "UPDATE refresh_tokens SET revoked_at = now()
         WHERE revoked_at IS NULL AND family_id =
           (SELECT family_id FROM refresh_tokens WHERE token_hash = $1)",
        &refresh_hash(token)[..]
    )
    .execute(pool)
    .await?;
    Ok(())
}

async fn insert(tx: &mut sqlx::PgConnection, user: Uuid, family: Uuid, token: &str) -> Result<()> {
    sqlx::query!(
        "INSERT INTO refresh_tokens (id, user_id, family_id, token_hash, expires_at)
         VALUES ($1, $2, $3, $4, $5)",
        Uuid::now_v7(),
        user,
        family,
        &refresh_hash(token)[..],
        OffsetDateTime::now_utc() + REFRESH_LIFETIME
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn revoke_family(tx: &mut sqlx::PgConnection, family: Uuid) -> Result<()> {
    sqlx::query!(
        "UPDATE refresh_tokens SET revoked_at = now() WHERE family_id = $1 AND revoked_at IS NULL",
        family
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}
