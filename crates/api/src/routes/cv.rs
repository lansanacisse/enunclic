use axum::{
    Json,
    body::Bytes,
    extract::{Path, State, rejection::PathRejection},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use enunclic_domain::consent::ConsentPurpose;
use enunclic_infra::{cv, store};
use serde::Serialize;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use super::profile::FactView;
use crate::{
    AppState,
    auth::User,
    error::{ApiError, Problem},
};

#[derive(Serialize, ToSchema)]
pub struct ImportStarted {
    id: Uuid,
}

#[derive(Serialize, ToSchema)]
pub struct ImportView {
    /// `pending`, `running`, `done` ou `failed`.
    status: String,
    /// Par exemple `no_text_in_pdf` pour un CV scanné, ou `unreadable_pdf`.
    error_code: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    created_at: OffsetDateTime,
    /// Faits lus dans le CV, à relire. Ils ne servent à rien tant qu'ils ne sont pas confirmés.
    to_confirm: Vec<FactView>,
}

/// Importe un CV. Le corps de la requête est le fichier PDF, 5 Mo au plus.
#[utoipa::path(post, path = "/profile/cv", tag = "profile", security(("bearer" = [])),
    request_body(content = Vec<u8>, content_type = "application/pdf"),
    responses((status = 202, body = ImportStarted), (status = 400, body = Problem),
        (status = 403, body = Problem)))]
pub async fn import_cv(
    State(app): State<AppState>,
    user: User,
    headers: HeaderMap,
    pdf: Bytes,
) -> Result<(StatusCode, Json<ImportStarted>), ApiError> {
    if !store::consents::has(&app.pool, user.id, ConsentPurpose::AiProcessing).await? {
        return Err(ApiError::consent_required());
    }
    let declared = headers
        .get(header::CONTENT_TYPE)
        .is_some_and(|t| t == "application/pdf");
    if !declared || !pdf.starts_with(b"%PDF-") {
        return Err(ApiError::BadRequest(
            "not_a_pdf",
            "Le fichier doit être un PDF",
        ));
    }
    let id = cv::request(&app.pool, &user.key, user.id, &pdf).await?;
    Ok((StatusCode::ACCEPTED, Json(ImportStarted { id })))
}

#[utoipa::path(get, path = "/profile/cv/{id}", tag = "profile", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = ImportView), (status = 404, body = Problem)))]
pub async fn get_import(
    State(app): State<AppState>,
    user: User,
    id: Result<Path<Uuid>, PathRejection>,
) -> Result<Json<ImportView>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::NotFound)?;
    let state = cv::state(&app.pool, &user.key, user.id, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(Json(ImportView {
        status: state.status,
        error_code: state.error_code,
        created_at: state.created_at,
        to_confirm: state.to_confirm.into_iter().map(Into::into).collect(),
    }))
}

/// Dernier CV importé, à joindre au formulaire. L'extension le garde en mémoire, jamais sur disque.
#[utoipa::path(get, path = "/profile/cv/current/file", tag = "profile", security(("bearer" = [])),
    responses((status = 200, content_type = "application/pdf", body = Vec<u8>),
        (status = 404, body = Problem)))]
pub async fn get_file(State(app): State<AppState>, user: User) -> Result<Response, ApiError> {
    let pdf = cv::current_pdf(&app.pool, &user.key, user.id)
        .await?
        .ok_or(ApiError::NotFound)?;
    Ok(([(header::CONTENT_TYPE, "application/pdf")], pdf.to_vec()).into_response())
}
