//! Choix de l'IA : celle d'Enunclic, ou le compte ChatGPT de l'utilisateur.

use axum::{
    Json,
    extract::{Query, State, rejection::QueryRejection},
    http::StatusCode,
    response::{Html, IntoResponse, Response},
};
use enunclic_domain::consent::ConsentPurpose;
use enunclic_infra::{
    chatgpt::{Callback, ChatGpt, ChatGptStatus, ConnectError},
    store,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::User,
    error::{ApiError, Body, Problem},
};

#[derive(Serialize, ToSchema)]
pub struct AiView {
    /// Faux si cette installation ne propose pas la connexion à ChatGPT.
    chatgpt_available: bool,
    /// Absent si aucun compte n'est connecté : l'IA d'Enunclic est utilisée.
    chatgpt: Option<ChatGptStatus>,
}

#[derive(Serialize, ToSchema)]
pub struct Connection {
    /// Page de connexion d'OpenAI, à ouvrir dans un onglet.
    url: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelChoice {
    model: String,
}

#[derive(Serialize, ToSchema)]
pub struct Disconnection {
    /// Faux si OpenAI n'a pas confirmé : l'utilisateur peut retirer l'accès depuis ChatGPT.
    confirmed: bool,
}

fn chatgpt(app: &AppState) -> Result<&ChatGpt, ApiError> {
    app.chatgpt.as_ref().ok_or(ApiError::NotFound)
}

#[utoipa::path(get, path = "/ai", tag = "ai", security(("bearer" = [])),
    responses((status = 200, body = AiView), (status = 401, body = Problem)))]
pub async fn get(State(app): State<AppState>, user: User) -> Result<Json<AiView>, ApiError> {
    Ok(Json(AiView {
        chatgpt_available: app.chatgpt.is_some(),
        chatgpt: match &app.chatgpt {
            Some(chatgpt) => chatgpt.status(&app.pool, &user.key, user.id).await?,
            None => None,
        },
    }))
}

/// Commence une connexion. L'utilisateur s'identifie ensuite chez OpenAI, jamais ici.
#[utoipa::path(post, path = "/ai/chatgpt/connect", tag = "ai", security(("bearer" = [])),
    responses((status = 200, body = Connection), (status = 403, body = Problem),
        (status = 404, body = Problem)))]
pub async fn connect(
    State(app): State<AppState>,
    user: User,
) -> Result<Json<Connection>, ApiError> {
    let chatgpt = chatgpt(&app)?;
    if !store::consents::has(&app.pool, user.id, ConsentPurpose::OpenaiProcessing).await? {
        return Err(ApiError::consent_required());
    }
    Ok(Json(Connection {
        url: chatgpt.start(&app.pool, &user.key, user.id).await?,
    }))
}

#[utoipa::path(put, path = "/ai/chatgpt", tag = "ai", security(("bearer" = [])),
    request_body = ModelChoice,
    responses((status = 200, body = AiView), (status = 422, body = Problem)))]
pub async fn choose(
    State(app): State<AppState>,
    user: User,
    Body(input): Body<ModelChoice>,
) -> Result<Json<AiView>, ApiError> {
    let done = chatgpt(&app)?
        .choose(&app.pool, &user.key, user.id, &input.model)
        .await?;
    if !done {
        return Err(ApiError::field(
            "model",
            "ce modèle n'est pas proposé à votre compte",
        ));
    }
    get(State(app), user).await
}

#[utoipa::path(delete, path = "/ai/chatgpt", tag = "ai", security(("bearer" = [])),
    responses((status = 200, body = Disconnection), (status = 404, body = Problem)))]
pub async fn disconnect(
    State(app): State<AppState>,
    user: User,
) -> Result<Json<Disconnection>, ApiError> {
    let confirmed = chatgpt(&app)?
        .disconnect(&app.pool, &user.key, user.id)
        .await?;
    Ok(Json(Disconnection { confirmed }))
}

/// Retour d'OpenAI dans le navigateur. Aucune valeur reçue n'est réaffichée.
pub async fn callback(
    State(app): State<AppState>,
    query: Result<Query<Callback>, QueryRejection>,
) -> Result<Response, ApiError> {
    let chatgpt = chatgpt(&app)?;
    let Ok(Query(back)) = query else {
        return Ok(page(Err(ConnectError::Rejected("adresse"))));
    };
    let outcome = chatgpt.finish(&app.pool, &app.keyring, back).await?;
    if let Err(error) = &outcome {
        tracing::warn!(%error, "connexion à ChatGPT refusée");
    }
    Ok(page(outcome))
}

fn page(outcome: Result<(), ConnectError>) -> Response {
    let (status, title, text) = match outcome {
        Ok(()) => (
            StatusCode::OK,
            "Votre compte ChatGPT est connecté",
            "Vous pouvez fermer cet onglet et revenir à Enunclic.",
        ),
        Err(ConnectError::Expired) => (
            StatusCode::BAD_REQUEST,
            "Cette connexion a expiré",
            "Revenez à Enunclic et recommencez.",
        ),
        Err(ConnectError::Denied) => (
            StatusCode::OK,
            "Connexion annulée",
            "Rien n'a changé. Vous pouvez fermer cet onglet.",
        ),
        Err(ConnectError::NoPlan) => (
            StatusCode::OK,
            "Votre forfait ne permet pas cette connexion",
            "OpenAI la réserve aux abonnés Plus et Pro qui autorisent l'usage de leur forfait. \
             Enunclic continue avec son IA habituelle.",
        ),
        Err(ConnectError::Rejected(_) | ConnectError::Network) => (
            StatusCode::BAD_GATEWAY,
            "La connexion n'a pas abouti",
            "Revenez à Enunclic et réessayez dans quelques minutes.",
        ),
    };
    let html = format!(
        "<!doctype html><html lang=\"fr\"><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\"><title>{title}</title>\
         <h1>{title}</h1><p>{text}</p></html>"
    );
    (status, Html(html)).into_response()
}
