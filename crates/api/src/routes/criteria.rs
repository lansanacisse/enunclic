use axum::{Json, extract::State};
use enunclic_domain::criteria::Criteria;
use enunclic_infra::store;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::User,
    error::{ApiError, Problem, Valid},
};

#[derive(Serialize, ToSchema)]
pub struct CriteriaView {
    version: i32,
    criteria: Criteria,
}

#[utoipa::path(get, path = "/criteria", tag = "criteria", security(("bearer" = [])),
    responses((status = 200, body = CriteriaView), (status = 401, body = Problem)))]
pub async fn get_criteria(
    State(app): State<AppState>,
    user: User,
) -> Result<Json<CriteriaView>, ApiError> {
    let (criteria, version) = store::criteria::get(&app.pool, &user.key, user.id).await?;
    Ok(Json(CriteriaView { version, criteria }))
}

/// Remplace l'ensemble des critères.
#[utoipa::path(put, path = "/criteria", tag = "criteria", security(("bearer" = [])),
    request_body = Criteria,
    responses((status = 200, body = CriteriaView), (status = 422, body = Problem)))]
pub async fn put_criteria(
    State(app): State<AppState>,
    user: User,
    Valid(criteria): Valid<Criteria>,
) -> Result<Json<CriteriaView>, ApiError> {
    store::criteria::replace(&app.pool, &user.key, user.id, &criteria).await?;
    get_criteria(State(app), user).await
}
