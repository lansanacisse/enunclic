//! API HTTP de Jobless.

mod auth;
mod error;
mod http;
mod limits;
mod routes;

use std::sync::Arc;

use anyhow::Context;
use axum::Router;
use jobless_infra::{
    crypto::Keyring, mail::Mailer, password::PasswordHasher, settings::ApiSettings,
};
use sqlx::PgPool;
use utoipa::openapi::OpenApi;

pub use error::ApiError;

pub struct App {
    pub pool: PgPool,
    pub keyring: Keyring,
    pub mailer: Mailer,
    pub hasher: PasswordHasher,
    tokens: auth::AccessTokens,
    accounts: limits::AccountLimits,
}

type AppState = Arc<App>;

/// Assemble l'application. La même fonction sert au binaire et aux tests.
pub fn build(
    pool: PgPool,
    keyring: Keyring,
    mailer: Mailer,
    settings: &ApiSettings,
) -> anyhow::Result<Router> {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let state = Arc::new(App {
        pool,
        keyring,
        mailer,
        hasher: PasswordHasher::new(cores).context("préparation d'Argon2")?,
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
    let private = limits::by_ip(private, settings.requests_per_minute, settings.trust_proxy)?;
    let api = Router::new()
        .nest("/v1", public.merge(private))
        .merge(routes::health());
    Ok(http::secure(api).with_state(state))
}

/// Description OpenAPI, source des types TypeScript de l'extension.
#[must_use]
pub fn openapi() -> OpenApi {
    routes::document()
}
