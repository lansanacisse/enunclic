use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use enunclic_domain::profile::{FactContent, Identity, IdentityPatch};
use enunclic_infra::{
    crypto::sha256,
    store::{
        self,
        facts::{Fact, FactChange, FactOutcome, NewFact},
    },
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::User,
    error::{ApiError, Body, Problem, Valid},
};

#[derive(Serialize, ToSchema)]
pub struct ProfileView {
    version: i32,
    identity: Identity,
    facts: Vec<FactView>,
}

#[derive(Serialize, ToSchema)]
pub struct FactView {
    id: Uuid,
    parent_id: Option<Uuid>,
    position: i32,
    #[serde(with = "time::serde::rfc3339::option")]
    confirmed_at: Option<OffsetDateTime>,
    content: FactContent,
}

impl From<Fact> for FactView {
    fn from(fact: Fact) -> Self {
        Self {
            id: fact.id,
            parent_id: fact.parent_id,
            position: fact.position,
            confirmed_at: fact.confirmed_at,
            content: fact.content,
        }
    }
}

#[derive(Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FactInput {
    /// Expérience à laquelle se rattache un résultat.
    #[garde(skip)]
    parent_id: Option<Uuid>,
    #[serde(default)]
    #[garde(range(min = 0, max = 10_000))]
    position: i32,
    #[garde(dive)]
    content: FactContent,
}

#[derive(Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FactPatch {
    #[garde(range(min = 0, max = 10_000))]
    position: Option<i32>,
    #[garde(dive)]
    content: Option<FactContent>,
    /// Confirme un fait extrait d'un CV sans le modifier.
    #[serde(default)]
    #[garde(skip)]
    confirm: bool,
}

async fn view(app: &AppState, user: &User) -> Result<Json<ProfileView>, ApiError> {
    let (identity, version) = store::profile::identity(&app.pool, &user.key, user.id).await?;
    let facts = store::facts::list(&app.pool, &user.key, user.id).await?;
    Ok(Json(ProfileView {
        version,
        identity,
        facts: facts.into_iter().map(Into::into).collect(),
    }))
}

#[utoipa::path(get, path = "/profile", tag = "profile", security(("bearer" = [])),
    responses((status = 200, body = ProfileView), (status = 401, body = Problem)))]
pub async fn get_profile(
    State(app): State<AppState>,
    user: User,
) -> Result<Json<ProfileView>, ApiError> {
    view(&app, &user).await
}

/// Modifie l'identité. Un champ absent reste inchangé, un champ à `null` est effacé.
#[utoipa::path(patch, path = "/profile", tag = "profile", security(("bearer" = [])),
    request_body = IdentityPatch,
    responses((status = 200, body = ProfileView), (status = 422, body = Problem)))]
pub async fn patch_profile(
    State(app): State<AppState>,
    user: User,
    Body(patch): Body<IdentityPatch>,
) -> Result<Json<ProfileView>, ApiError> {
    store::profile::update_identity(&app.pool, &user.key, user.id, |current| {
        let next = current.patched(patch);
        next.validate().map(|()| next)
    })
    .await??;
    view(&app, &user).await
}

/// Avec un en-tête `Idempotency-Key`, renvoyer la même demande ne crée pas de doublon.
#[utoipa::path(post, path = "/profile/facts", tag = "profile", security(("bearer" = [])),
    request_body = FactInput,
    params(("Idempotency-Key" = Option<String>, Header, description = "Identifiant unique de la demande")),
    responses((status = 201, body = FactView), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 422, body = Problem)))]
pub async fn add_fact(
    State(app): State<AppState>,
    user: User,
    headers: HeaderMap,
    Valid(input): Valid<FactInput>,
) -> Result<(StatusCode, Json<FactView>), ApiError> {
    let new = NewFact {
        id: idempotent_id(&headers, user.id)?,
        parent_id: input.parent_id,
        position: input.position,
        content: input.content,
    };
    let outcome = store::facts::add(&app.pool, &user.key, user.id, new).await?;
    Ok((StatusCode::CREATED, saved(outcome)?))
}

#[utoipa::path(patch, path = "/profile/facts/{id}", tag = "profile", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = FactPatch,
    responses((status = 200, body = FactView), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 422, body = Problem)))]
pub async fn change_fact(
    State(app): State<AppState>,
    user: User,
    id: Result<Path<Uuid>, axum::extract::rejection::PathRejection>,
    Valid(patch): Valid<FactPatch>,
) -> Result<Json<FactView>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::NotFound)?;
    let change = FactChange {
        position: patch.position,
        content: patch.content,
        confirm: patch.confirm,
    };
    saved(store::facts::change(&app.pool, &user.key, user.id, id, change).await?)
}

/// Supprime un fait et les résultats qui s'y rattachent.
#[utoipa::path(delete, path = "/profile/facts/{id}", tag = "profile", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 204), (status = 404, body = Problem)))]
pub async fn remove_fact(
    State(app): State<AppState>,
    user: User,
    id: Result<Path<Uuid>, axum::extract::rejection::PathRejection>,
) -> Result<StatusCode, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::NotFound)?;
    if store::facts::remove(&app.pool, user.id, id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

fn saved(outcome: FactOutcome) -> Result<Json<FactView>, ApiError> {
    match outcome {
        FactOutcome::Saved(fact) => Ok(Json(fact.into())),
        FactOutcome::NotFound => Err(ApiError::NotFound),
        FactOutcome::TooMany => Err(ApiError::Conflict(
            "too_many_facts",
            "Le profil a atteint 300 faits".to_owned(),
        )),
        FactOutcome::BadParent(error) => Err(ApiError::field("parent_id", error)),
        FactOutcome::KindChanged => Err(ApiError::Conflict(
            "kind_changed",
            "Le type d'un fait ne peut pas changer".to_owned(),
        )),
    }
}

/// Dérive l'identifiant de la clé du client : la même demande vise toujours la même ligne.
fn idempotent_id(headers: &HeaderMap, user: Uuid) -> Result<Uuid, ApiError> {
    let Some(key) = headers.get("idempotency-key") else {
        return Ok(Uuid::now_v7());
    };
    let key = key.as_bytes();
    if !(8..=100).contains(&key.len()) {
        return Err(ApiError::BadRequest(
            "invalid_idempotency_key",
            "Idempotency-Key doit faire entre 8 et 100 caractères",
        ));
    }
    let digest = sha256(&[b"fact", user.as_bytes(), key]);
    let mut bytes = [0u8; 16];
    bytes
        .iter_mut()
        .zip(digest)
        .for_each(|(to, from)| *to = from);
    Ok(Uuid::new_v8(bytes))
}
