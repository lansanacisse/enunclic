//! API HTTP d'Enunclic.

mod auth;
mod error;
mod http;
mod limits;
mod routes;

use std::sync::Arc;

use anyhow::Context;
use axum::{Router, extract::DefaultBodyLimit};
use enunclic_domain::offer::OfferSource;
use enunclic_infra::{
    chatgpt::ChatGpt, crypto::Keyring, mail::Mailer, password::PasswordHasher,
    settings::ApiSettings,
};
use secrecy::{ExposeSecret, SecretString};
use sqlx::PgPool;
use tower_http::limit::RequestBodyLimitLayer;
use utoipa::openapi::OpenApi;

pub use error::ApiError;

const MAX_BODY: usize = 64 * 1024;
const MAX_PDF: usize = 5 * 1024 * 1024;
const MAX_EMAIL: usize = 1024 * 1024;

pub struct App {
    pub pool: PgPool,
    pub keyring: Keyring,
    pub mailer: Mailer,
    pub hasher: PasswordHasher,
    chatgpt: Option<ChatGpt>,
    capture_sites: Vec<OfferSource>,
    inbound_domain: String,
    inbound_secret: Option<SecretString>,
    tokens: auth::AccessTokens,
    accounts: limits::AccountLimits,
}

type AppState = Arc<App>;

/// Assemble l'application. La même fonction sert au binaire et aux tests.
pub fn build(
    pool: PgPool,
    keyring: Keyring,
    mailer: Mailer,
    chatgpt: Option<ChatGpt>,
    settings: &ApiSettings,
) -> anyhow::Result<Router> {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    if let Some(secret) = &settings.inbound_secret {
        anyhow::ensure!(
            secret.expose_secret().len() >= 32,
            "ENUNCLIC_INBOUND_SECRET doit faire au moins 32 caractères"
        );
    }
    let state = Arc::new(App {
        pool,
        keyring,
        mailer,
        chatgpt,
        hasher: PasswordHasher::new(cores).context("préparation d'Argon2")?,
        capture_sites: capture_sites(&settings.capture_sites)?,
        inbound_domain: settings.inbound_domain.to_lowercase(),
        inbound_secret: settings.inbound_secret.clone(),
        tokens: auth::AccessTokens::new(&settings.jwt_secret)?,
        accounts: limits::AccountLimits::new(settings.requests_per_minute)?,
    });
    let (public, _) = routes::public().split_for_parts();
    let (private, _) = routes::private().split_for_parts();
    let public = limits::by_ip(
        public,
        settings.auth_requests_per_minute,
        settings.trust_proxy,
    )?;
    let returns = limits::by_ip(
        routes::returns(),
        settings.auth_requests_per_minute,
        settings.trust_proxy,
    )?;
    let private = limits::by_ip(private, settings.requests_per_minute, settings.trust_proxy)?;
    let (uploads, _) = routes::uploads().split_for_parts();
    let uploads = limits::by_ip(
        uploads,
        settings.auth_requests_per_minute,
        settings.trust_proxy,
    )?;
    let uploads = uploads.layer((
        DefaultBodyLimit::disable(),
        RequestBodyLimitLayer::new(MAX_PDF),
    ));
    let api = Router::new()
        .nest("/v1", public.merge(private))
        .merge(returns)
        .merge(routes::health())
        .layer(RequestBodyLimitLayer::new(MAX_BODY))
        .merge(Router::new().nest("/v1", uploads))
        .merge(routes::hooks().layer(RequestBodyLimitLayer::new(MAX_EMAIL)));
    Ok(http::secure(api).with_state(state))
}

fn capture_sites(raw: &str) -> anyhow::Result<Vec<OfferSource>> {
    raw.split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| match name {
            "apec" => Ok(OfferSource::Apec),
            "wttj" => Ok(OfferSource::Wttj),
            "hellowork" => Ok(OfferSource::Hellowork),
            _ => anyhow::bail!(
                "ENUNCLIC_CAPTURE_SITES : site inconnu, attendu apec, wttj ou hellowork"
            ),
        })
        .collect()
}

/// Description OpenAPI, source des types TypeScript de l'extension.
#[must_use]
pub fn openapi() -> OpenApi {
    routes::document()
}
