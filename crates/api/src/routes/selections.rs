use axum::{
    Json,
    extract::{Path, State, rejection::PathRejection},
    http::StatusCode,
};
use enunclic_domain::{consent::ConsentPurpose, matching::ToCheck};
use enunclic_infra::{
    applications,
    selection::{self, Reason, SelectedOffer},
    store,
};
use serde::{Deserialize, Serialize};
use time::{Date, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::User,
    error::{ApiError, Body, Problem},
};

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SelectionStatus {
    Ready,
    /// Pas encore prête, ou aucune offre compatible pour le moment.
    Pending,
}

/// Ce que l'utilisateur doit faire pour recevoir des offres.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MissingStep {
    AiConsent,
    ConfirmedFacts,
    JobTitles,
}

#[derive(Serialize, ToSchema)]
pub struct TodaySelection {
    /// Jour civil à Paris.
    #[schema(value_type = String, format = Date)]
    date: Date,
    status: SelectionStatus,
    missing: Vec<MissingStep>,
    items: Vec<SelectionItem>,
}

#[derive(Serialize, ToSchema)]
pub struct SelectionItem {
    rank: i16,
    /// `pending`, `kept` ou `rejected`.
    decision: String,
    score: i16,
    reasons: Vec<Reason>,
    /// Informations que l'offre ne donne pas.
    to_check: Vec<ToCheck>,
    offer: OfferView,
}

#[derive(Serialize, ToSchema)]
pub struct OfferView {
    id: Uuid,
    source: String,
    title: String,
    company: Option<String>,
    location: Option<String>,
    contract_type: Option<String>,
    remote_mode: Option<String>,
    salary_min_eur: Option<i32>,
    salary_max_eur: Option<i32>,
    url: String,
    /// À afficher avec les offres France Travail.
    #[serde(with = "time::serde::rfc3339::option")]
    source_updated_at: Option<OffsetDateTime>,
}

impl From<SelectedOffer> for SelectionItem {
    fn from(item: SelectedOffer) -> Self {
        Self {
            rank: item.rank,
            decision: item.decision,
            score: item.score,
            reasons: item.reasons.reasons,
            to_check: item.reasons.to_check,
            offer: OfferView {
                id: item.offer_id,
                source: item.source,
                title: item.title,
                company: item.company,
                location: item.location,
                contract_type: item.contract_type,
                remote_mode: item.remote_mode,
                salary_min_eur: item.salary_min_eur,
                salary_max_eur: item.salary_max_eur,
                url: item.url,
                source_updated_at: item.source_updated_at,
            },
        }
    }
}

#[utoipa::path(get, path = "/selections/today", tag = "selections", security(("bearer" = [])),
    responses((status = 200, body = TodaySelection), (status = 401, body = Problem)))]
pub async fn today(
    State(app): State<AppState>,
    user: User,
) -> Result<Json<TodaySelection>, ApiError> {
    let (date, offers) = selection::today(&app.pool, &user.key, user.id).await?;
    if let Some(offers) = offers {
        return Ok(Json(TodaySelection {
            date,
            status: SelectionStatus::Ready,
            missing: Vec::new(),
            items: offers.into_iter().map(Into::into).collect(),
        }));
    }
    let mut missing = Vec::new();
    if !store::consents::has(&app.pool, user.id, ConsentPurpose::AiProcessing).await? {
        missing.push(MissingStep::AiConsent);
    }
    if !applications::has_confirmed_facts(&app.pool, &user.key, user.id).await? {
        missing.push(MissingStep::ConfirmedFacts);
    }
    if store::criteria::get(&app.pool, &user.key, user.id)
        .await?
        .0
        .job_titles
        .is_empty()
    {
        missing.push(MissingStep::JobTitles);
    }
    Ok(Json(TodaySelection {
        date,
        status: SelectionStatus::Pending,
        missing,
        items: Vec::new(),
    }))
}

#[derive(Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Kept,
    Rejected,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DecisionInput {
    decision: Decision,
}

#[utoipa::path(post, path = "/selections/today/items/{rank}/decision", tag = "selections",
    security(("bearer" = [])), params(("rank" = i16, Path)), request_body = DecisionInput,
    responses((status = 204), (status = 404, body = Problem)))]
pub async fn decide(
    State(app): State<AppState>,
    user: User,
    rank: Result<Path<i16>, PathRejection>,
    Body(input): Body<DecisionInput>,
) -> Result<StatusCode, ApiError> {
    let Path(rank) = rank.map_err(|_| ApiError::NotFound)?;
    let keep = matches!(input.decision, Decision::Kept);
    if selection::decide(&app.pool, user.id, rank, keep).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}
