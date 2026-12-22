//! Erreurs au format RFC 9457. Elles ne reprennent jamais une valeur envoyée par le client.

use axum::{
    Json,
    extract::{FromRequest, Request, rejection::JsonRejection},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use enunclic_infra::{InfraError, crypto::CryptoError};
use garde::Validate;
use serde::{Serialize, de::DeserializeOwned};
use utoipa::ToSchema;

#[derive(Debug, Serialize, ToSchema)]
pub struct Problem {
    /// Identifiant stable, sur lequel l'extension peut s'appuyer.
    pub code: &'static str,
    pub title: String,
    pub status: u16,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<FieldError>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FieldError {
    pub field: String,
    pub message: String,
}

#[derive(Debug)]
pub enum ApiError {
    Invalid(Vec<FieldError>),
    BadRequest(&'static str, &'static str),
    Unauthorized(&'static str, &'static str),
    Forbidden(&'static str, &'static str),
    NotFound,
    Conflict(&'static str, String),
    TooManyRequests,
    Internal(anyhow::Error),
}

impl ApiError {
    pub fn field(field: &str, message: impl ToString) -> Self {
        Self::Invalid(vec![FieldError {
            field: field.to_owned(),
            message: message.to_string(),
        }])
    }

    pub fn consent_required() -> Self {
        Self::Forbidden(
            "consent_required",
            "Votre accord est nécessaire pour cette fonction",
        )
    }

    pub fn session() -> Self {
        Self::Unauthorized("invalid_session", "Session absente ou expirée")
    }
}

impl From<InfraError> for ApiError {
    fn from(error: InfraError) -> Self {
        Self::Internal(error.into())
    }
}

impl From<CryptoError> for ApiError {
    fn from(error: CryptoError) -> Self {
        Self::Internal(error.into())
    }
}

impl From<garde::Report> for ApiError {
    fn from(report: garde::Report) -> Self {
        Self::Invalid(
            report
                .iter()
                .map(|(path, error)| FieldError {
                    field: path.to_string(),
                    message: error.to_string(),
                })
                .collect(),
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code, title, errors) = match self {
            Self::Invalid(errors) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid_fields",
                "Certains champs sont invalides".to_owned(),
                errors,
            ),
            Self::BadRequest(code, title) => {
                (StatusCode::BAD_REQUEST, code, title.to_owned(), vec![])
            }
            Self::Unauthorized(code, title) => {
                (StatusCode::UNAUTHORIZED, code, title.to_owned(), vec![])
            }
            Self::Forbidden(code, title) => (StatusCode::FORBIDDEN, code, title.to_owned(), vec![]),
            Self::NotFound => (
                StatusCode::NOT_FOUND,
                "not_found",
                "Élément introuvable".to_owned(),
                vec![],
            ),
            Self::Conflict(code, title) => (StatusCode::CONFLICT, code, title, vec![]),
            Self::TooManyRequests => (
                StatusCode::TOO_MANY_REQUESTS,
                "too_many_requests",
                "Trop de demandes, réessayez dans quelques instants".to_owned(),
                vec![],
            ),
            Self::Internal(error) => {
                // {:#} et non {:?} : la forme complète peut contenir des données de la ligne.
                tracing::error!(error = %format!("{error:#}"), "erreur interne");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "Erreur interne".to_owned(),
                    vec![],
                )
            }
        };
        let body = Problem {
            code,
            title,
            status: status.as_u16(),
            errors,
        };
        let mut response = (status, Json(body)).into_response();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            header::HeaderValue::from_static("application/problem+json"),
        );
        response
    }
}

/// Corps JSON dont le format est vérifié.
pub struct Body<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for Body<T> {
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, ApiError> {
        match Json::<T>::from_request(request, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            // Le détail de serde peut citer la valeur reçue : il n'est ni renvoyé ni journalisé.
            Err(JsonRejection::JsonDataError(_)) => Err(ApiError::BadRequest(
                "invalid_body",
                "Un champ est manquant, inconnu ou du mauvais type",
            )),
            Err(JsonRejection::MissingJsonContentType(_)) => Err(ApiError::BadRequest(
                "invalid_content_type",
                "Le contenu doit être en application/json",
            )),
            Err(_) => Err(ApiError::BadRequest(
                "invalid_json",
                "JSON illisible ou trop long",
            )),
        }
    }
}

/// Corps JSON dont le format et les valeurs sont vérifiés.
pub struct Valid<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned + Validate<Context = ()>> FromRequest<S> for Valid<T> {
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, ApiError> {
        let Body(value) = Body::<T>::from_request(request, state).await?;
        value.validate()?;
        Ok(Self(value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_match_the_contract() {
        for (error, status) in [
            (ApiError::field("x", "y"), 422),
            (ApiError::session(), 401),
            (ApiError::NotFound, 404),
            (ApiError::TooManyRequests, 429),
            (ApiError::Internal(anyhow::anyhow!("détail privé")), 500),
        ] {
            let response = error.into_response();
            assert_eq!(response.status().as_u16(), status);
            assert_eq!(
                response.headers()[header::CONTENT_TYPE],
                "application/problem+json"
            );
        }
    }
}
