use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode, header},
};
use enunclic_domain::consent::ConsentPurpose;
use enunclic_infra::{alerts, crypto::sha256, store};
use secrecy::ExposeSecret;
use serde::Serialize;
use time::OffsetDateTime;
use utoipa::ToSchema;

use crate::{
    AppState,
    auth::User,
    error::{ApiError, Problem},
};

#[derive(Serialize, ToSchema)]
pub struct InboundAlias {
    /// Adresse vers laquelle transférer ses alertes. Absente tant qu'elle n'est pas créée.
    address: Option<String>,
    /// Code reçu de Gmail pour activer un transfert automatique.
    forwarding_code: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    created_at: Option<OffsetDateTime>,
}

#[utoipa::path(get, path = "/inbound-alias", tag = "alerts", security(("bearer" = [])),
    responses((status = 200, body = InboundAlias), (status = 401, body = Problem)))]
pub async fn get_alias(
    State(app): State<AppState>,
    user: User,
) -> Result<Json<InboundAlias>, ApiError> {
    let alias = store::inbound::alias(&app.pool, &user.key, user.id).await?;
    Ok(Json(match alias {
        Some(alias) => InboundAlias {
            address: Some(alias.address),
            forwarding_code: alias.forwarding_code,
            created_at: Some(alias.created_at),
        },
        None => InboundAlias {
            address: None,
            forwarding_code: None,
            created_at: None,
        },
    }))
}

/// Crée une adresse de réception, ou la remplace.
#[utoipa::path(post, path = "/inbound-alias", tag = "alerts", security(("bearer" = [])),
    responses((status = 201, body = InboundAlias), (status = 403, body = Problem)))]
pub async fn create_alias(
    State(app): State<AppState>,
    user: User,
) -> Result<(StatusCode, Json<InboundAlias>), ApiError> {
    if !store::consents::has(&app.pool, user.id, ConsentPurpose::EmailAlerts).await? {
        return Err(ApiError::consent_required());
    }
    let (pool, domain) = (&app.pool, &app.inbound_domain);
    store::inbound::create_alias(pool, &app.keyring, &user.key, user.id, domain).await?;
    Ok((StatusCode::CREATED, get_alias(State(app), user).await?))
}

/// Reçoit un message brut du service d'e-mail entrant.
///
/// La réponse est la même que le destinataire existe ou non.
pub async fn receive(
    State(app): State<AppState>,
    headers: HeaderMap,
    raw: Bytes,
) -> Result<StatusCode, ApiError> {
    let Some(secret) = &app.inbound_secret else {
        return Err(ApiError::NotFound);
    };
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or_default();
    // On compare des empreintes : la durée ne renseigne pas sur le secret.
    if sha256(&[given.as_bytes()]) != sha256(&[secret.expose_secret().as_bytes()]) {
        return Err(ApiError::Unauthorized("invalid_secret", "Accès refusé"));
    }
    let Some(address) = headers
        .get("x-enunclic-recipient")
        .and_then(|v| v.to_str().ok())
    else {
        return Err(ApiError::BadRequest(
            "missing_recipient",
            "Destinataire absent",
        ));
    };
    let Some(user) = store::inbound::recipient(&app.pool, &app.keyring, address).await? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let (alert, raw) = tokio::task::spawn_blocking(move || (alerts::parse(&raw), raw))
        .await
        .map_err(|_| ApiError::Internal(anyhow::anyhow!("lecture d'un e-mail interrompue")))?;
    if let Some(alert) = alert {
        let found = store::inbound::receive(&app.pool, &app.keyring, user, &raw, alert).await?;
        tracing::info!(found, "alerte reçue");
    }
    Ok(StatusCode::NO_CONTENT)
}
