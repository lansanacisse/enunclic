mod account;
mod ai;
mod answers;
mod applications;
mod auth;
mod consents;
mod criteria;
mod cv;
mod inbound;
mod offers;
mod profile;
mod selections;

use axum::{
    Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use utoipa::{
    Modify, OpenApi,
    openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme},
};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::AppState;

struct BearerScheme;

impl Modify for BearerScheme {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        openapi
            .components
            .get_or_insert_default()
            .add_security_scheme(
                "bearer",
                SecurityScheme::Http(
                    HttpBuilder::new()
                        .scheme(HttpAuthScheme::Bearer)
                        .bearer_format("JWT")
                        .build(),
                ),
            );
    }
}

#[derive(OpenApi)]
#[openapi(
    info(title = "Enunclic", description = "API de l'extension Enunclic. Erreurs au format RFC 9457."),
    modifiers(&BearerScheme),
    components(schemas(crate::error::Problem))
)]
struct Document;

pub fn document() -> utoipa::openapi::OpenApi {
    let (_, api) = OpenApiRouter::with_openapi(Document::openapi())
        .nest("/v1", public().merge(private()).merge(uploads()))
        .split_for_parts();
    api
}

/// Routes sans session, les plus exposées aux essais répétés.
pub fn public() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(auth::register))
        .routes(routes!(auth::verify_email))
        .routes(routes!(auth::login))
        .routes(routes!(auth::refresh))
        .routes(routes!(auth::logout))
        .routes(routes!(auth::forgot_password))
        .routes(routes!(auth::reset_password))
}

pub fn private() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(profile::get_profile, profile::patch_profile))
        .routes(routes!(profile::add_fact))
        .routes(routes!(profile::change_fact, profile::remove_fact))
        .routes(routes!(answers::list, answers::save))
        .routes(routes!(answers::remove))
        .routes(routes!(criteria::get_criteria, criteria::put_criteria))
        .routes(routes!(consents::get_consents, consents::put_consent))
        .routes(routes!(ai::get))
        .routes(routes!(ai::connect))
        .routes(routes!(ai::choose, ai::disconnect))
        .routes(routes!(cv::get_import))
        .routes(routes!(cv::get_file))
        .routes(routes!(selections::today))
        .routes(routes!(selections::decide))
        .routes(routes!(applications::list, applications::create))
        .routes(routes!(applications::get, applications::change_status))
        .routes(routes!(applications::add_version))
        .routes(routes!(applications::add_questions))
        .routes(routes!(applications::answer))
        .routes(routes!(applications::revise))
        .routes(routes!(applications::approve))
        .routes(routes!(applications::fill))
        .routes(routes!(applications::sent))
        .routes(routes!(applications::follow_up))
        .routes(routes!(offers::capture))
        .routes(routes!(inbound::get_alias, inbound::create_alias))
        .routes(routes!(account::request_export))
        .routes(routes!(account::get_export))
        .routes(routes!(account::delete_account))
}

/// Seule route qui accepte un fichier, donc un corps plus gros.
pub fn uploads() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(cv::import_cv))
}

/// Appelée par le service d'e-mail entrant, jamais par l'extension.
pub fn hooks() -> Router<AppState> {
    Router::new().route("/hooks/inbound-email", post(inbound::receive))
}

/// Page sur laquelle OpenAI ramène l'utilisateur après sa connexion.
pub fn returns() -> Router<AppState> {
    Router::new().route("/auth/chatgpt/callback", get(ai::callback))
}

/// Hors de la documentation : réservé à l'hébergeur.
pub fn health() -> Router<AppState> {
    Router::new()
        .route("/health/live", get(|| async { StatusCode::NO_CONTENT }))
        .route("/health/ready", get(ready))
}

async fn ready(State(app): State<AppState>) -> StatusCode {
    match sqlx::query("SELECT 1").execute(&app.pool).await {
        Ok(_) => StatusCode::NO_CONTENT,
        Err(_) => StatusCode::SERVICE_UNAVAILABLE,
    }
}
