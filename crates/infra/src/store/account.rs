use enunclic_domain::account::EmailAddress;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    Result,
    codes::{CodePurpose, code_hash},
    crypto::{Keyring, Slot, UserKey},
};

pub struct Credentials {
    pub user: Uuid,
    pub password_hash: String,
    pub verified: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Registration {
    /// Compte créé, ou jamais confirmé et donc remplacé : le code doit être envoyé.
    CodeIssued,
    AlreadyVerified,
}

pub(crate) fn email_slot(user: Uuid) -> Slot {
    Slot {
        user,
        column: "users.email",
        row: user,
    }
}

pub async fn credentials(
    pool: &PgPool,
    keyring: &Keyring,
    email: &EmailAddress,
) -> Result<Option<Credentials>> {
    let hash = keyring.email_hash(email.as_str())?;
    Ok(sqlx::query_as!(
        Credentials,
        r#"SELECT id AS "user", password_hash, email_verified_at IS NOT NULL AS "verified!"
           FROM users WHERE email_hash = $1"#,
        &hash[..]
    )
    .fetch_optional(pool)
    .await?)
}

pub async fn password_hash(pool: &PgPool, user: Uuid) -> Result<Option<String>> {
    Ok(
        sqlx::query_scalar!("SELECT password_hash FROM users WHERE id = $1", user)
            .fetch_optional(pool)
            .await?,
    )
}

pub async fn register(
    pool: &PgPool,
    keyring: &Keyring,
    email: &EmailAddress,
    password_hash: &str,
    code: &str,
) -> Result<Registration> {
    let email_hash = keyring.email_hash(email.as_str())?;
    let id = Uuid::now_v7();
    let key = UserKey::generate()?;
    let wrapped = keyring.wrap(id, &key)?;
    let sealed_email = key.seal(email_slot(id), email.as_str().as_bytes())?;

    let mut tx = pool.begin().await?;
    let created = sqlx::query_scalar!(
        "INSERT INTO users (id, email_enc, email_hash, password_hash) VALUES ($1, $2, $3, $4)
         ON CONFLICT (email_hash) DO NOTHING RETURNING id",
        id,
        sealed_email,
        &email_hash[..],
        password_hash
    )
    .fetch_optional(&mut *tx)
    .await?;

    let user = if created.is_some() {
        sqlx::query!(
            "INSERT INTO user_keys (user_id, wrapped_dek, kek_id) VALUES ($1, $2, $3)",
            id,
            wrapped.bytes,
            wrapped.kek_id
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!("INSERT INTO candidate_profiles (user_id) VALUES ($1)", id)
            .execute(&mut *tx)
            .await?;
        sqlx::query!("INSERT INTO search_criteria (user_id) VALUES ($1)", id)
            .execute(&mut *tx)
            .await?;
        id
    } else {
        // Un compte non confirmé est vide : la dernière inscription l'emporte.
        let replaced = sqlx::query_scalar!(
            "UPDATE users SET password_hash = $2
             WHERE email_hash = $1 AND email_verified_at IS NULL RETURNING id",
            &email_hash[..],
            password_hash
        )
        .fetch_optional(&mut *tx)
        .await?;
        match replaced {
            Some(user) => user,
            None => return Ok(Registration::AlreadyVerified),
        }
    };
    issue_code(&mut tx, user, CodePurpose::VerifyEmail, code).await?;
    tx.commit().await?;
    Ok(Registration::CodeIssued)
}

pub async fn request_password_reset(pool: &PgPool, user: Uuid, code: &str) -> Result<()> {
    let mut tx = pool.begin().await?;
    issue_code(&mut tx, user, CodePurpose::ResetPassword, code).await?;
    tx.commit().await?;
    Ok(())
}

/// Un nouveau code annule le précédent.
async fn issue_code(
    tx: &mut sqlx::PgConnection,
    user: Uuid,
    purpose: CodePurpose,
    code: &str,
) -> Result<()> {
    sqlx::query!(
        "DELETE FROM one_time_tokens WHERE user_id = $1 AND purpose = $2",
        user,
        purpose.as_str()
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "INSERT INTO one_time_tokens (token_hash, user_id, purpose, expires_at)
         VALUES ($1, $2, $3, now() + interval '1 hour')",
        &code_hash(user, purpose, code)[..],
        user,
        purpose.as_str()
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn consume_code(
    tx: &mut sqlx::PgConnection,
    user: Uuid,
    purpose: CodePurpose,
    code: &str,
) -> Result<bool> {
    let done = sqlx::query!(
        "UPDATE one_time_tokens SET used_at = now()
         WHERE token_hash = $1 AND user_id = $2 AND purpose = $3
           AND used_at IS NULL AND expires_at > now()",
        &code_hash(user, purpose, code)[..],
        user,
        purpose.as_str()
    )
    .execute(&mut *tx)
    .await?;
    Ok(done.rows_affected() == 1)
}

pub async fn verify_email(pool: &PgPool, user: Uuid, code: &str) -> Result<bool> {
    let mut tx = pool.begin().await?;
    if !consume_code(&mut tx, user, CodePurpose::VerifyEmail, code).await? {
        return Ok(false);
    }
    sqlx::query!(
        "UPDATE users SET email_verified_at = now() WHERE id = $1",
        user
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Change le mot de passe et ferme toutes les sessions ouvertes.
pub async fn reset_password(
    pool: &PgPool,
    user: Uuid,
    code: &str,
    password_hash: &str,
) -> Result<bool> {
    let mut tx = pool.begin().await?;
    if !consume_code(&mut tx, user, CodePurpose::ResetPassword, code).await? {
        return Ok(false);
    }
    sqlx::query!(
        "UPDATE users SET password_hash = $2 WHERE id = $1",
        user,
        password_hash
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!(
        "UPDATE refresh_tokens SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL",
        user
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Efface le compte, sa clé et toutes ses données en une transaction.
pub async fn delete(pool: &PgPool, user: Uuid) -> Result<()> {
    let mut tx = pool.begin().await?;
    let deleted = sqlx::query!("DELETE FROM users WHERE id = $1", user)
        .execute(&mut *tx)
        .await?;
    if deleted.rows_affected() == 1 {
        sqlx::query!("INSERT INTO account_deletions (user_id) VALUES ($1)", user)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(())
}

pub struct Purged {
    pub tokens: u64,
    pub codes: u64,
    pub exports: u64,
    pub accounts: u64,
    pub offers: u64,
    pub history: u64,
}

/// Applique les durées de conservation.
pub async fn purge_expired(pool: &PgPool) -> Result<Purged> {
    let tokens = sqlx::query!("DELETE FROM refresh_tokens WHERE expires_at < now()")
        .execute(pool)
        .await?
        .rows_affected();
    let codes = sqlx::query!("DELETE FROM one_time_tokens WHERE expires_at < now()")
        .execute(pool)
        .await?
        .rows_affected();
    let exports = sqlx::query!(
        "DELETE FROM account_exports
         WHERE expires_at < now() OR (status = 'failed' AND created_at < now() - interval '2 days')"
    )
    .execute(pool)
    .await?
    .rows_affected();
    // Inscription jamais confirmée.
    let accounts = sqlx::query!(
        "DELETE FROM users
         WHERE email_verified_at IS NULL AND created_at < now() - interval '7 days'"
    )
    .execute(pool)
    .await?
    .rows_affected();
    // Une offre disparue de France Travail est déjà retirée à chaque import. Ceci couvre les
    // offres privées, dont la source n'est jamais interrogée.
    let offers = sqlx::query!("DELETE FROM offers WHERE last_seen_at < now() - interval '60 days'")
        .execute(pool)
        .await?
        .rows_affected();
    let matches =
        sqlx::query!("DELETE FROM offer_matches WHERE created_at < now() - interval '90 days'")
            .execute(pool)
            .await?
            .rows_affected();
    let emails =
        sqlx::query!("DELETE FROM inbound_emails WHERE received_at < now() - interval '90 days'")
            .execute(pool)
            .await?
            .rows_affected();
    let selections =
        sqlx::query!("DELETE FROM daily_selections WHERE created_at < now() - interval '90 days'")
            .execute(pool)
            .await?
            .rows_affected();
    let usage = sqlx::query!("DELETE FROM llm_usage WHERE created_at < now() - interval '90 days'")
        .execute(pool)
        .await?
        .rows_affected();
    let runs =
        sqlx::query!("DELETE FROM ingestion_runs WHERE started_at < now() - interval '90 days'")
            .execute(pool)
            .await?
            .rows_affected();
    Ok(Purged {
        offers,
        history: matches + emails + selections + usage + runs,
        tokens,
        codes,
        exports,
        accounts,
    })
}

pub async fn email(pool: &PgPool, key: &UserKey, user: Uuid) -> Result<Option<String>> {
    Ok(email_and_creation(pool, key, user)
        .await?
        .map(|(email, _)| email))
}

pub(crate) async fn email_and_creation(
    pool: &PgPool,
    key: &UserKey,
    user: Uuid,
) -> Result<Option<(String, OffsetDateTime)>> {
    let row = sqlx::query!(
        "SELECT email_enc, created_at FROM users WHERE id = $1",
        user
    )
    .fetch_optional(pool)
    .await?;
    row.map(|row| {
        let email = key.open(email_slot(user), &row.email_enc)?;
        Ok((String::from_utf8_lossy(&email).into_owned(), row.created_at))
    })
    .transpose()
}
