use axum::{Json, extract::State, http::StatusCode};
use enunclic_domain::account::{EmailAddress, check_password, normalize_code};
use enunclic_infra::{
    codes::new_code,
    mail::Mail,
    store::{
        account::{self, Credentials, Registration},
        sessions::{self, Refreshed},
    },
};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{
    AppState,
    auth::ACCESS_LIFETIME_SECONDS,
    error::{ApiError, Body, Problem},
};

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EmailAndPassword {
    email: String,
    #[schema(value_type = String, format = Password)]
    password: SecretString,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct VerifyEmail {
    email: String,
    code: String,
    /// Exigé pour qu'un tiers inscrit avec votre adresse ne choisisse pas le mot de passe.
    #[schema(value_type = String, format = Password)]
    password: SecretString,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EmailOnly {
    email: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResetPassword {
    email: String,
    code: String,
    #[schema(value_type = String, format = Password)]
    new_password: SecretString,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RefreshRequest {
    #[schema(value_type = String)]
    refresh_token: SecretString,
}

#[derive(Serialize, ToSchema)]
pub struct Session {
    access_token: String,
    /// Durée de vie du jeton d'accès, en secondes.
    expires_in: i64,
    /// Remplace le précédent, qui ne doit plus être utilisé.
    refresh_token: String,
}

fn parse_email(raw: &str) -> Result<EmailAddress, ApiError> {
    EmailAddress::parse(raw).map_err(|error| ApiError::field("email", error))
}

fn check_length(password: &SecretString) -> Result<(), ApiError> {
    // Évite de lancer Argon2 sur un texte démesuré.
    if password.expose_secret().chars().count() > 128 {
        return Err(wrong_credentials());
    }
    Ok(())
}

fn wrong_credentials() -> ApiError {
    ApiError::Unauthorized("wrong_credentials", "E-mail ou mot de passe incorrect")
}

fn wrong_code() -> ApiError {
    ApiError::BadRequest("wrong_code", "Code incorrect ou expiré")
}

/// L'envoi se fait à part : sa durée révélerait sinon si l'adresse a un compte.
fn send(app: &AppState, email: &EmailAddress, mail: Mail) {
    let (mailer, to) = (app.mailer.clone(), email.as_str().to_owned());
    tokio::spawn(async move {
        if let Err(error) = mailer.send(&to, mail).await {
            tracing::error!(%error, "e-mail non envoyé");
        }
    });
}

/// Applique la limite par adresse puis vérifie le mot de passe.
async fn authenticate(
    app: &AppState,
    email: &EmailAddress,
    password: SecretString,
) -> Result<Credentials, ApiError> {
    app.accounts
        .check_login(app.keyring.email_hash(email.as_str())?)?;
    let known = account::credentials(&app.pool, &app.keyring, email).await?;
    let hash = known.as_ref().map(|c| c.password_hash.clone());
    let valid = app.hasher.verify(password, hash).await?;
    known.filter(|_| valid).ok_or_else(wrong_credentials)
}

/// Crée un compte. La réponse est la même si l'adresse est déjà utilisée.
#[utoipa::path(post, path = "/auth/register", tag = "auth", request_body = EmailAndPassword,
    responses((status = 202, description = "Un e-mail a été envoyé"), (status = 422, body = Problem)))]
pub async fn register(
    State(app): State<AppState>,
    Body(input): Body<EmailAndPassword>,
) -> Result<StatusCode, ApiError> {
    let email = parse_email(&input.email)?;
    check_password(input.password.expose_secret(), &email)
        .map_err(|error| ApiError::field("password", error))?;
    app.accounts
        .check_login(app.keyring.email_hash(email.as_str())?)?;
    let hash = app.hasher.hash(input.password).await?;
    let code = new_code()?;
    let mail = match account::register(&app.pool, &app.keyring, &email, &hash, &code).await? {
        Registration::CodeIssued => Mail::VerifyEmail { code },
        Registration::AlreadyVerified => Mail::AlreadyRegistered,
    };
    send(&app, &email, mail);
    Ok(StatusCode::ACCEPTED)
}

#[utoipa::path(post, path = "/auth/verify-email", tag = "auth", request_body = VerifyEmail,
    responses((status = 204), (status = 400, body = Problem), (status = 401, body = Problem)))]
pub async fn verify_email(
    State(app): State<AppState>,
    Body(input): Body<VerifyEmail>,
) -> Result<StatusCode, ApiError> {
    let email = parse_email(&input.email)?;
    check_length(&input.password)?;
    let account = authenticate(&app, &email, input.password).await?;
    if account::verify_email(&app.pool, account.user, &normalize_code(&input.code)).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(wrong_code())
    }
}

#[utoipa::path(post, path = "/auth/login", tag = "auth", request_body = EmailAndPassword,
    responses((status = 200, body = Session), (status = 401, body = Problem)))]
pub async fn login(
    State(app): State<AppState>,
    Body(input): Body<EmailAndPassword>,
) -> Result<Json<Session>, ApiError> {
    let email = parse_email(&input.email)?;
    check_length(&input.password)?;
    let account = authenticate(&app, &email, input.password).await?;
    if !account.verified {
        return Err(ApiError::Unauthorized(
            "email_not_verified",
            "Adresse e-mail à confirmer",
        ));
    }
    let refresh_token = sessions::open(&app.pool, account.user).await?;
    session(&app, account.user, refresh_token)
}

#[utoipa::path(post, path = "/auth/refresh", tag = "auth", request_body = RefreshRequest,
    responses((status = 200, body = Session), (status = 401, body = Problem)))]
pub async fn refresh(
    State(app): State<AppState>,
    Body(input): Body<RefreshRequest>,
) -> Result<Json<Session>, ApiError> {
    let now = OffsetDateTime::now_utc();
    match sessions::refresh(&app.pool, input.refresh_token.expose_secret(), now).await? {
        Refreshed::Renewed {
            user,
            refresh_token,
        } => session(&app, user, refresh_token),
        Refreshed::Refused => Err(ApiError::session()),
        Refreshed::FamilyRevoked => {
            tracing::warn!("jeton de rafraîchissement réutilisé, session fermée");
            Err(ApiError::session())
        }
    }
}

fn session(app: &AppState, user: Uuid, refresh_token: String) -> Result<Json<Session>, ApiError> {
    Ok(Json(Session {
        access_token: app.tokens.issue(user, OffsetDateTime::now_utc())?,
        expires_in: ACCESS_LIFETIME_SECONDS,
        refresh_token,
    }))
}

#[utoipa::path(post, path = "/auth/logout", tag = "auth", request_body = RefreshRequest,
    responses((status = 204)))]
pub async fn logout(
    State(app): State<AppState>,
    Body(input): Body<RefreshRequest>,
) -> Result<StatusCode, ApiError> {
    sessions::close(&app.pool, input.refresh_token.expose_secret()).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Envoie un code. La réponse est la même si l'adresse n'a pas de compte.
#[utoipa::path(post, path = "/auth/password/forgot", tag = "auth", request_body = EmailOnly,
    responses((status = 202), (status = 422, body = Problem)))]
pub async fn forgot_password(
    State(app): State<AppState>,
    Body(input): Body<EmailOnly>,
) -> Result<StatusCode, ApiError> {
    let email = parse_email(&input.email)?;
    app.accounts
        .check_login(app.keyring.email_hash(email.as_str())?)?;
    // Le travail se fait à part, pour répondre aussi vite dans les deux cas.
    tokio::spawn(async move {
        let result: Result<(), ApiError> = async {
            let known = account::credentials(&app.pool, &app.keyring, &email).await?;
            if let Some(account) = known.filter(|c| c.verified) {
                let code = new_code()?;
                account::request_password_reset(&app.pool, account.user, &code).await?;
                send(&app, &email, Mail::ResetPassword { code });
            }
            Ok(())
        }
        .await;
        if let Err(ApiError::Internal(error)) = result {
            tracing::error!(error = %format!("{error:#}"), "code de réinitialisation non créé");
        }
    });
    Ok(StatusCode::ACCEPTED)
}

/// Change le mot de passe et ferme toutes les sessions.
#[utoipa::path(post, path = "/auth/password/reset", tag = "auth", request_body = ResetPassword,
    responses((status = 204), (status = 400, body = Problem), (status = 422, body = Problem)))]
pub async fn reset_password(
    State(app): State<AppState>,
    Body(input): Body<ResetPassword>,
) -> Result<StatusCode, ApiError> {
    let email = parse_email(&input.email)?;
    check_password(input.new_password.expose_secret(), &email)
        .map_err(|error| ApiError::field("new_password", error))?;
    app.accounts
        .check_login(app.keyring.email_hash(email.as_str())?)?;
    let hash = app.hasher.hash(input.new_password).await?;
    let known = account::credentials(&app.pool, &app.keyring, &email)
        .await?
        .ok_or_else(wrong_code)?;
    let code = normalize_code(&input.code);
    if account::reset_password(&app.pool, known.user, &code, &hash).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(wrong_code())
    }
}
