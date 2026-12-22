//! Export complet des données d'un compte.
//!
//! Chaque étape qui ajoute des données personnelles doit compléter `Archive`.

use base64::{Engine, engine::general_purpose::STANDARD};
use enunclic_domain::{criteria::Criteria, profile::Identity};
use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    Result,
    applications::{self, ApplicationDetail},
    chatgpt,
    crypto::{Keyring, Slot, UserKey},
    cv,
    matching::{self, MatchSummary},
    outbox,
    store::{
        self, answers::SavedAnswer, consents::ConsentRecord, facts::Fact, offers::OfferSummary,
    },
};

#[derive(Serialize)]
struct Archive {
    format: &'static str,
    #[serde(with = "time::serde::rfc3339")]
    generated_at: OffsetDateTime,
    account: Account,
    consents: Vec<ConsentRecord>,
    identity: Identity,
    facts: Vec<Fact>,
    criteria: Criteria,
    /// Réponses retenues pour les prochains formulaires.
    saved_answers: Vec<SavedAnswer>,
    alert_address: Option<String>,
    /// Compte ChatGPT connecté. Ses jetons ne sont pas exportés : ils ouvriraient l'accès.
    chatgpt_account: Option<String>,
    /// Offres affichées puis enregistrées, ou reçues par e-mail.
    private_offers: Vec<OfferSummary>,
    matches: Vec<MatchSummary>,
    applications: Vec<ApplicationDetail>,
    /// Dernier CV importé, en base64.
    cv_pdf_base64: Option<String>,
}

#[derive(Serialize)]
struct Account {
    id: Uuid,
    email: String,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
}

pub struct ExportState {
    pub status: String,
    pub expires_at: Option<OffsetDateTime>,
    pub archive: Option<Zeroizing<Vec<u8>>>,
}

fn slot(user: Uuid, export: Uuid) -> Slot {
    Slot {
        user,
        column: "account_exports.archive",
        row: export,
    }
}

/// Enregistre la demande et sa tâche dans la même transaction.
/// Une demande déjà en cours est renvoyée telle quelle.
pub async fn request(pool: &PgPool, user: Uuid) -> Result<Uuid> {
    let mut tx = pool.begin().await?;
    sqlx::query_scalar!("SELECT id FROM users WHERE id = $1 FOR UPDATE", user)
        .fetch_optional(&mut *tx)
        .await?;
    let running = sqlx::query_scalar!(
        "SELECT id FROM account_exports WHERE user_id = $1 AND status IN ('pending', 'running')",
        user
    )
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(id) = running {
        return Ok(id);
    }
    let id = Uuid::now_v7();
    sqlx::query!(
        "INSERT INTO account_exports (id, user_id) VALUES ($1, $2)",
        id,
        user
    )
    .execute(&mut *tx)
    .await?;
    outbox::enqueue(
        &mut tx,
        Some(user),
        outbox::TaskKind::ExportAccount,
        id,
        &format!("export_account:{id}"),
    )
    .await?;
    tx.commit().await?;
    Ok(id)
}

pub async fn state(
    pool: &PgPool,
    key: &UserKey,
    user: Uuid,
    export: Uuid,
) -> Result<Option<ExportState>> {
    let row = sqlx::query!(
        r#"SELECT status::text AS "status!", expires_at, archive_enc FROM account_exports
           WHERE id = $1 AND user_id = $2 AND (expires_at IS NULL OR expires_at > now())"#,
        export,
        user
    )
    .fetch_optional(pool)
    .await?;
    row.map(|row| {
        Ok(ExportState {
            status: row.status,
            expires_at: row.expires_at,
            archive: row
                .archive_enc
                .map(|sealed| key.open(slot(user, export), &sealed))
                .transpose()?,
        })
    })
    .transpose()
}

/// Construit l'archive. Sans effet si elle existe déjà ou si le compte a été supprimé.
pub async fn build(pool: &PgPool, keyring: &Keyring, export: Uuid) -> Result<()> {
    let Some(user) = sqlx::query_scalar!(
        "UPDATE account_exports SET status = 'running'
         WHERE id = $1 AND status IN ('pending', 'running') RETURNING user_id",
        export
    )
    .fetch_optional(pool)
    .await?
    else {
        return Ok(());
    };
    let Some(key) = store::user_key(pool, keyring, user).await? else {
        return Ok(());
    };
    let Some((email, created_at)) = store::account::email_and_creation(pool, &key, user).await?
    else {
        return Ok(());
    };
    let archive = Archive {
        format: "enunclic-export-1",
        generated_at: OffsetDateTime::now_utc(),
        account: Account {
            id: user,
            email,
            created_at,
        },
        consents: store::consents::history(pool, user).await?,
        identity: store::profile::identity(pool, &key, user).await?.0,
        facts: store::facts::list(pool, &key, user).await?,
        criteria: store::criteria::get(pool, &key, user).await?.0,
        saved_answers: store::answers::list(pool, &key, user).await?,
        chatgpt_account: chatgpt::account_email(pool, &key, user).await?,
        alert_address: store::inbound::alias(pool, &key, user)
            .await?
            .map(|a| a.address),
        private_offers: store::offers::private_summaries(pool, user).await?,
        matches: matching::summaries(pool, &key, user).await?,
        applications: applications::export(pool, &key, user).await?,
        cv_pdf_base64: cv::current_pdf(pool, &key, user)
            .await?
            .map(|pdf| STANDARD.encode(pdf.as_slice())),
    };
    sqlx::query!(
        "UPDATE account_exports
         SET status = 'done', archive_enc = $2, expires_at = now() + interval '48 hours'
         WHERE id = $1",
        export,
        key.seal_json(slot(user, export), &archive)?
    )
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn mark_failed(pool: &PgPool, export: Uuid) -> Result<()> {
    sqlx::query!(
        "UPDATE account_exports SET status = 'failed'
         WHERE id = $1 AND status IN ('pending', 'running')",
        export
    )
    .execute(pool)
    .await?;
    Ok(())
}
