//! Tâches à publier vers Redis.
//!
//! Une ligne reste en base jusqu'à la fin de la tâche. Si Redis perd un message ou si le worker
//! s'arrête, elle est republiée. Une tâche peut donc s'exécuter deux fois : chacune doit
//! supporter d'être rejouée.

use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    ExportAccount,
    /// Sujet : l'import, dans `ingestion_runs`.
    ImportOffers,
    /// Sujet : le compte.
    MatchOffers,
    /// Sujet : l'import de CV.
    ParseCv,
    /// Sujet : le compte.
    BuildSelection,
    /// Sujet : la candidature.
    GenerateApplication,
}

impl TaskKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ExportAccount => "export_account",
            Self::ImportOffers => "import_offers",
            Self::MatchOffers => "match_offers",
            Self::ParseCv => "parse_cv",
            Self::BuildSelection => "build_selection",
            Self::GenerateApplication => "generate_application",
        }
    }

    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        [
            Self::ExportAccount,
            Self::ImportOffers,
            Self::MatchOffers,
            Self::ParseCv,
            Self::BuildSelection,
            Self::GenerateApplication,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == raw)
    }
}

#[derive(Debug, Clone)]
pub struct Pending {
    pub id: Uuid,
    pub kind: String,
    pub subject_id: Uuid,
}

/// Ajoute une tâche. Renvoie `false` si une tâche de même clé attend déjà.
pub(crate) async fn enqueue(
    tx: &mut PgConnection,
    user: Option<Uuid>,
    kind: TaskKind,
    subject: Uuid,
    dedupe_key: &str,
) -> Result<bool> {
    let done = sqlx::query!(
        "INSERT INTO outbox (id, user_id, kind, subject_id, dedupe_key)
         VALUES ($1, $2, $3, $4, $5) ON CONFLICT (dedupe_key) DO NOTHING",
        Uuid::now_v7(),
        user,
        kind.as_str(),
        subject,
        dedupe_key
    )
    .execute(&mut *tx)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Réserve les tâches nouvelles, ou restées sans réponse depuis deux minutes.
pub async fn claim(pool: &PgPool, limit: i64) -> Result<Vec<Pending>> {
    Ok(sqlx::query_as!(
        Pending,
        "UPDATE outbox SET published_at = now() WHERE id IN (
           SELECT id FROM outbox
           WHERE published_at IS NULL OR published_at < now() - interval '2 minutes'
           ORDER BY created_at LIMIT $1 FOR UPDATE SKIP LOCKED)
         RETURNING id, kind, subject_id",
        limit
    )
    .fetch_all(pool)
    .await?)
}

/// Signale qu'une tâche longue avance encore, pour qu'elle ne soit pas republiée.
pub async fn touch(pool: &PgPool, id: Uuid) -> Result<()> {
    sqlx::query!("UPDATE outbox SET published_at = now() WHERE id = $1", id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Rend une tâche que Redis n'a pas acceptée, pour un nouvel essai au prochain passage.
pub async fn release(pool: &PgPool, id: Uuid) -> Result<()> {
    sqlx::query!("UPDATE outbox SET published_at = NULL WHERE id = $1", id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn complete(pool: &PgPool, id: Uuid) -> Result<()> {
    sqlx::query!("DELETE FROM outbox WHERE id = $1", id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Retire les tâches qui échouent depuis plus d'une heure, pour les déclarer en échec.
/// Une tâche jamais publiée n'est pas concernée : le worker était peut-être simplement arrêté.
pub async fn take_abandoned(pool: &PgPool) -> Result<Vec<Pending>> {
    Ok(sqlx::query_as!(
        Pending,
        "DELETE FROM outbox
         WHERE created_at < now() - interval '1 hour'
           AND published_at < now() - interval '2 minutes'
         RETURNING id, kind, subject_id"
    )
    .fetch_all(pool)
    .await?)
}
