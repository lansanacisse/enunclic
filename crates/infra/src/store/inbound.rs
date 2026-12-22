//! Adresse de réception des alertes et messages reçus.

use enunclic_domain::{
    consent::ConsentPurpose,
    offer::{Offer, OfferSource, Salary},
};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use super::{consents, offers, user_key};
use crate::{
    Result,
    alerts::Alert,
    crypto::{Keyring, Slot, UserKey, random, sha256},
    matching,
};

const MAX_MESSAGES_PER_DAY: i64 = 50;

pub struct Alias {
    pub address: String,
    pub forwarding_code: Option<String>,
    pub created_at: OffsetDateTime,
}

fn slot(user: Uuid, column: &'static str) -> Slot {
    Slot {
        user,
        column,
        row: user,
    }
}
const ALIAS: &str = "inbound_aliases.alias";
const CODE: &str = "inbound_aliases.forwarding_code";

pub async fn alias(pool: &PgPool, key: &UserKey, user: Uuid) -> Result<Option<Alias>> {
    let row = sqlx::query!(
        "SELECT alias_enc, forwarding_code_enc, created_at FROM inbound_aliases WHERE user_id = $1",
        user
    )
    .fetch_optional(pool)
    .await?;
    let text = |column, sealed: &[u8]| {
        key.open(slot(user, column), sealed)
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
    };
    row.map(|row| {
        Ok(Alias {
            address: text(ALIAS, &row.alias_enc)?,
            forwarding_code: row
                .forwarding_code_enc
                .map(|sealed| text(CODE, &sealed))
                .transpose()?,
            created_at: row.created_at,
        })
    })
    .transpose()
}

/// Crée une adresse. La précédente cesse aussitôt de fonctionner.
pub async fn create_alias(
    pool: &PgPool,
    keyring: &Keyring,
    key: &UserKey,
    user: Uuid,
    domain: &str,
) -> Result<()> {
    // 80 bits d'aléa : l'adresse ne se devine pas.
    const LETTERS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
    let local: String = random::<16>()?
        .iter()
        .filter_map(|b| LETTERS.get(usize::from(b & 31)))
        .map(|b| char::from(*b))
        .collect();
    let address = format!("{local}@{domain}");
    sqlx::query!(
        "INSERT INTO inbound_aliases (user_id, alias_hash, alias_enc) VALUES ($1, $2, $3)
         ON CONFLICT (user_id) DO UPDATE SET alias_hash = EXCLUDED.alias_hash,
           alias_enc = EXCLUDED.alias_enc, forwarding_code_enc = NULL, created_at = now()",
        user,
        &keyring.email_hash(&address)?[..],
        key.seal(slot(user, ALIAS), address.as_bytes())?
    )
    .execute(pool)
    .await?;
    Ok(())
}

/// Compte autorisé à recevoir ce message, ou `None` s'il doit être ignoré.
pub async fn recipient(pool: &PgPool, keyring: &Keyring, address: &str) -> Result<Option<Uuid>> {
    let hash = keyring.email_hash(&address.trim().to_lowercase())?;
    let Some(user) = sqlx::query_scalar!(
        "SELECT user_id FROM inbound_aliases WHERE alias_hash = $1",
        &hash[..]
    )
    .fetch_optional(pool)
    .await?
    else {
        return Ok(None);
    };
    if !consents::has(pool, user, ConsentPurpose::EmailAlerts).await? {
        return Ok(None);
    }
    let today = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM inbound_emails
           WHERE user_id = $1 AND received_at > now() - interval '1 day'"#,
        user
    )
    .fetch_one(pool)
    .await?;
    Ok((today < MAX_MESSAGES_PER_DAY).then_some(user))
}

/// Enregistre les offres d'une alerte. Le message lui-même n'est pas conservé.
/// Renvoie le nombre de nouvelles offres. Un message déjà reçu est ignoré.
pub async fn receive(
    pool: &PgPool,
    keyring: &Keyring,
    user: Uuid,
    raw: &[u8],
    alert: Alert,
) -> Result<u32> {
    let Some(key) = user_key(pool, keyring, user).await? else {
        return Ok(0);
    };
    let identity = alert.message_id.as_deref().map_or(raw, str::as_bytes);
    let hash = sha256(&[user.as_bytes(), identity]);
    let mut tx = pool.begin().await?;
    let new = sqlx::query!(
        "INSERT INTO inbound_emails (message_hash, user_id, status) VALUES ($1, $2, 'done')
         ON CONFLICT DO NOTHING",
        &hash[..],
        user
    )
    .execute(&mut *tx)
    .await?;
    if new.rows_affected() == 0 {
        return Ok(0);
    }
    if let Some(code) = &alert.forwarding_code {
        sqlx::query!(
            "UPDATE inbound_aliases SET forwarding_code_enc = $2 WHERE user_id = $1",
            user,
            key.seal(slot(user, CODE), code.as_bytes())?
        )
        .execute(&mut *tx)
        .await?;
    }
    let mut found = 0;
    for item in alert.offers {
        let known = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM offers
                 WHERE url = $1 AND (owner_user_id IS NULL OR owner_user_id = $2)) AS "known!""#,
            item.link.url,
            user
        )
        .fetch_one(&mut *tx)
        .await?;
        if known {
            continue;
        }
        let offer = Offer {
            source_offer_id: format!("{}:{}", item.link.site.as_str(), item.link.id),
            url: item.link.url,
            title: item.title,
            company_name: None,
            sector_code: None,
            contract_type: None,
            remote_mode: None,
            salary: Salary::default(),
            insee_code: None,
            location_label: None,
            coordinates: None,
            description: String::new(),
            published_at: None,
            source_updated_at: None,
        };
        offers::upsert(&mut tx, OfferSource::Email, Some(user), &offer).await?;
        found += 1;
    }
    if found > 0 {
        sqlx::query!(
            "UPDATE inbound_emails SET offers_found = $3 WHERE user_id = $1 AND message_hash = $2",
            user,
            &hash[..],
            found
        )
        .execute(&mut *tx)
        .await?;
        let id = Uuid::now_v7();
        matching::enqueue(&mut tx, user, &format!("email-{id}")).await?;
    }
    tx.commit().await?;
    Ok(found.unsigned_abs())
}
