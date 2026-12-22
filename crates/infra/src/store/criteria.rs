use enunclic_domain::criteria::{ContractType, Criteria, Location, PrivateCriteria, RemoteMode};
use sqlx::PgPool;
use uuid::Uuid;

use crate::{
    InfraError, Result,
    crypto::{Slot, UserKey},
    matching,
};

fn slot(user: Uuid) -> Slot {
    Slot {
        user,
        column: "search_criteria.private",
        row: user,
    }
}

pub async fn get(pool: &PgPool, key: &UserKey, user: Uuid) -> Result<(Criteria, i32)> {
    // Une seule vue des deux tables, même si une modification arrive entre les lectures.
    let mut tx = pool.begin().await?;
    sqlx::query!("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await?;
    let row = sqlx::query!(
        r#"SELECT job_titles, contract_types::text[] AS "contract_types!",
                  remote_modes::text[] AS "remote_modes!", excluded_sectors, private_enc, paused, version
           FROM search_criteria WHERE user_id = $1"#,
        user
    )
    .fetch_one(&mut *tx)
    .await?;
    let locations = sqlx::query_as!(
        Location,
        "SELECT insee_code, label, lat, lon, radius_km FROM search_locations
         WHERE user_id = $1 ORDER BY id",
        user
    )
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;

    let private = match row.private_enc {
        Some(sealed) => key.open_json(slot(user), &sealed)?,
        None => PrivateCriteria::default(),
    };
    let criteria = Criteria {
        job_titles: row.job_titles,
        contract_types: parse_all(&row.contract_types, ContractType::parse)?,
        remote_modes: parse_all(&row.remote_modes, RemoteMode::parse)?,
        excluded_sectors: row.excluded_sectors,
        locations,
        paused: row.paused,
        private,
    };
    Ok((criteria, row.version))
}

fn parse_all<T>(raw: &[String], parse: impl Fn(&str) -> Option<T>) -> Result<Vec<T>> {
    raw.iter()
        .map(|value| parse(value).ok_or(InfraError::Corrupt("critère inconnu")))
        .collect()
}

pub async fn replace(pool: &PgPool, key: &UserKey, user: Uuid, criteria: &Criteria) -> Result<()> {
    let contracts: Vec<String> = criteria
        .contract_types
        .iter()
        .map(|c| c.as_str().to_owned())
        .collect();
    let remotes: Vec<String> = criteria
        .remote_modes
        .iter()
        .map(|r| r.as_str().to_owned())
        .collect();
    let mut tx = pool.begin().await?;
    sqlx::query!(
        "UPDATE search_criteria
         SET job_titles = $2, contract_types = $3::text[]::contract_type[],
             remote_modes = $4::text[]::remote_mode[], excluded_sectors = $5,
             private_enc = $6, paused = $7, version = version + 1, updated_at = now()
         WHERE user_id = $1",
        user,
        &criteria.job_titles,
        &contracts,
        &remotes,
        &criteria.excluded_sectors,
        key.seal_json(slot(user), &criteria.private)?,
        criteria.paused
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query!("DELETE FROM search_locations WHERE user_id = $1", user)
        .execute(&mut *tx)
        .await?;
    for location in &criteria.locations {
        sqlx::query!(
            "INSERT INTO search_locations (id, user_id, insee_code, label, lat, lon, radius_km)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
            Uuid::now_v7(),
            user,
            location.insee_code,
            location.label,
            location.lat,
            location.lon,
            location.radius_km
        )
        .execute(&mut *tx)
        .await?;
    }
    // La version fait partie de la clé : un changement pendant un calcul en déclenche un autre.
    let version = sqlx::query_scalar!(
        "SELECT version FROM search_criteria WHERE user_id = $1",
        user
    )
    .fetch_one(&mut *tx)
    .await?;
    matching::enqueue(&mut tx, user, &format!("criteria-{version}")).await?;
    tx.commit().await?;
    Ok(())
}
