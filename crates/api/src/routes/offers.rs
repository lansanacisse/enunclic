use axum::{Json, extract::State, http::StatusCode};
use enunclic_domain::{
    consent::ConsentPurpose,
    criteria::{ContractType, RemoteMode},
    offer::{Offer, OfferSource, Salary, detect_remote},
};
use enunclic_infra::{offer_url, store};
use garde::Validate;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::User,
    error::{ApiError, Problem, Valid},
};

#[derive(Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CapturedOffer {
    /// Adresse de la page affichée. Elle détermine le site.
    #[garde(length(max = 2000))]
    url: String,
    #[garde(length(chars, min = 2, max = 200))]
    title: String,
    #[garde(length(chars, min = 1, max = 160))]
    company: Option<String>,
    #[garde(length(chars, min = 1, max = 160))]
    location: Option<String>,
    #[garde(skip)]
    contract_type: Option<ContractType>,
    /// Déduit du texte de l'annonce s'il est absent.
    #[garde(skip)]
    remote_mode: Option<RemoteMode>,
    /// Tel qu'affiché, par exemple « 45 - 55 k€ brut annuel ».
    #[garde(length(chars, max = 200))]
    salary: Option<String>,
    #[garde(length(chars, min = 1, max = 20_000))]
    description: String,
    /// Vrai si l'utilisateur a copié et collé l'annonce lui-même. Accepté pour tous les sites.
    #[serde(default)]
    #[garde(skip)]
    pasted: bool,
}

#[derive(Serialize, ToSchema)]
pub struct Captured {
    id: Uuid,
}

/// Enregistre l'offre que l'utilisateur regarde, après un clic de sa part.
/// Elle n'est visible que de son compte.
#[utoipa::path(post, path = "/offers/capture", tag = "offers", security(("bearer" = [])),
    request_body = CapturedOffer,
    responses((status = 201, body = Captured), (status = 403, body = Problem),
        (status = 422, body = Problem)))]
pub async fn capture(
    State(app): State<AppState>,
    user: User,
    Valid(input): Valid<CapturedOffer>,
) -> Result<(StatusCode, Json<Captured>), ApiError> {
    if !store::consents::has(&app.pool, user.id, ConsentPurpose::OfferCapture).await? {
        return Err(ApiError::consent_required());
    }
    let link = offer_url::parse(&input.url)
        // Une offre privée ne se mélange pas aux offres importées de France Travail.
        .filter(|link| link.site != OfferSource::FranceTravail)
        .or_else(|| offer_url::any(&input.url))
        .ok_or_else(|| ApiError::field("url", "adresse d'offre non reconnue"))?;
    let allowed = if link.site == OfferSource::Page {
        !offer_url::is_closed(&link.url)
    } else {
        app.capture_sites.contains(&link.site)
    };
    if !input.pasted && !allowed {
        return Err(ApiError::Forbidden(
            "site_not_allowed",
            "Les conditions de ce site ne permettent pas à Enunclic de lire ses pages, collez l'annonce",
        ));
    }
    let offer = Offer {
        source_offer_id: link.id,
        url: link.url,
        remote_mode: input
            .remote_mode
            .or_else(|| detect_remote(&format!("{} {}", input.title, input.description))),
        title: input.title,
        company_name: input.company,
        sector_code: None,
        contract_type: input.contract_type,
        salary: input
            .salary
            .as_deref()
            .map(Salary::parse)
            .unwrap_or_default(),
        insee_code: None,
        location_label: input.location,
        coordinates: None,
        description: input.description,
        published_at: None,
        source_updated_at: None,
    };
    let id = store::offers::capture(&app.pool, user.id, link.site, &offer).await?;
    Ok((StatusCode::CREATED, Json(Captured { id })))
}
