//! Réponses retenues pour les prochains formulaires.

use axum::{
    Json,
    extract::{Path, State, rejection::PathRejection},
    http::StatusCode,
};
use enunclic_infra::store::{self, answers::SavedAnswer};
use garde::Validate;
use serde::Deserialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::User,
    error::{ApiError, Problem, Valid},
};

#[utoipa::path(get, path = "/profile/answers", tag = "profile", security(("bearer" = [])),
    responses((status = 200, body = Vec<SavedAnswer>), (status = 401, body = Problem)))]
pub async fn list(
    State(app): State<AppState>,
    user: User,
) -> Result<Json<Vec<SavedAnswer>>, ApiError> {
    Ok(Json(
        store::answers::list(&app.pool, &user.key, user.id).await?,
    ))
}

#[derive(Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewSavedAnswer {
    #[garde(length(chars, min = 2, max = 500))]
    question: String,
    #[garde(length(chars, min = 1, max = 5_000))]
    answer: String,
}

/// Retient une réponse, à la place de l'ancienne. Refusé pour une question trop personnelle.
#[utoipa::path(post, path = "/profile/answers", tag = "profile", security(("bearer" = [])),
    request_body = NewSavedAnswer,
    responses((status = 204), (status = 422, body = Problem)))]
pub async fn save(
    State(app): State<AppState>,
    user: User,
    Valid(input): Valid<NewSavedAnswer>,
) -> Result<StatusCode, ApiError> {
    let saved =
        store::answers::save(&app.pool, &user.key, user.id, input.question, input.answer).await?;
    if saved {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::field(
            "question",
            "cette réponse est trop personnelle pour être conservée",
        ))
    }
}

#[utoipa::path(delete, path = "/profile/answers/{id}", tag = "profile", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 204), (status = 404, body = Problem)))]
pub async fn remove(
    State(app): State<AppState>,
    user: User,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<StatusCode, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::NotFound)?;
    if store::answers::remove(&app.pool, user.id, id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}
