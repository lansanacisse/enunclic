//! Réponses retenues d'une candidature à l'autre, à la demande de l'utilisateur.

use enunclic_domain::question::{Policy, key as question_key, policy};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    Result,
    crypto::{Slot, UserKey},
};

/// Au-delà, la plus ancienne laisse sa place.
const MAX_SAVED: usize = 100;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SavedAnswer {
    pub id: Uuid,
    pub question: String,
    pub answer: String,
}

#[derive(Serialize, Deserialize)]
struct Content {
    question: String,
    answer: String,
}

fn slot(user: Uuid, row: Uuid) -> Slot {
    Slot {
        user,
        column: "saved_answers.content",
        row,
    }
}

/// De la plus récente à la plus ancienne.
pub async fn list(pool: &PgPool, key: &UserKey, user: Uuid) -> Result<Vec<SavedAnswer>> {
    sqlx::query!(
        "SELECT id, content_enc FROM saved_answers WHERE user_id = $1 ORDER BY updated_at DESC, id",
        user
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .map(|row| {
        let content: Content = key.open_json(slot(user, row.id), &row.content_enc)?;
        Ok(SavedAnswer {
            id: row.id,
            question: content.question,
            answer: content.answer,
        })
    })
    .collect()
}

/// Retient une réponse, à la place de l'ancienne. Renvoie `false` si la question est trop
/// personnelle pour être conservée.
pub async fn save(
    pool: &PgPool,
    key: &UserKey,
    user: Uuid,
    question: String,
    answer: String,
) -> Result<bool> {
    if policy(&question) == Policy::Private {
        return Ok(false);
    }
    let saved = list(pool, key, user).await?;
    let wanted = question_key(&question);
    let mut replaced: Vec<Uuid> = saved
        .iter()
        .filter(|item| question_key(&item.question) == wanted)
        .map(|item| item.id)
        .collect();
    replaced.extend(saved.iter().skip(MAX_SAVED - 1).map(|item| item.id));
    let id = Uuid::now_v7();
    let content = key.seal_json(slot(user, id), &Content { question, answer })?;
    let mut tx = pool.begin().await?;
    sqlx::query!(
        "DELETE FROM saved_answers WHERE user_id = $1 AND id = ANY($2)",
        user,
        &replaced
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO saved_answers (id, user_id, content_enc) VALUES ($1, $2, $3)",
        id,
        user,
        content
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

pub async fn remove(pool: &PgPool, user: Uuid, id: Uuid) -> Result<bool> {
    let done = sqlx::query!(
        "DELETE FROM saved_answers WHERE id = $1 AND user_id = $2",
        id,
        user
    )
    .execute(pool)
    .await?;
    Ok(done.rows_affected() == 1)
}
