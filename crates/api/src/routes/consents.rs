use axum::{Json, extract::State};
use enunclic_domain::consent::{ConsentPurpose, is_active};
use enunclic_infra::store;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::User,
    error::{ApiError, Body, Problem},
};

#[derive(Serialize, ToSchema)]
pub struct ConsentView {
    purpose: ConsentPurpose,
    /// Vrai seulement si l'accord porte sur le texte actuel.
    active: bool,
    /// Texte à présenter avant de demander l'accord.
    current_text_version: &'static str,
    #[serde(with = "time::serde::rfc3339::option")]
    decided_at: Option<OffsetDateTime>,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ConsentDecision {
    purpose: ConsentPurpose,
    granted: bool,
    /// Version du texte réellement affiché à l'utilisateur.
    text_version: String,
}

#[utoipa::path(get, path = "/consents", tag = "consents", security(("bearer" = [])),
    responses((status = 200, body = Vec<ConsentView>), (status = 401, body = Problem)))]
pub async fn get_consents(
    State(app): State<AppState>,
    user: User,
) -> Result<Json<Vec<ConsentView>>, ApiError> {
    let decisions = store::consents::latest(&app.pool, user.id).await?;
    Ok(Json(
        ConsentPurpose::ALL
            .into_iter()
            .map(|purpose| {
                let last = decisions.iter().find(|d| d.purpose == purpose.as_str());
                ConsentView {
                    purpose,
                    active: last.is_some_and(|d| is_active(purpose, d.granted, &d.text_version)),
                    current_text_version: purpose.current_text_version(),
                    decided_at: last.map(|d| d.created_at),
                }
            })
            .collect(),
    ))
}

/// Enregistre un accord ou un retrait. Un retrait est accepté quelle que soit la version du texte.
#[utoipa::path(put, path = "/consents", tag = "consents", security(("bearer" = [])),
    request_body = ConsentDecision,
    responses((status = 200, body = Vec<ConsentView>), (status = 409, body = Problem)))]
pub async fn put_consent(
    State(app): State<AppState>,
    user: User,
    Body(decision): Body<ConsentDecision>,
) -> Result<Json<Vec<ConsentView>>, ApiError> {
    let current = decision.purpose.current_text_version();
    if decision.granted && decision.text_version != current {
        return Err(ApiError::Conflict(
            "outdated_text",
            "Le texte a changé, il doit être présenté à nouveau".to_owned(),
        ));
    }
    store::consents::record(
        &app.pool,
        user.id,
        decision.purpose,
        decision.granted,
        current,
    )
    .await?;
    if let (ConsentPurpose::OpenaiProcessing, false, Some(chatgpt)) =
        (decision.purpose, decision.granted, &app.chatgpt)
    {
        chatgpt.disconnect(&app.pool, &user.key, user.id).await?;
    }
    get_consents(State(app), user).await
}
