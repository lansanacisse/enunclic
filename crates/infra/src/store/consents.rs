use enunclic_domain::consent::{ConsentPurpose, is_active};
use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::Result;

/// Une décision de l'utilisateur, telle qu'elle a été prise.
#[derive(Debug, Clone, Serialize)]
pub struct ConsentRecord {
    pub purpose: String,
    pub granted: bool,
    pub text_version: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// Dernière décision pour chaque finalité.
pub async fn latest(pool: &PgPool, user: Uuid) -> Result<Vec<ConsentRecord>> {
    Ok(sqlx::query_as!(
        ConsentRecord,
        "SELECT DISTINCT ON (purpose) purpose, granted, text_version, created_at
         FROM consents WHERE user_id = $1 ORDER BY purpose, created_at DESC, id DESC",
        user
    )
    .fetch_all(pool)
    .await?)
}

pub async fn history(pool: &PgPool, user: Uuid) -> Result<Vec<ConsentRecord>> {
    Ok(sqlx::query_as!(
        ConsentRecord,
        "SELECT purpose, granted, text_version, created_at FROM consents WHERE user_id = $1 ORDER BY id",
        user
    )
    .fetch_all(pool)
    .await?)
}

/// Vrai si l'accord donné porte sur le texte actuel.
pub async fn has(pool: &PgPool, user: Uuid, purpose: ConsentPurpose) -> Result<bool> {
    Ok(latest(pool, user)
        .await?
        .iter()
        .find(|decision| decision.purpose == purpose.as_str())
        .is_some_and(|decision| is_active(purpose, decision.granted, &decision.text_version)))
}

pub async fn record(
    pool: &PgPool,
    user: Uuid,
    purpose: ConsentPurpose,
    granted: bool,
    text_version: &str,
) -> Result<()> {
    sqlx::query!(
        "INSERT INTO consents (user_id, purpose, granted, text_version) VALUES ($1, $2, $3, $4)",
        user,
        purpose.as_str(),
        granted,
        text_version
    )
    .execute(pool)
    .await?;
    Ok(())
}
