use enunclic_domain::profile::{FactContent, FactLinkError, MAX_FACTS};
use serde::Serialize;
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use super::profile::{bump, lock};
use crate::{
    Result,
    crypto::{CryptoError, Slot, UserKey},
};

#[derive(Debug, Clone, Serialize)]
pub struct Fact {
    pub id: Uuid,
    pub parent_id: Option<Uuid>,
    pub position: i32,
    /// Absent tant que l'utilisateur n'a pas relu un fait extrait d'un CV.
    #[serde(with = "time::serde::rfc3339::option")]
    pub confirmed_at: Option<OffsetDateTime>,
    pub content: FactContent,
}

#[derive(Debug)]
pub enum FactOutcome {
    Saved(Fact),
    NotFound,
    TooMany,
    BadParent(FactLinkError),
    /// Le type d'un fait ne change pas : il faut le supprimer et en créer un autre.
    KindChanged,
}

pub struct NewFact {
    pub id: Uuid,
    pub parent_id: Option<Uuid>,
    pub position: i32,
    pub content: FactContent,
}

pub struct FactChange {
    pub position: Option<i32>,
    pub content: Option<FactContent>,
    pub confirm: bool,
}

struct Row {
    id: Uuid,
    parent_id: Option<Uuid>,
    position: i32,
    confirmed_at: Option<OffsetDateTime>,
    content_enc: Vec<u8>,
}

fn slot(user: Uuid, fact: Uuid) -> Slot {
    Slot {
        user,
        column: "profile_facts.content",
        row: fact,
    }
}

fn decode(key: &UserKey, user: Uuid, row: Row) -> std::result::Result<Fact, CryptoError> {
    Ok(Fact {
        content: key.open_json(slot(user, row.id), &row.content_enc)?,
        id: row.id,
        parent_id: row.parent_id,
        position: row.position,
        confirmed_at: row.confirmed_at,
    })
}

pub async fn list(pool: &PgPool, key: &UserKey, user: Uuid) -> Result<Vec<Fact>> {
    let mut conn = pool.acquire().await?;
    list_in(&mut conn, key, user).await
}

pub(crate) async fn list_in(
    conn: &mut PgConnection,
    key: &UserKey,
    user: Uuid,
) -> Result<Vec<Fact>> {
    let rows = sqlx::query_as!(
        Row,
        "SELECT id, parent_id, position, confirmed_at, content_enc
         FROM profile_facts WHERE user_id = $1 ORDER BY kind, position, id",
        user
    )
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| decode(key, user, row))
        .collect::<std::result::Result<_, _>>()?)
}

/// Ajoute un fait lu dans un CV, à confirmer par l'utilisateur.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn insert_extracted(
    tx: &mut PgConnection,
    key: &UserKey,
    user: Uuid,
    import: Uuid,
    id: Uuid,
    parent: Option<Uuid>,
    position: i32,
    content: &FactContent,
) -> Result<()> {
    sqlx::query!(
        "INSERT INTO profile_facts (id, user_id, parent_id, cv_import_id, kind, content_enc, position)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
        id,
        user,
        parent,
        import,
        content.kind(),
        key.seal_json(slot(user, id), content)?,
        position
    )
    .execute(&mut *tx)
    .await?;
    Ok(())
}

async fn find(tx: &mut PgConnection, key: &UserKey, user: Uuid, id: Uuid) -> Result<Option<Fact>> {
    let row = sqlx::query_as!(
        Row,
        "SELECT id, parent_id, position, confirmed_at, content_enc
         FROM profile_facts WHERE user_id = $1 AND id = $2",
        user,
        id
    )
    .fetch_optional(&mut *tx)
    .await?;
    Ok(row.map(|row| decode(key, user, row)).transpose()?)
}

/// Ajoute un fait saisi par l'utilisateur, donc déjà confirmé.
/// Rejouer la même création renvoie le fait existant.
pub async fn add(pool: &PgPool, key: &UserKey, user: Uuid, new: NewFact) -> Result<FactOutcome> {
    let mut tx = pool.begin().await?;
    lock(&mut tx, user).await?;
    if let Some(existing) = find(&mut tx, key, user, new.id).await? {
        return Ok(FactOutcome::Saved(existing));
    }
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM profile_facts WHERE user_id = $1"#,
        user
    )
    .fetch_one(&mut *tx)
    .await?;
    if count >= MAX_FACTS {
        return Ok(FactOutcome::TooMany);
    }
    let parent_kind = match new.parent_id {
        None => None,
        Some(parent) => {
            let kind = sqlx::query_scalar!(
                "SELECT kind FROM profile_facts WHERE user_id = $1 AND id = $2",
                user,
                parent
            )
            .fetch_optional(&mut *tx)
            .await?;
            match kind {
                Some(kind) => Some(kind),
                None => return Ok(FactOutcome::NotFound),
            }
        }
    };
    if let Err(error) = new.content.check_parent(parent_kind.as_deref()) {
        return Ok(FactOutcome::BadParent(error));
    }
    sqlx::query!(
        "INSERT INTO profile_facts (id, user_id, parent_id, kind, content_enc, position, confirmed_at)
         VALUES ($1, $2, $3, $4, $5, $6, now())",
        new.id,
        user,
        new.parent_id,
        new.content.kind(),
        key.seal_json(slot(user, new.id), &new.content)?,
        new.position
    )
    .execute(&mut *tx)
    .await?;
    finish(tx, key, user, new.id).await
}

pub async fn change(
    pool: &PgPool,
    key: &UserKey,
    user: Uuid,
    id: Uuid,
    change: FactChange,
) -> Result<FactOutcome> {
    let mut tx = pool.begin().await?;
    lock(&mut tx, user).await?;
    let Some(current) = find(&mut tx, key, user, id).await? else {
        return Ok(FactOutcome::NotFound);
    };
    // Corriger un fait revient à le confirmer.
    let confirm = change.confirm || change.content.is_some();
    let content = change.content.unwrap_or_else(|| current.content.clone());
    if content.kind() != current.content.kind() {
        return Ok(FactOutcome::KindChanged);
    }
    sqlx::query!(
        "UPDATE profile_facts
         SET content_enc = $3, position = $4,
             confirmed_at = CASE WHEN $5 THEN COALESCE(confirmed_at, now()) ELSE confirmed_at END
         WHERE user_id = $1 AND id = $2",
        user,
        id,
        key.seal_json(slot(user, id), &content)?,
        change.position.unwrap_or(current.position),
        confirm
    )
    .execute(&mut *tx)
    .await?;
    finish(tx, key, user, id).await
}

async fn finish(
    mut tx: sqlx::Transaction<'_, sqlx::Postgres>,
    key: &UserKey,
    user: Uuid,
    id: Uuid,
) -> Result<FactOutcome> {
    bump(&mut tx, user).await?;
    let saved = find(&mut tx, key, user, id).await?;
    tx.commit().await?;
    Ok(saved.map_or(FactOutcome::NotFound, FactOutcome::Saved))
}

/// Supprime un fait et les résultats qui lui sont rattachés.
pub async fn remove(pool: &PgPool, user: Uuid, id: Uuid) -> Result<bool> {
    let mut tx = pool.begin().await?;
    let done = sqlx::query!(
        "DELETE FROM profile_facts WHERE user_id = $1 AND id = $2",
        user,
        id
    )
    .execute(&mut *tx)
    .await?;
    if done.rows_affected() == 0 {
        return Ok(false);
    }
    bump(&mut tx, user).await?;
    tx.commit().await?;
    Ok(true)
}
