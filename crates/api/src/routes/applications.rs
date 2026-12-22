use axum::{
    Json,
    extract::{Path, State, rejection::PathRejection},
    http::StatusCode,
};
use enunclic_domain::{
    application::ApplicationStatus,
    consent::ConsentPurpose,
    profile::Identity,
    question::{MAX_QUESTIONS, Question},
};
use enunclic_infra::{
    applications::{self, Answer, ApplicationDetail, ApplicationSummary, Refusal},
    cv, store,
};
use garde::Validate;
use serde::{Deserialize, Serialize};
use time::Date;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::User,
    error::{ApiError, Body, Problem, Valid},
};

type Id = Result<Path<Uuid>, PathRejection>;

fn id(path: Id) -> Result<Uuid, ApiError> {
    path.map(|Path(id)| id).map_err(|_| ApiError::NotFound)
}

fn refused(refusal: Refusal) -> ApiError {
    let conflict = |code, title: &str| ApiError::Conflict(code, title.to_owned());
    match refusal {
        Refusal::NotFound => ApiError::NotFound,
        Refusal::WrongStatus => conflict(
            "wrong_status",
            "L'état de la candidature ne permet pas cette action",
        ),
        Refusal::FindingsNotConfirmed => conflict(
            "findings_not_confirmed",
            "Des passages ne figurent pas dans votre profil, relisez-les avant d'approuver",
        ),
        Refusal::TooMany => conflict("daily_limit", "Limite de 20 candidatures par jour atteinte"),
        Refusal::AnswersMismatch => {
            ApiError::field("answers", "une réponse est attendue pour chaque question")
        }
        Refusal::TooManyQuestions => ApiError::field("questions", "40 questions au plus"),
        Refusal::UnknownChoice => ApiError::field(
            "answers",
            "choisissez une des réponses proposées par le formulaire",
        ),
    }
}

#[derive(Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewApplication {
    #[garde(skip)]
    offer_id: Uuid,
    /// Questions libres lues dans le formulaire.
    #[serde(default)]
    #[garde(length(max = MAX_QUESTIONS), dive)]
    questions: Vec<Question>,
}

#[derive(Serialize, ToSchema)]
pub struct ApplicationStarted {
    id: Uuid,
}

#[utoipa::path(get, path = "/applications", tag = "applications", security(("bearer" = [])),
    responses((status = 200, body = Vec<ApplicationSummary>), (status = 401, body = Problem)))]
pub async fn list(
    State(app): State<AppState>,
    user: User,
) -> Result<Json<Vec<ApplicationSummary>>, ApiError> {
    Ok(Json(
        applications::list(&app.pool, &user.key, user.id).await?,
    ))
}

/// Prépare une candidature. Une seule existe par offre, une préparation échouée est relancée.
#[utoipa::path(post, path = "/applications", tag = "applications", security(("bearer" = [])),
    request_body = NewApplication,
    responses((status = 202, body = ApplicationStarted), (status = 403, body = Problem),
        (status = 404, body = Problem), (status = 409, body = Problem)))]
pub async fn create(
    State(app): State<AppState>,
    user: User,
    Valid(input): Valid<NewApplication>,
) -> Result<(StatusCode, Json<ApplicationStarted>), ApiError> {
    if !store::consents::has(&app.pool, user.id, ConsentPurpose::AiProcessing).await? {
        return Err(ApiError::consent_required());
    }
    if !applications::has_confirmed_facts(&app.pool, &user.key, user.id).await? {
        return Err(ApiError::Conflict(
            "no_confirmed_fact",
            "Confirmez au moins un élément de votre profil".to_owned(),
        ));
    }
    let id = applications::request(
        &app.pool,
        &user.key,
        user.id,
        input.offer_id,
        &input.questions,
    )
    .await?
    .map_err(refused)?;
    Ok((StatusCode::ACCEPTED, Json(ApplicationStarted { id })))
}

async fn detail(
    app: &AppState,
    user: &User,
    id: Uuid,
) -> Result<Json<ApplicationDetail>, ApiError> {
    applications::detail(&app.pool, &user.key, user.id, id)
        .await?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

#[utoipa::path(get, path = "/applications/{id}", tag = "applications", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = ApplicationDetail), (status = 404, body = Problem)))]
pub async fn get(
    State(app): State<AppState>,
    user: User,
    path: Id,
) -> Result<Json<ApplicationDetail>, ApiError> {
    detail(&app, &user, id(path)?).await
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusInput {
    /// `interview`, `offer_received`, `declined` ou `withdrawn`.
    status: ApplicationStatus,
}

#[utoipa::path(patch, path = "/applications/{id}", tag = "applications", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = StatusInput,
    responses((status = 200, body = ApplicationDetail), (status = 404, body = Problem),
        (status = 409, body = Problem)))]
pub async fn change_status(
    State(app): State<AppState>,
    user: User,
    path: Id,
    Body(input): Body<StatusInput>,
) -> Result<Json<ApplicationDetail>, ApiError> {
    let id = id(path)?;
    applications::change_status(&app.pool, user.id, id, input.status)
        .await?
        .map_err(refused)?;
    detail(&app, &user, id).await
}

#[derive(Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EditedVersion {
    #[garde(length(chars, min = 1, max = 10_000))]
    letter: String,
    /// Une réponse par question, dans l'ordre.
    #[serde(default)]
    #[garde(length(max = MAX_QUESTIONS), inner(inner(length(chars, max = 5_000))))]
    answers: Vec<Option<String>>,
}

/// Enregistre une version modifiée. Elle doit être approuvée à son tour.
#[utoipa::path(post, path = "/applications/{id}/versions", tag = "applications",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = EditedVersion,
    responses((status = 201, body = ApplicationDetail), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 422, body = Problem)))]
pub async fn add_version(
    State(app): State<AppState>,
    user: User,
    path: Id,
    Valid(input): Valid<EditedVersion>,
) -> Result<(StatusCode, Json<ApplicationDetail>), ApiError> {
    let id = id(path)?;
    applications::edit(
        &app.pool,
        &user.key,
        user.id,
        id,
        input.letter,
        input.answers,
    )
    .await?
    .map_err(refused)?;
    Ok((StatusCode::CREATED, detail(&app, &user, id).await?))
}

#[derive(Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewQuestions {
    #[garde(length(min = 1, max = MAX_QUESTIONS), dive)]
    questions: Vec<Question>,
}

/// Ajoute les questions du formulaire affiché. La lettre est gardée, les réponses sont préparées.
#[utoipa::path(post, path = "/applications/{id}/questions", tag = "applications",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = NewQuestions,
    responses((status = 200, body = ApplicationDetail), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 422, body = Problem)))]
pub async fn add_questions(
    State(app): State<AppState>,
    user: User,
    path: Id,
    Valid(input): Valid<NewQuestions>,
) -> Result<Json<ApplicationDetail>, ApiError> {
    let id = id(path)?;
    if !store::consents::has(&app.pool, user.id, ConsentPurpose::AiProcessing).await? {
        return Err(ApiError::consent_required());
    }
    applications::add_questions(&app.pool, &user.key, user.id, id, input.questions)
        .await?
        .map_err(refused)?;
    detail(&app, &user, id).await
}

#[derive(Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GivenAnswer {
    #[garde(length(chars, min = 2, max = 500))]
    question: String,
    /// `null` efface la réponse.
    #[garde(length(chars, max = 5_000))]
    answer: Option<String>,
}

#[derive(Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GivenAnswers {
    #[garde(length(min = 1, max = MAX_QUESTIONS), dive)]
    answers: Vec<GivenAnswer>,
}

/// Enregistre des réponses de l'utilisateur, sans toucher à la lettre.
/// Une réponse trop personnelle, par exemple sur un handicap, n'est jamais enregistrée.
#[utoipa::path(post, path = "/applications/{id}/answers", tag = "applications",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = GivenAnswers,
    responses((status = 200, body = ApplicationDetail), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 422, body = Problem)))]
pub async fn answer(
    State(app): State<AppState>,
    user: User,
    path: Id,
    Valid(input): Valid<GivenAnswers>,
) -> Result<Json<ApplicationDetail>, ApiError> {
    let id = id(path)?;
    let given: Vec<_> = input
        .answers
        .into_iter()
        .map(|item| (item.question, item.answer))
        .collect();
    applications::answer(&app.pool, &user.key, user.id, id, &given)
        .await?
        .map_err(refused)?;
    detail(&app, &user, id).await
}

#[derive(Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Instruction {
    /// Par exemple « Plus courte » ou « Insiste sur le management ».
    #[garde(length(chars, min = 2, max = 500))]
    instruction: String,
}

/// Fait réécrire la lettre selon une consigne. Elle reste limitée aux faits du profil.
#[utoipa::path(post, path = "/applications/{id}/revise", tag = "applications",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = Instruction,
    responses((status = 200, body = ApplicationDetail), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 422, body = Problem)))]
pub async fn revise(
    State(app): State<AppState>,
    user: User,
    path: Id,
    Valid(input): Valid<Instruction>,
) -> Result<Json<ApplicationDetail>, ApiError> {
    let id = id(path)?;
    if !store::consents::has(&app.pool, user.id, ConsentPurpose::AiProcessing).await? {
        return Err(ApiError::consent_required());
    }
    applications::revise(&app.pool, &user.key, user.id, id, &input.instruction)
        .await?
        .map_err(refused)?;
    detail(&app, &user, id).await
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    /// Version relue par l'utilisateur.
    version_id: Uuid,
    /// Exigé si des passages sont signalés dans cette version.
    #[serde(default)]
    confirm_findings: bool,
}

#[utoipa::path(post, path = "/applications/{id}/approve", tag = "applications",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = Approval,
    responses((status = 200, body = ApplicationDetail), (status = 404, body = Problem),
        (status = 409, body = Problem)))]
pub async fn approve(
    State(app): State<AppState>,
    user: User,
    path: Id,
    Body(input): Body<Approval>,
) -> Result<Json<ApplicationDetail>, ApiError> {
    let id = id(path)?;
    let (version, confirm) = (input.version_id, input.confirm_findings);
    applications::approve(&app.pool, &user.key, user.id, id, version, confirm)
        .await?
        .map_err(refused)?;
    detail(&app, &user, id).await
}

#[derive(Serialize, ToSchema)]
pub struct FillView {
    application_id: Uuid,
    version_id: Uuid,
    site: String,
    offer_url: String,
    identity: Identity,
    email: String,
    letter: String,
    answers: Vec<Answer>,
    /// Le CV est à demander à part, sur `/profile/cv/current/file`.
    cv_available: bool,
}

/// Données à recopier dans le formulaire. Répond 409 tant qu'aucune version n'est approuvée.
#[utoipa::path(get, path = "/applications/{id}/fill", tag = "applications",
    security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = FillView), (status = 404, body = Problem),
        (status = 409, body = Problem)))]
pub async fn fill(
    State(app): State<AppState>,
    user: User,
    path: Id,
) -> Result<Json<FillView>, ApiError> {
    let id = id(path)?;
    let data = applications::fill(&app.pool, &user.key, user.id, id)
        .await?
        .map_err(refused)?;
    let (identity, _) = store::profile::identity(&app.pool, &user.key, user.id).await?;
    let email = store::account::email(&app.pool, &user.key, user.id)
        .await?
        .ok_or_else(ApiError::session)?;
    let cv_available = cv::current_pdf(&app.pool, &user.key, user.id)
        .await?
        .is_some();
    Ok(Json(FillView {
        application_id: id,
        version_id: data.version,
        site: data.offer.source,
        offer_url: data.offer.url,
        identity,
        email,
        letter: data.letter,
        answers: data.answers,
        cv_available,
    }))
}

/// L'utilisateur confirme avoir envoyé lui-même sa candidature.
#[utoipa::path(post, path = "/applications/{id}/sent", tag = "applications",
    security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = ApplicationDetail), (status = 404, body = Problem),
        (status = 409, body = Problem)))]
pub async fn sent(
    State(app): State<AppState>,
    user: User,
    path: Id,
) -> Result<Json<ApplicationDetail>, ApiError> {
    let id = id(path)?;
    applications::mark_sent(&app.pool, user.id, id)
        .await?
        .map_err(refused)?;
    detail(&app, &user, id).await
}

#[derive(Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FollowUpInput {
    /// `null` marque la relance comme faite.
    #[garde(skip)]
    #[schema(value_type = Option<String>, format = Date)]
    due_on: Option<Date>,
    #[garde(length(chars, max = 1000))]
    note: Option<String>,
}

#[utoipa::path(put, path = "/applications/{id}/follow-up", tag = "applications",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = FollowUpInput,
    responses((status = 200, body = ApplicationDetail), (status = 404, body = Problem)))]
pub async fn follow_up(
    State(app): State<AppState>,
    user: User,
    path: Id,
    Valid(input): Valid<FollowUpInput>,
) -> Result<Json<ApplicationDetail>, ApiError> {
    let id = id(path)?;
    let plan = input.due_on.map(|due_on| (due_on, input.note));
    applications::set_follow_up(&app.pool, &user.key, user.id, id, plan)
        .await?
        .map_err(refused)?;
    detail(&app, &user, id).await
}
