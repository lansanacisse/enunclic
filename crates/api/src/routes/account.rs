use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use enunclic_infra::{export, store};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::User,
    error::{ApiError, Body, Problem},
};

#[derive(Serialize, ToSchema)]
pub struct ExportRequested {
    id: Uuid,
}

#[derive(Serialize, ToSchema)]
pub struct ExportView {
    /// `pending`, `running`, `done` ou `failed`.
    status: String,
    #[serde(with = "time::serde::rfc3339::option")]
    expires_at: Option<OffsetDateTime>,
    /// Présent quand le statut est `done`.
    #[schema(value_type = Option<Object>)]
    archive: Option<serde_json::Value>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteAccount {
    #[schema(value_type = String, format = Password)]
    password: SecretString,
}

#[utoipa::path(post, path = "/account/export", tag = "account", security(("bearer" = [])),
    responses((status = 202, body = ExportRequested), (status = 401, body = Problem)))]
pub async fn request_export(
    State(app): State<AppState>,
    user: User,
) -> Result<(StatusCode, Json<ExportRequested>), ApiError> {
    let id = export::request(&app.pool, user.id).await?;
    Ok((StatusCode::ACCEPTED, Json(ExportRequested { id })))
}

/// L'archive reste disponible 48 heures.
#[utoipa::path(get, path = "/account/export/{id}", tag = "account", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = ExportView), (status = 404, body = Problem)))]
pub async fn get_export(
    State(app): State<AppState>,
    user: User,
    id: Result<Path<Uuid>, axum::extract::rejection::PathRejection>,
) -> Result<Json<ExportView>, ApiError> {
    let Path(id) = id.map_err(|_| ApiError::NotFound)?;
    let state = export::state(&app.pool, &user.key, user.id, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let archive = state
        .archive
        .map(|bytes| serde_json::from_slice(&bytes))
        .transpose()
        .map_err(|_| ApiError::Internal(anyhow::anyhow!("archive illisible")))?;
    Ok(Json(ExportView {
        status: state.status,
        expires_at: state.expires_at,
        archive,
    }))
}

/// Suppression immédiate et définitive.
#[utoipa::path(delete, path = "/account", tag = "account", security(("bearer" = [])),
    request_body = DeleteAccount,
    responses((status = 204), (status = 403, body = Problem)))]
pub async fn delete_account(
    State(app): State<AppState>,
    user: User,
    Body(input): Body<DeleteAccount>,
) -> Result<StatusCode, ApiError> {
    let too_long = input.password.expose_secret().chars().count() > 128;
    let hash = store::account::password_hash(&app.pool, user.id).await?;
    if too_long || !app.hasher.verify(input.password, hash).await? {
        return Err(ApiError::Forbidden(
            "wrong_password",
            "Mot de passe incorrect",
        ));
    }
    if let Some(chatgpt) = &app.chatgpt {
        // La session ouverte chez OpenAI ne doit pas survivre au compte.
        chatgpt.disconnect(&app.pool, &user.key, user.id).await?;
    }
    store::account::delete(&app.pool, user.id).await?;
    tracing::info!("compte supprimé");
    Ok(StatusCode::NO_CONTENT)
}
