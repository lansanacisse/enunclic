//! Import planifié des offres France Travail.

use std::collections::BTreeSet;

use enunclic_domain::offer::OfferSource;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    Result,
    france_travail::{FranceTravail, FranceTravailError, Search},
    matching, outbox,
    store::offers,
};

/// Offres vérifiées une par une à chaque passage, au plus.
const MAX_CHECKS: i64 = 500;

/// Programme un import si le dernier a commencé depuis plus de `every_minutes`.
pub async fn schedule(pool: &PgPool, every_minutes: u32) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let due = sqlx::query_scalar!(
        r#"SELECT NOT EXISTS (SELECT 1 FROM ingestion_runs WHERE source = 'france_travail'
             AND started_at > now() - make_interval(mins => $1)) AS "due!""#,
        i32::try_from(every_minutes).unwrap_or(i32::MAX)
    )
    .fetch_one(&mut *tx)
    .await?;
    let run = Uuid::now_v7();
    // La clé unique empêche deux imports simultanés, même avec plusieurs workers.
    if !due
        || !outbox::enqueue(
            &mut tx,
            None,
            outbox::TaskKind::ImportOffers,
            run,
            "import_offers",
        )
        .await?
    {
        return Ok(false);
    }
    sqlx::query!(
        "INSERT INTO ingestion_runs (id, source, status) VALUES ($1, 'france_travail', 'pending')",
        run
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Recherches utiles aux comptes actifs. Deux comptes au même besoin n'en font qu'une.
async fn searches(pool: &PgPool) -> Result<BTreeSet<Search>> {
    let rows = sqlx::query!(
        r#"SELECT title AS "title!", l.insee_code AS "insee_code?", l.radius_km AS "radius_km?"
           FROM users u
           JOIN search_criteria c ON c.user_id = u.id
           CROSS JOIN LATERAL unnest(c.job_titles) AS title
           LEFT JOIN search_locations l ON l.user_id = u.id
           WHERE u.email_verified_at IS NOT NULL AND NOT c.paused
             AND u.last_seen_at > now() - interval '60 days'"#
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| Search {
            keywords: row.title.trim().to_lowercase(),
            place: row.insee_code.zip(row.radius_km),
        })
        .collect())
}

/// Importe les offres, retire celles qui ont disparu, puis relance le matching des comptes actifs.
pub async fn run(pool: &PgPool, client: &FranceTravail, run: Uuid) -> Result<()> {
    let Some(started) = sqlx::query_scalar!(
        "UPDATE ingestion_runs SET status = 'running', error_code = NULL
         WHERE id = $1 AND status <> 'done' RETURNING started_at",
        run
    )
    .fetch_optional(pool)
    .await?
    else {
        return Ok(());
    };
    let (mut seen, mut new, mut skipped) = (0, 0, 0);
    for search in searches(pool).await? {
        let offers = match client.search(&search).await {
            Ok(offers) => offers,
            // Une recherche refusée, par exemple un lieu inconnu, ne bloque pas les autres.
            Err(FranceTravailError::Status(status @ 400..=499)) => {
                tracing::warn!(status, "recherche refusée par France Travail");
                skipped += 1;
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        let mut tx = pool.begin().await?;
        for offer in &offers {
            let (_, created) =
                offers::upsert(&mut tx, OfferSource::FranceTravail, None, offer).await?;
            seen += 1;
            new += i32::from(created);
        }
        tx.commit().await?;
    }

    // Une offre absente des résultats a pu simplement sortir des critères : on vérifie.
    let unseen = sqlx::query!(
        "SELECT id, source_offer_id FROM offers
         WHERE owner_user_id IS NULL AND last_seen_at < $1 ORDER BY last_seen_at LIMIT $2",
        started,
        MAX_CHECKS
    )
    .fetch_all(pool)
    .await?;
    let mut gone = 0;
    for offer in unseen {
        if client.still_exists(&offer.source_offer_id).await? {
            sqlx::query!(
                "UPDATE offers SET last_seen_at = now() WHERE id = $1",
                offer.id
            )
            .execute(pool)
            .await?;
        } else {
            sqlx::query!("DELETE FROM offers WHERE id = $1", offer.id)
                .execute(pool)
                .await?;
            gone += 1;
        }
    }

    let mut tx = pool.begin().await?;
    sqlx::query!(
        "UPDATE ingestion_runs SET status = 'done', finished_at = now(), offers_seen = $2,
           offers_new = $3, offers_gone = $4,
           error_code = CASE WHEN $5 > 0 THEN 'searches_refused' END
         WHERE id = $1",
        run,
        seen,
        new,
        gone,
        skipped
    )
    .execute(&mut *tx)
    .await?;
    matching::enqueue_active(&mut tx, run).await?;
    tx.commit().await?;
    tracing::info!(seen, new, gone, skipped, "offres importées");
    Ok(())
}

pub async fn mark_failed(pool: &PgPool, run: Uuid) -> Result<()> {
    sqlx::query!(
        "UPDATE ingestion_runs SET status = 'failed', finished_at = now(), error_code = 'abandoned'
         WHERE id = $1 AND status <> 'done'",
        run
    )
    .execute(pool)
    .await?;
    Ok(())
}
