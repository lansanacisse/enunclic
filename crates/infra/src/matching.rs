//! Applique les règles éliminatoires aux offres qu'un compte n'a pas encore examinées.

use std::collections::HashSet;

use enunclic_domain::{
    criteria::{ContractType, RemoteMode},
    matching::{Rule, ToCheck, Verdict, evaluate},
    offer::{Offer, Salary},
};
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    Result,
    crypto::{Keyring, Slot, UserKey},
    outbox::{self, TaskKind},
    selection::Reason,
    store,
};

const BATCH: i64 = 500;

/// Contenu chiffré de `offer_matches.reasons_enc`.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Reasons {
    pub to_check: Vec<ToCheck>,
    #[serde(default)]
    pub reasons: Vec<Reason>,
}

pub(crate) fn slot(user: Uuid, id: Uuid) -> Slot {
    Slot {
        user,
        column: "offer_matches.reasons",
        row: id,
    }
}

/// `cause` distingue les demandes : deux causes différentes ne se remplacent pas.
pub(crate) async fn enqueue(tx: &mut PgConnection, user: Uuid, cause: &str) -> Result<()> {
    let key = format!("match_offers:{user}:{cause}");
    outbox::enqueue(tx, Some(user), TaskKind::MatchOffers, user, &key).await?;
    Ok(())
}

pub(crate) async fn enqueue_active(tx: &mut PgConnection, run: Uuid) -> Result<()> {
    let users = sqlx::query_scalar!(
        "SELECT u.id FROM users u JOIN search_criteria c ON c.user_id = u.id
         WHERE u.email_verified_at IS NOT NULL AND NOT c.paused
           AND u.last_seen_at > now() - interval '60 days'"
    )
    .fetch_all(&mut *tx)
    .await?;
    for user in users {
        enqueue(tx, user, &format!("import-{run}")).await?;
    }
    Ok(())
}

/// Sans effet si le compte a été supprimé ou si toutes les offres sont déjà examinées.
pub async fn run(pool: &PgPool, keyring: &Keyring, user: Uuid) -> Result<()> {
    let Some(key) = store::user_key(pool, keyring, user).await? else {
        return Ok(());
    };
    let (criteria, criteria_version) = store::criteria::get(pool, &key, user).await?;
    let (_, profile_version) = store::profile::identity(pool, &key, user).await?;
    if criteria.paused {
        return Ok(());
    }
    // Les résultats d'anciens critères ne servent plus, sauf s'ils ont été présentés.
    sqlx::query!(
        "DELETE FROM offer_matches m WHERE user_id = $1 AND criteria_version < $2 AND NOT EXISTS
           (SELECT 1 FROM daily_selection_items i WHERE i.match_id = m.id)",
        user,
        criteria_version
    )
    .execute(pool)
    .await?;
    let mut kept_prints: HashSet<Vec<u8>> = sqlx::query_scalar!(
        "SELECT o.fingerprint FROM offer_matches m JOIN offers o ON o.id = m.offer_id
         WHERE m.user_id = $1 AND m.criteria_version = $2 AND m.rejected_by IS NULL",
        user,
        criteria_version
    )
    .fetch_all(pool)
    .await?
    .into_iter()
    .collect();

    let (mut kept, mut rejected) = (0u32, 0u32);
    let mut after = Uuid::nil();
    loop {
        let rows = sqlx::query!(
            r#"SELECT id, source_offer_id, url, title, company_name, sector_code,
                 contract_type::text AS contract_type, remote_mode::text AS remote_mode,
                 salary_min_eur, salary_max_eur, insee_code, location_label, lat, lon, description,
                 published_at, source_updated_at, fingerprint
               FROM offers o
               WHERE o.id > $3 AND (o.owner_user_id IS NULL OR o.owner_user_id = $1)
                 AND NOT EXISTS (SELECT 1 FROM offer_matches m WHERE m.offer_id = o.id
                   AND m.user_id = $1 AND m.criteria_version = $2)
               ORDER BY o.id LIMIT $4"#,
            user,
            criteria_version,
            after,
            BATCH
        )
        .fetch_all(pool)
        .await?;
        let Some(last) = rows.last() else { break };
        after = last.id;
        let mut tx = pool.begin().await?;
        for row in rows {
            let offer = Offer {
                source_offer_id: row.source_offer_id,
                url: row.url,
                title: row.title,
                company_name: row.company_name,
                sector_code: row.sector_code,
                contract_type: row.contract_type.as_deref().and_then(ContractType::parse),
                remote_mode: row.remote_mode.as_deref().and_then(RemoteMode::parse),
                salary: Salary {
                    min: row.salary_min_eur,
                    max: row.salary_max_eur,
                },
                insee_code: row.insee_code,
                location_label: row.location_label,
                coordinates: row.lat.zip(row.lon),
                description: row.description,
                published_at: row.published_at,
                source_updated_at: row.source_updated_at,
            };
            let mut verdict = evaluate(&offer, &criteria);
            if matches!(verdict, Verdict::Kept { .. }) && !kept_prints.insert(row.fingerprint) {
                verdict = Verdict::Rejected(Rule::Duplicate);
            }
            let id = Uuid::now_v7();
            let (rule, reasons) = match verdict {
                Verdict::Rejected(rule) => {
                    rejected += 1;
                    (Some(rule.as_str()), None)
                }
                Verdict::Kept { to_check } => {
                    kept += 1;
                    (
                        None,
                        Some(key.seal_json(
                            slot(user, id),
                            &Reasons {
                                to_check,
                                reasons: Vec::new(),
                            },
                        )?),
                    )
                }
            };
            // L'offre a pu être retirée entre-temps, d'où le SELECT.
            sqlx::query!(
                "INSERT INTO offer_matches (id, user_id, offer_id, criteria_version,
                   profile_version, rejected_by, reasons_enc)
                 SELECT $1, $2, id, $4, $5, $6, $7 FROM offers WHERE id = $3 FOR KEY SHARE
                 ON CONFLICT DO NOTHING",
                id,
                user,
                row.id,
                criteria_version,
                profile_version,
                rule,
                reasons
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
    }
    tracing::info!(kept, rejected, "offres examinées");
    Ok(())
}

/// Résultat du matching pour une offre, tel qu'il figure dans l'export.
#[derive(Debug, Serialize)]
pub struct MatchSummary {
    pub title: String,
    pub url: String,
    pub rejected_by: Option<String>,
    pub to_check: Vec<ToCheck>,
    pub score: Option<i16>,
    pub reasons: Vec<Reason>,
    #[serde(with = "time::serde::rfc3339")]
    pub examined_at: OffsetDateTime,
}

pub async fn summaries(pool: &PgPool, key: &UserKey, user: Uuid) -> Result<Vec<MatchSummary>> {
    let rows = sqlx::query!(
        "SELECT m.id, o.title, o.url, m.rejected_by, m.reasons_enc, m.score, m.created_at
         FROM offer_matches m JOIN offers o ON o.id = m.offer_id
         WHERE m.user_id = $1 ORDER BY m.id",
        user
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(|row| {
            let reasons: Reasons = match row.reasons_enc {
                Some(sealed) => key.open_json(slot(user, row.id), &sealed)?,
                None => Reasons::default(),
            };
            Ok(MatchSummary {
                title: row.title,
                url: row.url,
                rejected_by: row.rejected_by,
                to_check: reasons.to_check,
                score: row.score,
                reasons: reasons.reasons,
                examined_at: row.created_at,
            })
        })
        .collect()
}
