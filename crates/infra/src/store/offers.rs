use enunclic_domain::offer::{Offer, OfferSource};
use serde::Serialize;
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{Result, crypto::sha256};

/// Ajoute ou met à jour une offre. Renvoie son identifiant, et `true` si elle est nouvelle.
pub(crate) async fn upsert(
    tx: &mut PgConnection,
    source: OfferSource,
    owner: Option<Uuid>,
    offer: &Offer,
) -> Result<(Uuid, bool)> {
    let fingerprint = sha256(&[offer.fingerprint_text().as_bytes()]);
    let id = Uuid::now_v7();
    let row = sqlx::query!(
        r#"INSERT INTO offers (id, owner_user_id, source, source_offer_id, url, title, company_name,
             sector_code, contract_type, remote_mode, salary_min_eur, salary_max_eur, insee_code,
             location_label, lat, lon, description, fingerprint, published_at, source_updated_at)
           VALUES ($1, $2, $3::text::offer_source, $4, $5, $6, $7, $8, $9::text::contract_type,
             $10::text::remote_mode, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20)
           ON CONFLICT (owner_user_id, source, source_offer_id) DO UPDATE SET
             url = EXCLUDED.url, title = EXCLUDED.title, company_name = EXCLUDED.company_name,
             sector_code = EXCLUDED.sector_code, contract_type = EXCLUDED.contract_type,
             remote_mode = EXCLUDED.remote_mode, salary_min_eur = EXCLUDED.salary_min_eur,
             salary_max_eur = EXCLUDED.salary_max_eur, insee_code = EXCLUDED.insee_code,
             location_label = EXCLUDED.location_label, lat = EXCLUDED.lat, lon = EXCLUDED.lon,
             description = EXCLUDED.description, fingerprint = EXCLUDED.fingerprint,
             published_at = EXCLUDED.published_at, source_updated_at = EXCLUDED.source_updated_at,
             last_seen_at = now()
           RETURNING id"#,
        id,
        owner,
        source.as_str() as _,
        offer.source_offer_id,
        offer.url,
        offer.title,
        offer.company_name,
        offer.sector_code,
        offer.contract_type.map(|c| c.as_str()) as _,
        offer.remote_mode.map(|r| r.as_str()) as _,
        offer.salary.min,
        offer.salary.max,
        offer.insee_code,
        offer.location_label,
        offer.coordinates.map(|c| c.0),
        offer.coordinates.map(|c| c.1),
        offer.description,
        &fingerprint[..],
        offer.published_at,
        offer.source_updated_at
    )
    .fetch_one(&mut *tx)
    .await?;
    Ok((row.id, row.id == id))
}

/// Enregistre une offre affichée par l'utilisateur, visible de lui seul.
pub async fn capture(
    pool: &PgPool,
    user: Uuid,
    source: OfferSource,
    offer: &Offer,
) -> Result<Uuid> {
    let mut tx = pool.begin().await?;
    // L'offre affichée est plus complète que le simple lien reçu par e-mail.
    sqlx::query!(
        "DELETE FROM offers WHERE owner_user_id = $1 AND source = 'email' AND url = $2",
        user,
        offer.url
    )
    .execute(&mut *tx)
    .await?;
    let (id, created) = upsert(&mut tx, source, Some(user), offer).await?;
    if !created {
        // Son contenu a pu changer : l'ancien résultat ne vaut plus, sauf s'il a été présenté.
        sqlx::query!(
            "DELETE FROM offer_matches m WHERE m.offer_id = $1 AND NOT EXISTS
               (SELECT 1 FROM daily_selection_items i WHERE i.match_id = m.id)",
            id
        )
        .execute(&mut *tx)
        .await?;
    }
    crate::matching::enqueue(&mut tx, user, &format!("offer-{id}")).await?;
    tx.commit().await?;
    Ok(id)
}

#[derive(Debug, Serialize)]
pub struct OfferSummary {
    pub source: String,
    pub url: String,
    pub title: String,
    pub company_name: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub first_seen_at: OffsetDateTime,
}

pub(crate) async fn private_summaries(pool: &PgPool, user: Uuid) -> Result<Vec<OfferSummary>> {
    Ok(sqlx::query_as!(
        OfferSummary,
        r#"SELECT source::text AS "source!", url, title, company_name, first_seen_at
           FROM offers WHERE owner_user_id = $1 ORDER BY id"#,
        user
    )
    .fetch_all(pool)
    .await?)
}
